//! Login Flow v2 (POST /login/v2 + страница подтверждения + poll).
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::UNIX_EPOCH;

use axum::body::Bytes;
use axum::extract::{Path as AxumPath, State};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::{IntoResponse, Response};

use crate::state::AppState;
use crate::util::*;
pub(crate) static FLOW_COUNTER: AtomicU64 = AtomicU64::new(0);

pub(crate) fn new_flow_token() -> String {
    let mut h = DefaultHasher::new();
    std::time::SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0)
        .hash(&mut h);
    FLOW_COUNTER.fetch_add(1, Ordering::Relaxed).hash(&mut h);
    format!("{:016x}", h.finish())
}

/// POST /index.php/login/v2 — выдаёт токен и URL-ы для браузера и поллинга.

pub(crate) async fn login_v2_start(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let token = new_flow_token();
    state.login_flow.lock().unwrap().insert(token.clone(), None);
    let base = base_url(&headers);
    println!(
        "login/v2 start: base={base} host={:?} xfh={:?} xfp={:?}",
        headers.get("Host").and_then(|v| v.to_str().ok()),
        headers.get("X-Forwarded-Host").and_then(|v| v.to_str().ok()),
        headers.get("X-Forwarded-Proto").and_then(|v| v.to_str().ok())
    );
    axum::Json(serde_json::json!({
        "poll": {
            "endpoint": format!("{base}/index.php/login/v2/poll"),
            "token": token
        },
        "login": format!("{base}/index.php/login/v2/flow/{token}")
    }))
    .into_response()
}

/// GET/POST /index.php/login/v2/flow/{token} — страница авторизации в браузере.

pub(crate) async fn login_flow_page(
    State(state): State<AppState>,
    AxumPath(token): AxumPath<String>,
    method: Method,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    // Токен должен существовать (выдан шагом 1).
    if !state.login_flow.lock().unwrap().contains_key(&token) {
        return (StatusCode::NOT_FOUND, "unknown login flow token").into_response();
    }
    if method == Method::POST {
        // Разбираем application/x-www-form-urlencoded: user, password.
        let mut user = String::new();
        let mut password = String::new();
        for pair in String::from_utf8_lossy(&body).split('&') {
            let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
            match k {
                "user" => user = url_decode(v),
                "password" => password = url_decode(v),
                _ => {}
            }
        }
        let ok = state
            .users
            .get(&user)
            .is_some_and(|h| crate::users::verify_password(&password, h));
        if ok {
            state
                .login_flow
                .lock()
                .unwrap()
                .insert(token, Some((user.clone(), password)));
            return (
                StatusCode::OK,
                [("Content-Type", "text/html; charset=utf-8")],
                format!(
                    "<html><body><h2>Account connected</h2>\
                     <p>{user} — login successful on {}.</p></body></html>",
                    base_url(&headers)
                ),
            )
                .into_response();
        }
        return (
            StatusCode::UNAUTHORIZED,
            [("Content-Type", "text/html; charset=utf-8")],
            "<html><body><h2>Login failed</h2>\
             <p>Wrong username or password. <a href='javascript:history.back()'>Try again</a>.</p></body></html>",
        )
            .into_response();
    }
    let page = format!(
        "<!doctype html><html><head><meta charset='utf-8'><title>Nextcloud (fake) login</title></head>\
         <body><h2>Connect to fake Nextcloud</h2>\
         <form method='POST' action='/index.php/login/v2/flow/{token}'>\
         <p><label>User <input name='user'></label></p>\
         <p><label>Password <input name='password' type='password'></label></p>\
         <p><button type='submit'>Grant access</button></p>\
         </form></body></html>"
    );
    (
        StatusCode::OK,
        [("Content-Type", "text/html; charset=utf-8")],
        page,
    )
        .into_response()
}

/// POST /index.php/login/v2/poll — клиент ждёт подтверждения.

pub(crate) async fn login_v2_poll(State(state): State<AppState>, headers: HeaderMap, body: Bytes) -> Response {
    // тело: token=...
    let mut token = String::new();
    for pair in String::from_utf8_lossy(&body).split('&') {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        if k == "token" {
            token = url_decode(v);
        }
    }
    let flows = state.login_flow.lock().unwrap();
    match flows.get(&token) {
        Some(Some((login, password))) => {
            let base = base_url(&headers);
            axum::Json(serde_json::json!({
                "server": base,
                "loginName": login,
                "appPassword": password
            }))
            .into_response()
        }
        // Ещё не подтверждено: 404, клиент продолжит поллить.
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

// ---------------------------------------------------------------- утилиты

