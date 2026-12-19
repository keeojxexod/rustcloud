//! Basic authentication with in-memory verification cache.

use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::state::AppState;
use crate::util::*;

const AUTH_CACHE_TTL: Duration = Duration::from_secs(300);

fn auth_cache() -> &'static Mutex<HashMap<String, (String, Instant)>> {
    static CACHE: OnceLock<Mutex<HashMap<String, (String, Instant)>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(crate) fn check_basic_auth(headers: &HeaderMap, state: &AppState) -> Option<String> {
    let raw = headers.get("Authorization")?.to_str().ok()?;

    // Fast path: return cached username if this exact header was verified recently.
    if let Ok(cache) = auth_cache().lock() {
        if let Some((user, expires)) = cache.get(raw) {
            if Instant::now() < *expires && state.users.contains_key(user) {
                return Some(user.clone());
            }
        }
    }

    let verified_user = if let Some(token) = raw.strip_prefix("Bearer ") {
        let token = token.trim();
        state
            .users
            .iter()
            .find(|(_, hash)| crate::users::verify_password(token, hash))
            .map(|(user, _)| user.clone())
    } else {
        let encoded = raw.strip_prefix("Basic ")?;
        let decoded = base64_decode(encoded)?;
        let (user, pass) = decoded.split_once(':')?;
        if state
            .users
            .get(user)
            .is_some_and(|h| crate::users::verify_password(pass, h))
        {
            Some(user.to_string())
        } else {
            None
        }
    };

    if let Some(ref user) = verified_user {
        if let Ok(mut cache) = auth_cache().lock() {
            // Simple cap to avoid unbounded memory growth on random bad headers.
            if cache.len() > 256 {
                let now = Instant::now();
                cache.retain(|_, (_, exp)| now < *exp);
            }
            cache.insert(raw.to_string(), (user.clone(), Instant::now() + AUTH_CACHE_TTL));
        }
    }

    verified_user
}

/// Minimal base64 decoder (without external crates).

pub(crate) fn unauthorized() -> Response {
    let mut resp = StatusCode::UNAUTHORIZED.into_response();
    resp.headers_mut().insert(
        "WWW-Authenticate",
        HeaderValue::from_static("Basic realm=\"Nextcloud\", charset=\"UTF-8\""),
    );
    resp
}
