//! Basic authentication with in-memory verification cache.

use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::state::AppState;
use crate::util::*;

const AUTH_CACHE_TTL: Duration = Duration::from_secs(300);

fn auth_cache() -> &'static Mutex<HashMap<String, (String, Instant)>> {
    static CACHE: OnceLock<Mutex<HashMap<String, (String, Instant)>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(crate) fn invalidate_auth_cache_for_user(user: &str) {
    if let Ok(mut cache) = auth_cache().lock() {
        cache.retain(|_, (cached_user, _)| cached_user != user);
    }
}

pub(crate) fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn hash_app_token(token: &str) -> String {
    let digest = Sha256::digest(token.as_bytes());
    let mut out = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(&mut out, "{:02x}", b);
    }
    out
}

fn ensure_app_passwords_table(db: &rusqlite::Connection) {
    let _ = db.execute(
        "CREATE TABLE IF NOT EXISTS app_passwords (
            id TEXT PRIMARY KEY,
            user TEXT NOT NULL,
            name TEXT NOT NULL,
            token_hash TEXT NOT NULL,
            created_at INTEGER NOT NULL
        )",
        [],
    );
}

#[derive(Serialize)]
pub(crate) struct AppPasswordInfo {
    pub id: String,
    pub name: String,
    #[serde(rename = "createdAt")]
    pub created_at: i64,
}

pub(crate) fn create_app_password(state: &AppState, user: &str, name: &str) -> (String, String) {
    let id = format!("{:016x}", rand::random::<u64>());
    let token = format!("{:032x}{:032x}", rand::random::<u128>(), rand::random::<u128>());
    let token_hash = hash_app_token(&token);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let clean_name = name.trim();
    let label = if clean_name.is_empty() { "Device" } else { clean_name };
    let db = state.db.lock().unwrap();
    ensure_app_passwords_table(&db);
    let _ = db.execute(
        "INSERT INTO app_passwords (id, user, name, token_hash, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
        rusqlite::params![id, user, label, token_hash, now],
    );
    (id, token)
}

pub(crate) fn list_app_passwords(state: &AppState, user: &str) -> Vec<AppPasswordInfo> {
    let db = state.db.lock().unwrap();
    ensure_app_passwords_table(&db);
    let Ok(mut stmt) = db.prepare(
        "SELECT id, name, created_at FROM app_passwords WHERE user = ?1 ORDER BY created_at DESC",
    ) else {
        return Vec::new();
    };
    let Ok(rows) = stmt.query_map([user], |row| {
        Ok(AppPasswordInfo {
            id: row.get(0)?,
            name: row.get(1)?,
            created_at: row.get(2)?,
        })
    }) else {
        return Vec::new();
    };
    rows.filter_map(|r| r.ok()).collect()
}

pub(crate) fn revoke_app_password(state: &AppState, user: &str, id: &str) -> bool {
    let deleted = {
        let db = state.db.lock().unwrap();
        ensure_app_passwords_table(&db);
        db.execute(
            "DELETE FROM app_passwords WHERE id = ?1 AND user = ?2",
            rusqlite::params![id, user],
        )
        .unwrap_or(0)
    };
    if deleted > 0 {
        invalidate_auth_cache_for_user(user);
        true
    } else {
        false
    }
}

pub(crate) fn revoke_app_password_by_header(state: &AppState, user: &str, headers: &HeaderMap) -> bool {
    let Some(raw) = headers.get("Authorization").and_then(|v| v.to_str().ok()) else {
        return false;
    };
    let secret = if let Some(tok) = raw.strip_prefix("Bearer ") {
        tok.trim().to_string()
    } else if let Some(enc) = raw.strip_prefix("Basic ") {
        let Some(dec) = base64_decode(enc) else { return false };
        let Some((u, p)) = dec.split_once(':') else { return false };
        if u != user { return false; }
        p.to_string()
    } else {
        return false;
    };
    let token_hash = hash_app_token(&secret);
    let deleted = {
        let db = state.db.lock().unwrap();
        ensure_app_passwords_table(&db);
        db.execute(
            "DELETE FROM app_passwords WHERE user = ?1 AND token_hash = ?2",
            rusqlite::params![user, token_hash],
        )
        .unwrap_or(0)
    };
    if deleted > 0 {
        invalidate_auth_cache_for_user(user);
        true
    } else {
        false
    }
}

pub(crate) fn user_pass_hash(state: &AppState, user: &str) -> Option<String> {
    {
        let db = state.db.lock().unwrap();
        if let Ok(h) = db.query_row(
            "SELECT pass_hash FROM users WHERE username = ?1",
            [user],
            |r| r.get::<_, String>(0),
        ) {
            return Some(h);
        }
    }
    state.users.get(user).cloned()
}

pub(crate) fn user_exists(state: &AppState, user: &str) -> bool {
    user_pass_hash(state, user).is_some()
}

pub(crate) fn all_usernames(state: &AppState) -> Vec<String> {
    let mut set: std::collections::BTreeSet<String> = state.users.keys().cloned().collect();
    let db = state.db.lock().unwrap();
    if let Ok(mut stmt) = db.prepare("SELECT username FROM users") {
        if let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(0)) {
            for u in rows.flatten() {
                set.insert(u);
            }
        }
    }
    set.into_iter().collect()
}

pub(crate) fn verify_user_secret(state: &AppState, user: &str, secret: &str) -> bool {
    user_pass_hash(state, user)
        .is_some_and(|h| crate::users::verify_password(secret, &h) || verify_app_password(state, user, secret))
}

fn verify_app_password(state: &AppState, user: &str, token: &str) -> bool {
    let token_hash = hash_app_token(token);
    let db = state.db.lock().unwrap();
    ensure_app_passwords_table(&db);
    db.query_row(
        "SELECT 1 FROM app_passwords WHERE user = ?1 AND token_hash = ?2",
        rusqlite::params![user, token_hash],
        |_| Ok(()),
    )
    .is_ok()
}

pub(crate) fn check_basic_auth(headers: &HeaderMap, state: &AppState) -> Option<String> {
    let raw = headers.get("Authorization")?.to_str().ok()?;

    // Fast path: return cached username if this exact header was verified recently.
    if let Ok(cache) = auth_cache().lock() {
        if let Some((user, expires)) = cache.get(raw) {
            if Instant::now() < *expires && user_exists(state, user) {
                return Some(user.clone());
            }
        }
    }

    let verified_user = if let Some(token) = raw.strip_prefix("Bearer ") {
        let token = token.trim();
        all_usernames(state)
            .into_iter()
            .find(|u| verify_user_secret(state, u, token))
    } else {
        let encoded = raw.strip_prefix("Basic ")?;
        let decoded = base64_decode(encoded)?;
        let (user, pass) = decoded.split_once(':')?;
        if verify_user_secret(state, user, pass) {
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
