//! Login Flow v2 (POST /login/v2 + confirmation page + poll).
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::UNIX_EPOCH;

use axum::body::Bytes;
use axum::extract::{Path as AxumPath, State};
use axum::http::{HeaderMap, Method, StatusCode, Uri};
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

/// POST /index.php/login/v2 — issues a token and URLs for the browser and polling.

pub(crate) async fn login_v2_start(State(state): State<AppState>, headers: HeaderMap, uri: Uri) -> Response {
    let token = new_flow_token();
    state.login_flow.lock().unwrap().insert(token.clone(), None);
    let base = public_base_url(&state, &headers, &uri);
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

/// GET/POST /index.php/login/v2/flow/{token} — login page in the browser.

pub(crate) async fn login_flow_page(
    State(state): State<AppState>,
    AxumPath(token): AxumPath<String>,
    method: Method,
    headers: HeaderMap,
    uri: Uri,
    body: Bytes,
) -> Response {
    // The token must exist (issued in step 1).
    if !state.login_flow.lock().unwrap().contains_key(&token) {
        return (StatusCode::NOT_FOUND, "unknown login flow token").into_response();
    }
    if method == Method::POST {
        // Parse application/x-www-form-urlencoded: user, password.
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
                    public_base_url(&state, &headers, &uri)
                ),
            )
                .into_response();
        }
        return (
            StatusCode::UNAUTHORIZED,
            [("Content-Type", "text/html; charset=utf-8")],
            r#"<!doctype html>
<html lang="en"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Sign in to Rustcloud</title>
<style>
  * { box-sizing: border-box; margin: 0; padding: 0; }
  body { font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, Arial, sans-serif;
    background: linear-gradient(180deg, #17a3dd 0%, #0e79b8 100%);
    min-height: 100vh; display: flex; align-items: center; justify-content: center; padding: 16px; }
  .card { width: 100%; max-width: 360px; background: #d7e7f4; border-radius: 14px;
    padding: 28px 24px; text-align: center; }
  h1 { font-size: 22px; color: #222; margin-bottom: 14px; }
  p { color: #8f1f1f; background: #f9d6d6; border-radius: 8px; padding: 10px 12px; font-size: 14px; }
  a { color: #0e6199; font-weight: 600; text-decoration: none; display: inline-block; margin-top: 16px; }
</style></head>
<body><div class="card">
  <h1>Sign in to Rustcloud</h1>
  <p>Wrong username or password.</p>
  <a href="javascript:history.back()">Try again</a>
</div></body></html>"#,
        )
            .into_response();
    }
    // Nextcloud-style login page: gradient background, centered card,
    // "Rust cloud" logo (gear in a central circle), mobile layout.
    let error_html = String::new();
    let page = format!(
        r##"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Sign in to Rustcloud</title>
<style>
  * {{ box-sizing: border-box; margin: 0; padding: 0; }}
  html, body {{ height: 100%; }}
  body {{
    font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, Arial, sans-serif;
    background: linear-gradient(180deg, #17a3dd 0%, #0e79b8 100%);
    display: flex; flex-direction: column; align-items: center; justify-content: center;
    padding: 24px 16px;
  }}
  .logo {{ width: 120px; height: 78px; margin-bottom: 28px; }}
  .card {{
    width: 100%; max-width: 360px;
    background: #d7e7f4; border-radius: 14px;
    padding: 28px 24px; text-align: center;
  }}
  h1 {{ font-size: 22px; color: #222; margin-bottom: 22px; font-weight: 700; }}
  .field {{ position: relative; margin-bottom: 14px; }}
  .field input {{
    width: 100%; padding: 13px 42px 13px 14px;
    border: 1px solid #cdd6e0; border-radius: 8px;
    font-size: 15px; background: #fff; color: #222; outline: none;
  }}
  .field input:focus {{ border-color: #0e79b8; }}
  .field input::placeholder {{ color: #8a949e; }}
  .eye {{
    position: absolute; right: 10px; top: 50%; transform: translateY(-50%);
    background: none; border: none; cursor: pointer; padding: 4px; line-height: 0;
    color: #333;
  }}
  button.submit {{
    width: 100%; margin-top: 10px; padding: 13px;
    background: #0e6199; color: #fff; border: none; border-radius: 8px;
    font-size: 16px; font-weight: 600; cursor: pointer;
    display: flex; align-items: center; justify-content: center; gap: 10px;
  }}
  button.submit:hover {{ background: #0b5280; }}
  .error {{
    background: #f9d6d6; color: #8f1f1f; border-radius: 8px;
    padding: 10px 12px; margin-bottom: 14px; font-size: 14px;
  }}
  @media (max-width: 420px) {{
    .card {{ padding: 22px 16px; border-radius: 12px; }}
    .logo {{ width: 96px; height: 62px; margin-bottom: 20px; }}
    h1 {{ font-size: 19px; }}
  }}
</style>
</head>
<body>
<svg class="logo" viewBox="0 0 240 156" fill="none" xmlns="http://www.w3.org/2000/svg">
  <circle cx="52" cy="104" r="30" stroke="#fff" stroke-width="20"/>
  <circle cx="188" cy="104" r="30" stroke="#fff" stroke-width="20"/>
  <circle cx="120" cy="78" r="42" fill="#0e79b8"/>
  <circle cx="120" cy="78" r="42" stroke="#fff" stroke-width="20"/>
  <g fill="#fff">
    <circle cx="120" cy="78" r="26"/>
    <path d="M120 46 l4 10 h-8 z M120 110 l4 -10 h-8 z M88 78 l10 4 v-8 z M152 78 l-10 4 v-8 z
             M98 56 l10 6 l-6 6 z M142 100 l-10 -6 l6 -6 z M142 56 l-10 6 l6 6 z M98 100 l10 -6 l-6 -6 z"/>
  </g>
  <path d="M112 92 V64 h12 a8 8 0 0 1 0 16 h-12 m12 0 l8 12" stroke="#0e6199" stroke-width="5"
        fill="none" stroke-linecap="round" stroke-linejoin="round"/>
</svg>
<div class="card">
  <h1>Sign in to Rustcloud</h1>
  {error}
  <form method="POST" action="/index.php/login/v2/flow/{token}">
    <div class="field">
      <input name="user" placeholder="Username or email" autocomplete="username" autofocus>
    </div>
    <div class="field">
      <input name="password" type="password" placeholder="Password" autocomplete="current-password" id="pw">
      <button type="button" class="eye" onclick="togglePw()" aria-label="Show password">
        <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
          <path d="M1 12s4-7 11-7 11 7 11 7-4 7-11 7S1 12 1 12z"/><circle cx="12" cy="12" r="3"/>
        </svg>
      </button>
    </div>
    <button type="submit" class="submit">
      <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5">
        <path d="M5 12h14M13 6l6 6-6 6"/>
      </svg>
      Log in
    </button>
  </form>
</div>
<script>
function togglePw() {{
  var pw = document.getElementById('pw');
  pw.type = pw.type === 'password' ? 'text' : 'password';
}}
</script>
</body>
</html>"##,
        error = if error_html.is_empty() { "" } else { error_html.as_str() },
        token = token,
    );
    (
        StatusCode::OK,
        [("Content-Type", "text/html; charset=utf-8")],
        page,
    )
        .into_response()
}

/// POST /index.php/login/v2/poll — the client waits for confirmation.

pub(crate) async fn login_v2_poll(State(state): State<AppState>, headers: HeaderMap, uri: Uri, body: Bytes) -> Response {
    // Clients send the token differently: the standard NC client uses form
    // (token=...), Yaga/Neon use JSON ({"token":"..."}). Parse both.
    let raw = String::from_utf8_lossy(&body);
    let token = if raw.trim_start().starts_with('{') {
        serde_json::from_str::<serde_json::Value>(&raw)
            .ok()
            .and_then(|v| v.get("token")?.as_str().map(String::from))
            .unwrap_or_default()
    } else {
        let mut token = String::new();
        for pair in raw.split('&') {
            let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
            if k == "token" {
                token = url_decode(v);
            }
        }
        token
    };
    let flows = state.login_flow.lock().unwrap();
    match flows.get(&token) {
        Some(Some((login, password))) => {
            let base = public_base_url(&state, &headers, &uri);
            axum::Json(serde_json::json!({
                "server": base,
                "loginName": login,
                "appPassword": password
            }))
            .into_response()
        }
        // Not confirmed yet: 404, the client keeps polling.
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

// ---------------------------------------------------------------- utilities

