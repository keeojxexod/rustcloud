//! Nextcloud `user_status` OCS API backed by SQLite (`user_statuses`).
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::response::Response;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};

use crate::auth::{check_basic_auth, unauthorized};
use crate::ocs::{ocs_error, ocs_response};
use crate::state::AppState;

fn now_ts() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

pub fn ensure_user_status_schema(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS user_statuses (
            user_id TEXT PRIMARY KEY,
            status TEXT NOT NULL DEFAULT 'online',
            status_is_user_defined INTEGER NOT NULL DEFAULT 0,
            message TEXT,
            message_is_predefined INTEGER NOT NULL DEFAULT 0,
            message_id TEXT,
            icon TEXT,
            clear_at INTEGER,
            updated_at INTEGER NOT NULL DEFAULT 0
        );",
    )
}

fn with_db<F, T>(state: &AppState, f: F) -> Result<T, String>
where
    F: FnOnce(&Connection) -> rusqlite::Result<T>,
{
    let conn = state.db.lock().map_err(|_| "DB lock poisoned".to_string())?;
    ensure_user_status_schema(&conn).map_err(|e| e.to_string())?;
    f(&conn).map_err(|e| e.to_string())
}

fn parse_params(headers: &HeaderMap, uri: &Uri, body: &[u8]) -> Value {
    let mut map = serde_json::Map::new();
    if let Some(q) = uri.query() {
        for (k, v) in url_decode_pairs(q) {
            map.insert(k, Value::String(v));
        }
    }
    let ct = headers
        .get("Content-Type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if ct.contains("application/json") || body.first().is_some_and(|b| *b == b'{') {
        if let Ok(Value::Object(obj)) = serde_json::from_slice::<Value>(body) {
            for (k, v) in obj {
                map.insert(k, v);
            }
        }
    } else if !body.is_empty() {
        if let Ok(s) = std::str::from_utf8(body) {
            for (k, v) in url_decode_pairs(s) {
                map.insert(k, Value::String(v));
            }
        }
    }
    Value::Object(map)
}

fn url_decode_pairs(q: &str) -> Vec<(String, String)> {
    q.split('&')
        .filter(|p| !p.is_empty())
        .filter_map(|p| {
            let (k, v) = p.split_once('=')?;
            Some((pct_decode(k), pct_decode(v)))
        })
        .collect()
}

fn pct_decode(s: &str) -> String {
    let s = s.replace('+', " ");
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn val_str(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(|x| match x {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    })
}

fn val_i64(v: &Value, key: &str) -> Option<i64> {
    v.get(key).and_then(|x| match x {
        Value::Number(n) => n.as_i64(),
        Value::String(s) => s.trim().parse::<i64>().ok(),
        _ => None,
    })
}

fn predefined_text(id: &str) -> (&'static str, &'static str) {
    match id {
        "meeting" => ("📅", "In a meeting"),
        "commuting" => ("🚌", "Commuting"),
        "remote-work" => ("🏡", "Working remotely"),
        "sick-leave" => ("🤒", "Out sick"),
        "vacationing" => ("🌴", "Vacationing"),
        _ => ("💬", "Busy"),
    }
}

pub fn load_status_for_conn(conn: &Connection, user_id: &str) -> Value {
    let _ = ensure_user_status_schema(conn);
    let row: Option<(String, i64, Option<String>, i64, Option<String>, Option<String>, Option<i64>)> = conn
        .query_row(
            "SELECT status, status_is_user_defined, message, message_is_predefined, message_id, icon, clear_at
             FROM user_statuses WHERE user_id = ?1",
            params![user_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)),
        )
        .optional()
        .unwrap_or(None);

    let now = now_ts();
    let (status, user_def, mut message, mut is_pre, mut message_id, mut icon, mut clear_at) = row.unwrap_or_else(|| {
        ("online".to_string(), 0, None, 0, None, None, None)
    });
    if let Some(ca) = clear_at {
        if ca > 0 && now >= ca {
            let _ = conn.execute(
                "UPDATE user_statuses SET message = NULL, message_is_predefined = 0, message_id = NULL, icon = NULL, clear_at = NULL WHERE user_id = ?1",
                params![user_id],
            );
            message = None;
            is_pre = 0;
            message_id = None;
            icon = None;
            clear_at = None;
        }
    }
    json!({
        "userId": user_id,
        "message": message,
        "messageId": message_id,
        "messageIsPredefined": is_pre != 0,
        "icon": icon,
        "clearAt": clear_at,
        "status": status,
        "statusIsUserDefined": user_def != 0
    })
}

pub fn load_status(state: &AppState, user_id: &str) -> Value {
    with_db(state, |conn| Ok(load_status_for_conn(conn, user_id)))
        .unwrap_or_else(|_| {
            json!({
                "userId": user_id,
                "message": Value::Null,
                "messageIsPredefined": false,
                "icon": Value::Null,
                "clearAt": Value::Null,
                "status": "online",
                "statusIsUserDefined": false
            })
        })
}

pub async fn user_status_get(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    ocs_response(load_status(&state, &user), &headers, &uri)
}

pub async fn user_status_set_status(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
    body: Bytes,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    let params = parse_params(&headers, &uri, &body);
    let status = val_str(&params, "statusType").unwrap_or_else(|| "online".to_string());
    if !matches!(status.as_str(), "online" | "away" | "dnd" | "invisible" | "offline") {
        return ocs_error("Invalid statusType", StatusCode::BAD_REQUEST, &headers, &uri);
    }
    let ts = now_ts();
    let res = with_db(&state, |conn| {
        conn.execute(
            "INSERT INTO user_statuses (user_id, status, status_is_user_defined, updated_at)
             VALUES (?1, ?2, 1, ?3)
             ON CONFLICT(user_id) DO UPDATE SET status = excluded.status, status_is_user_defined = 1, updated_at = excluded.updated_at",
            params![user, status, ts],
        )?;
        Ok(load_status_for_conn(conn, &user))
    });
    match res {
        Ok(v) => ocs_response(v, &headers, &uri),
        Err(e) => ocs_error(&e, StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
    }
}

pub async fn user_status_set_custom_message(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
    body: Bytes,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    let params = parse_params(&headers, &uri, &body);
    let msg = val_str(&params, "message").map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let icon = val_str(&params, "statusIcon")
        .or_else(|| val_str(&params, "icon"))
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let clear_at = val_i64(&params, "clearAt").filter(|&v| v > 0);
    let ts = now_ts();
    let res = with_db(&state, |conn| {
        conn.execute(
            "INSERT INTO user_statuses (user_id, message, message_is_predefined, message_id, icon, clear_at, updated_at)
             VALUES (?1, ?2, 0, NULL, ?3, ?4, ?5)
             ON CONFLICT(user_id) DO UPDATE SET
               message = excluded.message,
               message_is_predefined = 0,
               message_id = NULL,
               icon = excluded.icon,
               clear_at = excluded.clear_at,
               updated_at = excluded.updated_at",
            params![user, msg, icon, clear_at, ts],
        )?;
        Ok(load_status_for_conn(conn, &user))
    });
    match res {
        Ok(v) => ocs_response(v, &headers, &uri),
        Err(e) => ocs_error(&e, StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
    }
}

pub async fn user_status_set_predefined_message(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
    body: Bytes,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    let params = parse_params(&headers, &uri, &body);
    let mid = val_str(&params, "messageId").unwrap_or_else(|| "meeting".to_string());
    let (icon, msg) = predefined_text(&mid);
    let clear_at = val_i64(&params, "clearAt").filter(|&v| v > 0);
    let ts = now_ts();
    let res = with_db(&state, |conn| {
        conn.execute(
            "INSERT INTO user_statuses (user_id, message, message_is_predefined, message_id, icon, clear_at, updated_at)
             VALUES (?1, ?2, 1, ?3, ?4, ?5, ?6)
             ON CONFLICT(user_id) DO UPDATE SET
               message = excluded.message,
               message_is_predefined = 1,
               message_id = excluded.message_id,
               icon = excluded.icon,
               clear_at = excluded.clear_at,
               updated_at = excluded.updated_at",
            params![user, msg, mid, icon, clear_at, ts],
        )?;
        Ok(load_status_for_conn(conn, &user))
    });
    match res {
        Ok(v) => ocs_response(v, &headers, &uri),
        Err(e) => ocs_error(&e, StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
    }
}

pub async fn user_status_clear_message(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    let res = with_db(&state, |conn| {
        conn.execute(
            "UPDATE user_statuses SET message = NULL, message_is_predefined = 0, message_id = NULL, icon = NULL, clear_at = NULL WHERE user_id = ?1",
            params![user],
        )?;
        Ok(load_status_for_conn(conn, &user))
    });
    match res {
        Ok(v) => ocs_response(v, &headers, &uri),
        Err(e) => ocs_error(&e, StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
    }
}

pub async fn user_status_reset(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    let res = with_db(&state, |conn| {
        conn.execute("DELETE FROM user_statuses WHERE user_id = ?1", params![user])?;
        Ok(load_status_for_conn(conn, &user))
    });
    match res {
        Ok(v) => ocs_response(v, &headers, &uri),
        Err(e) => ocs_error(&e, StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
    }
}

pub async fn user_status_heartbeat(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
    body: Bytes,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    let params = parse_params(&headers, &uri, &body);
    let st = val_str(&params, "status").unwrap_or_else(|| "online".to_string());
    let ts = now_ts();
    let res = with_db(&state, |conn| {
        conn.execute(
            "INSERT INTO user_statuses (user_id, status, status_is_user_defined, updated_at)
             VALUES (?1, ?2, 0, ?3)
             ON CONFLICT(user_id) DO UPDATE SET
               status = CASE WHEN user_statuses.status_is_user_defined = 0 THEN excluded.status ELSE user_statuses.status END,
               updated_at = excluded.updated_at",
            params![user, st, ts],
        )?;
        Ok(load_status_for_conn(conn, &user))
    });
    match res {
        Ok(v) => ocs_response(v, &headers, &uri),
        Err(e) => ocs_error(&e, StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
    }
}

pub async fn user_status_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
) -> Response {
    if check_basic_auth(&headers, &state).is_none() {
        return unauthorized();
    }
    let users: Vec<String> = state.users.keys().cloned().collect();
    let res = with_db(&state, |conn| {
        let mut out = Vec::with_capacity(users.len());
        for u in &users {
            out.push(load_status_for_conn(conn, u));
        }
        Ok(Value::Array(out))
    });
    match res {
        Ok(v) => ocs_response(v, &headers, &uri),
        Err(e) => ocs_error(&e, StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
    }
}

pub async fn user_status_get_other(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
    Path(user_id): Path<String>,
) -> Response {
    if check_basic_auth(&headers, &state).is_none() {
        return unauthorized();
    }
    ocs_response(load_status(&state, &user_id), &headers, &uri)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};
    use tokio::sync::broadcast;

    fn test_state() -> (AppState, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("rc-ustatus-{}", rand::random::<u64>()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut users = HashMap::new();
        users.insert("alice".into(), crate::users::hash_password("pw"));
        let db = rusqlite::Connection::open_in_memory().unwrap();
        let (push_tx, _) = broadcast::channel(8);
        let state = AppState {
            data_dir: dir.clone(),
            public_base_url: None,
            port: 8080,
            max_versions: crate::config::DEFAULT_MAX_VERSIONS,
            uploads_root: dir.join("uploads"),
            users,
            user_roots: HashMap::new(),
            login_flow: Arc::new(Mutex::new(HashMap::new())),
            push_tx,
            db: Arc::new(Mutex::new(db)),
            db_read: Arc::new(Mutex::new(Vec::new())),
            locks: Arc::new(Mutex::new(HashMap::new())),
        };
        (state, dir)
    }

    #[tokio::test]
    async fn test_user_status_lifecycle() {
        let (state, dir) = test_state();
        let mut h = HeaderMap::new();
        h.insert(axum::http::header::AUTHORIZATION, "Basic YWxpY2U6cHc=".parse().unwrap());
        let r1 = user_status_set_status(
            State(state.clone()),
            h.clone(),
            Uri::from_static("/ocs/v2.php/apps/user_status/api/v1/user_status/status?format=json"),
            Bytes::from(r#"{"statusType":"dnd"}"#),
        )
        .await;
        assert_eq!(r1.status(), StatusCode::OK);

        let r2 = user_status_set_custom_message(
            State(state.clone()),
            h.clone(),
            Uri::from_static("/ocs/v2.php/apps/user_status/api/v1/user_status/message/custom?format=json"),
            Bytes::from(r#"{"message":"Coding","statusIcon":"💻"}"#),
        )
        .await;
        assert_eq!(r2.status(), StatusCode::OK);

        let st = load_status(&state, "alice");
        assert_eq!(st["status"], "dnd");
        assert_eq!(st["statusIsUserDefined"], true);
        assert_eq!(st["message"], "Coding");
        assert_eq!(st["icon"], "💻");

        let _ = user_status_clear_message(
            State(state.clone()),
            h,
            Uri::from_static("/ocs/v2.php/apps/user_status/api/v1/user_status/message?format=json"),
        )
        .await;
        let st2 = load_status(&state, "alice");
        assert!(st2["message"].is_null());
        assert_eq!(st2["status"], "dnd");
        let _ = std::fs::remove_dir_all(dir);
    }
}
