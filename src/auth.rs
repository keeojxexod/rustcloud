//! Basic-аутентификация.

use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};

use crate::state::AppState;
use crate::util::*;
pub(crate) fn check_basic_auth(headers: &HeaderMap, state: &AppState) -> Option<String> {
    let raw = headers.get("Authorization")?.to_str().ok()?;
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

