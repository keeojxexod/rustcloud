//! Basic-аутентификация.

use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};

use crate::state::AppState;
use crate::util::*;
pub(crate) fn check_basic_auth(headers: &HeaderMap, state: &AppState) -> Option<String> {
    let raw = headers.get("Authorization")?.to_str().ok()?;
    // Yaga/Neon и некоторые клиенты шлют "Bearer <appPassword>" вместо Basic.
    // У нас app-пароль совпадает с паролем пользователя, принимаем оба формата.
    if let Some(token) = raw.strip_prefix("Bearer ") {
        let token = token.trim();
        for (user, hash) in state.users.iter() {
            if crate::users::verify_password(token, hash) {
                return Some(user.clone());
            }
        }
        return None;
    }
    let encoded = raw.strip_prefix("Basic ")?;
    let decoded = base64_decode(encoded)?;
    let (user, pass) = decoded.split_once(':')?;
    if state.users.get(user).is_some_and(|h| crate::users::verify_password(pass, h)) {
        Some(user.to_string())
    } else {
        None
    }
}

/// Минимальный base64-декодер (без внешних крейтов).

pub(crate) fn unauthorized() -> Response {
    let mut resp = StatusCode::UNAUTHORIZED.into_response();
    resp.headers_mut().insert(
        "WWW-Authenticate",
        HeaderValue::from_static("Basic realm=\"Nextcloud\", charset=\"UTF-8\""),
    );
    resp
}

