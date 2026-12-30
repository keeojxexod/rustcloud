use axum::{
    body::Bytes,
    extract::{Path, Query, State},
    http::{HeaderMap, HeaderValue, StatusCode, Uri},
    response::{IntoResponse, Response},
};
use rand::Rng;
use rusqlite::{params, Connection, OptionalExtension};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::OnceLock;
use std::time::Duration;
use tokio::sync::broadcast;

use crate::auth::{check_basic_auth, unauthorized, user_exists};
use crate::ocs::{ocs_error, ocs_response};
use crate::state::AppState;


pub mod avatars;
pub mod chat;
pub mod notifications;
pub mod participants;
pub mod polls;
pub mod rooms;
#[cfg(test)]
mod tests;

pub use avatars::*;
pub use chat::*;
pub use notifications::*;
pub use participants::*;
pub use polls::*;
pub use rooms::*;

pub const ROOM_TYPE_ONE_TO_ONE: i64 = 1;


pub const ROOM_TYPE_GROUP: i64 = 2;


pub const ROOM_TYPE_PUBLIC: i64 = 3;


pub const ROOM_TYPE_NOTE_TO_SELF: i64 = 6;


const PARTICIPANT_OWNER: i64 = 1;


const PARTICIPANT_MODERATOR: i64 = 2;


const PARTICIPANT_USER: i64 = 3;


fn is_moderator(ptype: i64) -> bool {
    ptype == PARTICIPANT_OWNER || ptype == PARTICIPANT_MODERATOR
}


const PERM_CHAT: i64 = 128;


const PERM_REACT: i64 = 256;

// Default attendee permissions: CALL (2 | 4 | 16 | 32 | 64) | CHAT (128) | REACT (256) = 502


const DEFAULT_PERMISSIONS: i64 = 2 | 4 | 16 | 32 | 64 | PERM_CHAT | PERM_REACT;


fn resolve_room_perms(

    conn: &Connection,

    rid: i64,

    user: &str,

    ptype: i64,

) -> rusqlite::Result<(i64, i64, i64, i64, i64, i64)> {
    let (read_only, def_p): (i64, i64) = conn.query_row(
        "SELECT read_only, COALESCE(default_permissions, 502)
         FROM talk_rooms WHERE id = ?1",
        params![rid],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let raw_att: i64 = conn
        .query_row(
            "SELECT COALESCE(permissions, -1) FROM talk_participants WHERE room_id = ?1 AND user_id = ?2",
            params![rid, user],
            |r| r.get(0),
        )
        .unwrap_or(-1);
    let att_perms = if raw_att < 0 { 0 } else { raw_att };
    let eff_perms = if is_moderator(ptype) {
        DEFAULT_PERMISSIONS
    } else if raw_att < 0 {
        def_p
    } else {
        raw_att
    };
    Ok((eff_perms, att_perms, def_p, read_only, 0, 0))
}


static CHAT_NOTIFY: OnceLock<broadcast::Sender<(String, i64)>> = OnceLock::new();


fn chat_notify_tx() -> &'static broadcast::Sender<(String, i64)> {
    CHAT_NOTIFY.get_or_init(|| {
        let (tx, _) = broadcast::channel(256);
        tx
    })
}


fn now_ts() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}


fn gen_token() -> String {
    const CHARS: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";
    let mut rng = rand::thread_rng();
    (0..8)
        .map(|_| CHARS[rng.gen_range(0..CHARS.len())] as char)
        .collect()
}


pub fn ensure_talk_schema(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS talk_rooms (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            token TEXT NOT NULL UNIQUE,
            room_type INTEGER NOT NULL,
            name TEXT NOT NULL DEFAULT '',
            display_name TEXT NOT NULL DEFAULT '',
            object_type TEXT NOT NULL DEFAULT '',
            object_id TEXT NOT NULL DEFAULT '',
            created_by TEXT NOT NULL,
            last_activity INTEGER NOT NULL,
            read_only INTEGER NOT NULL DEFAULT 0,
            description TEXT NOT NULL DEFAULT ''
        );
        CREATE TABLE IF NOT EXISTS talk_participants (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            room_id INTEGER NOT NULL REFERENCES talk_rooms(id) ON DELETE CASCADE,
            user_id TEXT NOT NULL,
            participant_type INTEGER NOT NULL DEFAULT 3,
            last_read_message INTEGER NOT NULL DEFAULT 0,
            is_favorite INTEGER NOT NULL DEFAULT 0,
            notification_level INTEGER NOT NULL DEFAULT 0,
            last_ping INTEGER NOT NULL DEFAULT 0,
            UNIQUE(room_id, user_id)
        );
        CREATE TABLE IF NOT EXISTS talk_messages (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            room_id INTEGER NOT NULL REFERENCES talk_rooms(id) ON DELETE CASCADE,
            actor_type TEXT NOT NULL DEFAULT 'users',
            actor_id TEXT NOT NULL,
            actor_display_name TEXT NOT NULL,
            timestamp INTEGER NOT NULL,
            message TEXT NOT NULL,
            message_type TEXT NOT NULL DEFAULT 'comment',
            system_message TEXT NOT NULL DEFAULT '',
            reference_id TEXT NOT NULL DEFAULT '',
            parent_id INTEGER,
            deleted INTEGER NOT NULL DEFAULT 0,
            last_edit_timestamp INTEGER,
            last_edit_actor_id TEXT,
            message_parameters TEXT NOT NULL DEFAULT '{}'
        );
        CREATE TABLE IF NOT EXISTS talk_reactions (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            message_id INTEGER NOT NULL REFERENCES talk_messages(id) ON DELETE CASCADE,
            user_id TEXT NOT NULL,
            reaction TEXT NOT NULL,
            timestamp INTEGER NOT NULL,
            UNIQUE(message_id, user_id, reaction)
        );
        CREATE TABLE IF NOT EXISTS talk_room_files (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            room_id INTEGER NOT NULL REFERENCES talk_rooms(id) ON DELETE CASCADE,
            owner TEXT NOT NULL,
            rel_path TEXT NOT NULL,
            file_id INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS talk_notifications (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            user_id TEXT NOT NULL,
            room_token TEXT NOT NULL,
            message_id INTEGER NOT NULL,
            subject TEXT NOT NULL,
            message TEXT NOT NULL,
            ts INTEGER NOT NULL,
            link TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_talk_messages_room_id ON talk_messages(room_id, id);
        CREATE INDEX IF NOT EXISTS idx_talk_participants_user ON talk_participants(user_id);
        CREATE TABLE IF NOT EXISTS talk_polls (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            room_id INTEGER NOT NULL REFERENCES talk_rooms(id) ON DELETE CASCADE,
            question TEXT NOT NULL,
            options_json TEXT NOT NULL,
            actor_type TEXT NOT NULL DEFAULT 'users',
            actor_id TEXT NOT NULL,
            actor_display_name TEXT NOT NULL,
            status INTEGER NOT NULL DEFAULT 0,
            result_mode INTEGER NOT NULL DEFAULT 0,
            max_votes INTEGER NOT NULL DEFAULT 1,
            created_at INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS talk_poll_votes (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            poll_id INTEGER NOT NULL REFERENCES talk_polls(id) ON DELETE CASCADE,
            user_id TEXT NOT NULL,
            option_idx INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_talk_notifications_user ON talk_notifications(user_id);
        CREATE TABLE IF NOT EXISTS talk_reminders (
            room_id INTEGER NOT NULL REFERENCES talk_rooms(id) ON DELETE CASCADE,
            message_id INTEGER NOT NULL REFERENCES talk_messages(id) ON DELETE CASCADE,
            user_id TEXT NOT NULL,
            timestamp INTEGER NOT NULL,
            PRIMARY KEY (message_id, user_id)
        );",
    )?;
    let _ = conn.execute("ALTER TABLE talk_participants ADD COLUMN notification_calls INTEGER NOT NULL DEFAULT 1", []);
    let _ = conn.execute("ALTER TABLE talk_rooms ADD COLUMN description TEXT NOT NULL DEFAULT ''", []);
    let _ = conn.execute("ALTER TABLE talk_rooms ADD COLUMN listable INTEGER NOT NULL DEFAULT 0", []);
    let _ = conn.execute("ALTER TABLE talk_rooms ADD COLUMN avatar_version TEXT NOT NULL DEFAULT ''", []);
    let _ = conn.execute("ALTER TABLE talk_rooms ADD COLUMN mention_permissions INTEGER NOT NULL DEFAULT 0", []);
    let _ = conn.execute("ALTER TABLE talk_participants ADD COLUMN in_call INTEGER NOT NULL DEFAULT 0", []);
    let _ = conn.execute("ALTER TABLE talk_rooms ADD COLUMN default_permissions INTEGER NOT NULL DEFAULT 502", []);
    let _ = conn.execute("UPDATE talk_rooms SET default_permissions = 502 WHERE default_permissions IN (384, 392)", []);
    let _ = conn.execute("ALTER TABLE talk_rooms ADD COLUMN lobby_state INTEGER NOT NULL DEFAULT 0", []);
    let _ = conn.execute("ALTER TABLE talk_rooms ADD COLUMN lobby_timer INTEGER NOT NULL DEFAULT 0", []);
    let _ = conn.execute("ALTER TABLE talk_rooms ADD COLUMN call_started_ts INTEGER NOT NULL DEFAULT 0", []);
    let _ = conn.execute("ALTER TABLE talk_rooms ADD COLUMN call_joined_count INTEGER NOT NULL DEFAULT 0", []);
    let _ = conn.execute("ALTER TABLE talk_participants ADD COLUMN is_archived INTEGER NOT NULL DEFAULT 0", []);
    let _ = conn.execute("ALTER TABLE talk_participants ADD COLUMN permissions INTEGER NOT NULL DEFAULT -1", []);
    let _ = conn.execute("ALTER TABLE talk_messages ADD COLUMN message_parameters TEXT NOT NULL DEFAULT '{}'", []);
    let _ = conn.execute("ALTER TABLE talk_messages ADD COLUMN pinned_at INTEGER", []);
    let _ = conn.execute("ALTER TABLE talk_messages ADD COLUMN pinned_until INTEGER", []);
    let _ = conn.execute("ALTER TABLE talk_messages ADD COLUMN pinned_actor_id TEXT", []);
    let _ = conn.execute("ALTER TABLE talk_rooms ADD COLUMN last_pinned_id INTEGER", []);
    let _ = conn.execute(
        "UPDATE talk_messages SET message = 'Message pinned', message_parameters = '{}' WHERE system_message IN ('message_pinned', 'message_unpinned') AND message_parameters LIKE '%chat-message%'",
        [],
    );
    Ok(())
}


pub fn db_init(state: &AppState) {
    let Ok(conn) = state.db.lock() else {
        return;
    };
    let _ = ensure_talk_schema(&conn);
}


fn with_db<F, T>(state: &AppState, f: F) -> Result<T, String>

where

    F: FnOnce(&Connection) -> rusqlite::Result<T>,

{
    let conn = state.db.lock().map_err(|_| "DB lock poisoned".to_string())?;
    ensure_talk_schema(&conn).map_err(|e| e.to_string())?;
    f(&conn).map_err(|e| e.to_string())
}


fn url_decode_form(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                if let (Some(h), Some(l)) = (
                    (bytes[i + 1] as char).to_digit(16),
                    (bytes[i + 2] as char).to_digit(16),
                ) {
                    out.push((h * 16 + l) as u8);
                    i += 3;
                    continue;
                }
                out.push(bytes[i]);
                i += 1;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}


fn insert_form_pairs(map: &mut serde_json::Map<String, Value>, text: &str) {
    for pair in text.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k_raw, v_raw) = pair.split_once('=').unwrap_or((pair, ""));
        let key = url_decode_form(k_raw);
        let val = url_decode_form(v_raw);
        if let Some(base) = key.strip_suffix("[]") {
            let entry = map
                .entry(base.to_string())
                .or_insert_with(|| Value::Array(Vec::new()));
            if let Value::Array(arr) = entry {
                arr.push(Value::String(val));
            }
        } else {
            map.insert(key, Value::String(val));
        }
    }
}


fn parse_request_params(headers: &HeaderMap, uri: &Uri, body: &Bytes) -> Value {
    let mut map = serde_json::Map::new();
    if let Some(q) = uri.query() {
        insert_form_pairs(&mut map, q);
    }
    let ct = headers
        .get(axum::http::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();
    if ct.contains("application/json") || body.starts_with(b"{") {
        if let Ok(Value::Object(bmap)) = serde_json::from_slice::<Value>(body) {
            for (k, v) in bmap {
                map.insert(k, v);
            }
            return Value::Object(map);
        }
    }
    if !body.is_empty() {
        let text = String::from_utf8_lossy(body);
        insert_form_pairs(&mut map, &text);
    }
    Value::Object(map)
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


fn val_bool(v: &Value, key: &str) -> bool {
    v.get(key).is_some_and(|x| match x {
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_i64().unwrap_or(0) != 0,
        Value::String(s) => matches!(s.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"),
        _ => false,
    })
}


#[derive(Clone)]
struct MsgRow {
    id: i64,
    token: String,
    actor_type: String,
    actor_id: String,
    actor_display_name: String,
    timestamp: i64,
    message: String,
    message_type: String,
    system_message: String,
    reference_id: String,
    parent_id: Option<i64>,
    deleted: bool,
    last_edit_timestamp: Option<i64>,
    last_edit_actor_id: Option<String>,
    message_parameters: String,
    pinned_at: Option<i64>,
    pinned_until: Option<i64>,
    pinned_actor_id: Option<String>,
}


fn load_message_by_id(conn: &Connection, token: &str, msg_id: i64) -> rusqlite::Result<Option<MsgRow>> {
    conn.query_row(
        "SELECT m.id, r.token, m.actor_type, m.actor_id, m.actor_display_name, m.timestamp,
                m.message, m.message_type, m.system_message, m.reference_id, m.parent_id,
                m.deleted, m.last_edit_timestamp, m.last_edit_actor_id,
                COALESCE(m.message_parameters, '{}'),
                m.pinned_at, m.pinned_until, m.pinned_actor_id
         FROM talk_messages m
         JOIN talk_rooms r ON r.id = m.room_id
         WHERE m.id = ?1",
        params![msg_id],
        |row| {
            Ok(MsgRow {
                id: row.get(0)?,
                token: if token.is_empty() { row.get(1)? } else { token.to_string() },
                actor_type: row.get(2)?,
                actor_id: row.get(3)?,
                actor_display_name: row.get(4)?,
                timestamp: row.get(5)?,
                message: row.get(6)?,
                message_type: row.get(7)?,
                system_message: row.get(8)?,
                reference_id: row.get(9)?,
                parent_id: row.get(10)?,
                deleted: row.get::<_, i64>(11)? != 0,
                last_edit_timestamp: row.get(12)?,
                last_edit_actor_id: row.get(13)?,
                message_parameters: row.get(14)?,
                pinned_at: row.get(15)?,
                pinned_until: row.get(16)?,
                pinned_actor_id: row.get(17)?,
            })
        },
    )
    .optional()
}


fn format_message(conn: &Connection, m: &MsgRow, include_parent: bool) -> Value {
    format_message_for(conn, m, include_parent, None)
}


fn format_message_for(conn: &Connection, m: &MsgRow, include_parent: bool, viewer: Option<&str>) -> Value {
    let mut obj = serde_json::Map::new();
    obj.insert("id".into(), json!(m.id));
    obj.insert("token".into(), json!(m.token));
    obj.insert("actorType".into(), json!(m.actor_type));
    obj.insert("actorId".into(), json!(m.actor_id));
    obj.insert("actorDisplayName".into(), json!(m.actor_display_name));
    obj.insert("timestamp".into(), json!(m.timestamp));
    let display_msg = if m.system_message == "call_started"
        && (m.message == "Outgoing call" || m.message == "\u{0418}\u{0441}\u{0445}\u{043e}\u{0434}\u{044f}\u{0449}\u{0438}\u{0439} \u{0432}\u{044b}\u{0437}\u{043e}\u{0432}")
    {
        if let Some(v) = viewer {
            if v != m.actor_id {
                "Incoming call".to_string()
            } else {
                "Outgoing call".to_string()
            }
        } else {
            "Outgoing call".to_string()
        }
    } else {
        m.message.clone()
    };
    obj.insert("message".into(), json!(display_msg));
    let mut mparams: Value = serde_json::from_str(&m.message_parameters).unwrap_or_else(|_| json!({}));
    if let Some(map) = mparams.as_object_mut() {
        for (k, v) in map.iter_mut() {
            if !v.is_object() {
                let s = v.as_str().map(|x| x.to_string()).unwrap_or_else(|| v.to_string());
                *v = json!({ "type": k, "id": s, "name": s });
            }
        }
    }
    obj.insert("messageParameters".into(), mparams);
    obj.insert("messageType".into(), json!(m.message_type));
    obj.insert("systemMessage".into(), json!(m.system_message));
    obj.insert("isReplyable".into(), json!(!m.deleted && m.message_type == "comment"));
    obj.insert("referenceId".into(), json!(m.reference_id));
    obj.insert("threadId".into(), json!(m.parent_id.unwrap_or(m.id)));
    let mut rx_map = serde_json::Map::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT reaction, COUNT(*) FROM talk_reactions WHERE message_id = ?1 GROUP BY reaction",
    ) {
        if let Ok(rows) = stmt.query_map(params![m.id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
        }) {
            for (emoji, cnt) in rows.filter_map(Result::ok) {
                rx_map.insert(emoji, json!(cnt));
            }
        }
    }
    obj.insert("reactions".into(), Value::Object(rx_map));
    if let Some(u) = viewer {
        let mut self_rx = Vec::new();
        if let Ok(mut stmt) = conn.prepare(
            "SELECT reaction FROM talk_reactions WHERE message_id = ?1 AND user_id = ?2",
        ) {
            if let Ok(rows) = stmt.query_map(params![m.id, u], |r| r.get::<_, String>(0)) {
                for emoji in rows.filter_map(Result::ok) {
                    self_rx.push(json!(emoji));
                }
            }
        }
        obj.insert("reactionsSelf".into(), Value::Array(self_rx));
    }
    obj.insert("expirationTimestamp".into(), json!(0));
    obj.insert("markdown".into(), json!(m.message_type != "system"));
    if m.deleted {
        obj.insert("deleted".into(), json!(true));
    }
    if let (Some(ts), Some(editor)) = (m.last_edit_timestamp, m.last_edit_actor_id.as_ref()) {
        obj.insert("lastEditTimestamp".into(), json!(ts));
        obj.insert("lastEditActorType".into(), json!("users"));
        obj.insert("lastEditActorId".into(), json!(editor));
        obj.insert("lastEditActorDisplayName".into(), json!(editor));
    }
    if let Some(pat) = m.pinned_at {
        let mut meta = serde_json::Map::new();
        meta.insert("pinnedAt".into(), json!(pat));
        if let Some(pu) = m.pinned_until {
            meta.insert("pinnedUntil".into(), json!(pu));
        }
        if let Some(ref pactor) = m.pinned_actor_id {
            meta.insert("pinnedActorType".into(), json!("users"));
            meta.insert("pinnedActorId".into(), json!(pactor));
            meta.insert("pinnedActorDisplayName".into(), json!(pactor));
        }
        obj.insert("metaData".into(), Value::Object(meta));
    }
    if include_parent {
        if let Some(pid) = m.parent_id {
            if let Ok(Some(parent)) = load_message_by_id(conn, &m.token, pid) {
                if parent.deleted && m.system_message != "message_deleted" {
                    obj.insert("parent".into(), json!({ "id": parent.id, "deleted": true }));
                } else {
                    obj.insert("parent".into(), format_message(conn, &parent, false));
                }
            }
        }
    }
    Value::Object(obj)
}


fn last_common_read_for_room(conn: &Connection, room_id: i64) -> i64 {
    conn.query_row(
        "SELECT COALESCE(MIN(last_read_message), 0) FROM talk_participants WHERE room_id = ?1",
        params![room_id],
        |r| r.get(0),
    )
    .unwrap_or(0)
}


fn resolve_room_display_name(
    conn: &Connection,
    room_id: i64,
    room_type: i64,
    name: &str,
    viewer: &str,
) -> (String, String) {
    if room_type == ROOM_TYPE_NOTE_TO_SELF {
        return ("Note to self".to_string(), viewer.to_string());
    }
    if room_type == ROOM_TYPE_ONE_TO_ONE {
        let other: Option<String> = conn
            .query_row(
                "SELECT user_id FROM talk_participants WHERE room_id = ?1 AND user_id != ?2 LIMIT 1",
                params![room_id, viewer],
                |r| r.get(0),
            )
            .optional()
            .unwrap_or(None);
        if let Some(other_id) = other {
            return (other_id.clone(), other_id);
        }
    }
    let disp = if name.is_empty() {
        "Conversation".to_string()
    } else {
        name.to_string()
    };
    (disp, name.to_string())
}


fn build_room_json(
    conn: &Connection,
    room_id: i64,
    user: &str,
    include_last_message: bool,
    session_id: &str,
) -> rusqlite::Result<Option<Value>> {
    let room_row = conn
        .query_row(
            "SELECT r.token, r.room_type, r.name, r.object_type, r.object_id, r.last_activity, r.read_only,
                    p.id, p.participant_type, p.last_read_message, p.is_favorite, p.notification_level, p.last_ping,
                    COALESCE(r.description, ''), COALESCE(r.listable, 0), COALESCE(r.avatar_version, ''), COALESCE(p.is_archived, 0),
                    COALESCE(r.mention_permissions, 0), COALESCE(p.notification_calls, 1)
             FROM talk_rooms r
             JOIN talk_participants p ON p.room_id = r.id AND p.user_id = ?2
             WHERE r.id = ?1",
            params![room_id, user],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, i64>(5)?,
                    row.get::<_, i64>(6)?,
                    row.get::<_, i64>(7)?,
                    row.get::<_, i64>(8)?,
                    row.get::<_, i64>(9)?,
                    row.get::<_, i64>(10)?,
                    row.get::<_, i64>(11)?,
                    row.get::<_, i64>(12)?,
                    row.get::<_, String>(13)?,
                    row.get::<_, i64>(14)?,
                    row.get::<_, String>(15)?,
                    row.get::<_, i64>(16)?,
                    row.get::<_, i64>(17)?,
                    row.get::<_, i64>(18)?,
                ))
            },
        )
        .optional()?;

    let Some((
        token,
        room_type,
        raw_name,
        object_type,
        object_id,
        last_activity,
        read_only,
        attendee_id,
        participant_type,
        last_read_message,
        is_favorite,
        notification_level,
        last_ping,
        description,
        listable_col,
        avatar_version,
        is_archived,
        mention_permissions,
        notification_calls,
    )) = room_row
    else {
        return Ok(None);
    };

    let (display_name, room_name) =
        resolve_room_display_name(conn, room_id, room_type, &raw_name, user);

    let unread_messages: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM talk_messages WHERE room_id = ?1 AND id > ?2 AND deleted = 0 AND actor_id != ?3 AND message_type != 'system'",
            params![room_id, last_read_message, user],
            |r| r.get(0),
        )
        .unwrap_or(0);

    let last_common_read = last_common_read_for_room(conn, room_id);

    let last_message_val = if include_last_message {
        let last_id: Option<i64> = conn
            .query_row(
                "SELECT id FROM talk_messages WHERE room_id = ?1 ORDER BY id DESC LIMIT 1",
                params![room_id],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(lid) = last_id {
            load_message_by_id(conn, &token, lid)?.map(|m| format_message(conn, &m, false))
        } else {
            None
        }
    } else {
        None
    };

    let mut obj = serde_json::Map::new();
    obj.insert("id".into(), json!(room_id));
    obj.insert("token".into(), json!(token));
    obj.insert("type".into(), json!(room_type));
    obj.insert("name".into(), json!(room_name));
    obj.insert("displayName".into(), json!(display_name));
    obj.insert("objectType".into(), json!(object_type));
    obj.insert("objectId".into(), json!(object_id));
    obj.insert("participantType".into(), json!(participant_type));
    obj.insert("participantFlags".into(), json!(0));
    let my_in_call: i64 = conn
        .query_row(
            "SELECT in_call FROM talk_participants WHERE room_id = ?1 AND user_id = ?2",
            rusqlite::params![room_id, user],
            |r| r.get(0),
        )
        .unwrap_or(0);
    let has_call: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM talk_participants WHERE room_id = ?1 AND in_call > 0)",
            rusqlite::params![room_id],
            |r| r.get::<_, i64>(0),
        )
        .unwrap_or(0)
        != 0;
    let active_session_id = crate::signaling::room_user_sessions(&token, user)
        .into_iter()
        .next()
        .unwrap_or_else(|| session_id.to_string());

    obj.insert("readOnly".into(), json!(read_only));
    obj.insert("hasPassword".into(), json!(false));
    obj.insert("hasCall".into(), json!(has_call));
    obj.insert("canStartCall".into(), json!(true));
    obj.insert("lastActivity".into(), json!(last_activity));
    obj.insert("isFavorite".into(), json!(is_favorite != 0));
    let eff_notify_level = if notification_level == 0 {
        if room_type == ROOM_TYPE_ONE_TO_ONE || room_type == ROOM_TYPE_NOTE_TO_SELF {
            1
        } else {
            2
        }
    } else {
        notification_level
    };
    obj.insert("notificationLevel".into(), json!(eff_notify_level));
    obj.insert("notificationCalls".into(), json!(notification_calls));
    let (eff_perms, att_perms, def_perms, _, lobby_state, lobby_timer) =
        resolve_room_perms(conn, room_id, user, participant_type)?;
    obj.insert("lobbyState".into(), json!(lobby_state));
    obj.insert("lobbyTimer".into(), json!(lobby_timer));
    obj.insert("sipEnabled".into(), json!(0));
    obj.insert("canEnableSIP".into(), json!(false));
    obj.insert("actorType".into(), json!("users"));
    obj.insert("actorId".into(), json!(user));
    obj.insert("attendeeId".into(), json!(attendee_id));
    obj.insert("attendeePin".into(), Value::Null);
    obj.insert("attendeePermissions".into(), json!(att_perms));
    obj.insert("defaultPermissions".into(), json!(def_perms));
    obj.insert("callPermissions".into(), json!(eff_perms));
    obj.insert("permissions".into(), json!(eff_perms));
    if room_type == ROOM_TYPE_ONE_TO_ONE {
        obj.insert("status".into(), json!("online"));
        obj.insert("statusIcon".into(), Value::Null);
        obj.insert("statusMessage".into(), Value::Null);
        obj.insert("statusClearAt".into(), Value::Null);
    }
    obj.insert("sessionId".into(), json!(active_session_id));
    obj.insert("lastPing".into(), json!(last_ping));
    obj.insert("lastReadMessage".into(), json!(last_read_message));
    obj.insert("lastCommonReadMessage".into(), json!(last_common_read));
    let last_pinned_id: Option<i64> = conn
        .query_row(
            "SELECT last_pinned_id FROM talk_rooms WHERE id = ?1",
            params![room_id],
            |r| r.get(0),
        )
        .optional()
        .unwrap_or(None)
        .flatten();
    obj.insert("lastPinnedId".into(), json!(last_pinned_id.unwrap_or(0)));
    obj.insert("hiddenPinnedId".into(), json!(0));
    obj.insert("hasScheduledMessages".into(), json!(false));
    obj.insert("isImportant".into(), json!(false));
    obj.insert("isSensitive".into(), json!(false));
    obj.insert("tagIds".into(), json!([]));
    obj.insert("breakoutRoomMode".into(), json!(0));
    obj.insert("breakoutRoomStatus".into(), json!(0));
    obj.insert("liveTranscriptionLanguageId".into(), json!(""));
    obj.insert("attributes".into(), json!([]));
    obj.insert("unreadMessages".into(), json!(unread_messages));
    obj.insert("unreadMention".into(), json!(false));
    obj.insert("unreadMentionDirect".into(), json!(false));
    obj.insert("canLeaveConversation".into(), json!(room_type != ROOM_TYPE_ONE_TO_ONE && room_type != ROOM_TYPE_NOTE_TO_SELF));
    obj.insert("canDeleteConversation".into(), json!(participant_type == PARTICIPANT_OWNER && room_type != ROOM_TYPE_ONE_TO_ONE && room_type != ROOM_TYPE_NOTE_TO_SELF));
    obj.insert("description".into(), json!(description));
    let is_custom_avatar = !avatar_version.is_empty();
    let eff_avatar_version = if is_custom_avatar {
        avatar_version
    } else {
        "v4".to_string()
    };
    obj.insert("avatarVersion".into(), json!(eff_avatar_version));
    obj.insert("isCustomAvatar".into(), json!(is_custom_avatar || room_type == ROOM_TYPE_NOTE_TO_SELF));
    obj.insert("callFlag".into(), json!(my_in_call));
    obj.insert("callRecording".into(), json!(0));
    obj.insert("callStartTime".into(), json!(0));
    obj.insert("recordingConsent".into(), json!(0));
    let eff_listable = if listable_col > 0 {
        listable_col
    } else if room_type == ROOM_TYPE_PUBLIC {
        2
    } else {
        0
    };
    obj.insert("listable".into(), json!(eff_listable));
    obj.insert("messageExpiration".into(), json!(0));
    obj.insert("isArchived".into(), json!(is_archived != 0));
    obj.insert("mentionPermissions".into(), json!(mention_permissions));
    if let Some(lm) = last_message_val {
        obj.insert("lastMessage".into(), lm);
    }

    Ok(Some(Value::Object(obj)))
}


fn find_room_for_user(conn: &Connection, token: &str, user: &str) -> rusqlite::Result<Option<(i64, i64, i64)>> {
    conn.query_row(
        "SELECT r.id, r.room_type, p.participant_type
         FROM talk_rooms r
         JOIN talk_participants p ON p.room_id = r.id AND p.user_id = ?2
         WHERE r.token = ?1",
        params![token, user],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )
    .optional()
}


fn ensure_note_to_self_room(conn: &Connection, user: &str) -> rusqlite::Result<i64> {
    if let Some(rid) = conn
        .query_row(
            "SELECT id FROM talk_rooms WHERE room_type = ?1 AND object_type = 'note_to_self' AND object_id = ?2",
            params![ROOM_TYPE_NOTE_TO_SELF, user],
            |r| r.get::<_, i64>(0),
        )
        .optional()?
    {
        return Ok(rid);
    }
    let token = gen_token();
    let ts = now_ts();
    conn.execute(
        "INSERT INTO talk_rooms (token, room_type, name, display_name, object_type, object_id, created_by, last_activity)
         VALUES (?1, ?2, '', 'Note to self', 'note_to_self', ?3, ?3, ?4)",
        params![token, ROOM_TYPE_NOTE_TO_SELF, user, ts],
    )?;
    let rid = conn.last_insert_rowid();
    conn.execute(
        "INSERT INTO talk_participants (room_id, user_id, participant_type) VALUES (?1, ?2, ?3)",
        params![rid, user, PARTICIPANT_OWNER],
    )?;
    Ok(rid)
}


fn default_true() -> bool {
    true
}


async fn set_room_public_inner(
    state: AppState,
    headers: HeaderMap,
    uri: Uri,
    token: String,
    is_public: bool,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    let res = with_db(&state, |conn| {
        let Some((rid, rtype, ptype)) = find_room_for_user(conn, &token, &user)? else {
            return Ok(Err(StatusCode::NOT_FOUND));
        };
        if !is_moderator(ptype) || rtype == ROOM_TYPE_ONE_TO_ONE || rtype == ROOM_TYPE_NOTE_TO_SELF {
            return Ok(Err(StatusCode::FORBIDDEN));
        }
        let new_type = if is_public { ROOM_TYPE_PUBLIC } else { ROOM_TYPE_GROUP };
        conn.execute("UPDATE talk_rooms SET room_type = ?1 WHERE id = ?2", params![new_type, rid])?;
        Ok(Ok(build_room_json(conn, rid, &user, true, "0")?))
    });
    match res {
        Ok(Ok(Some(data))) => ocs_response(data, &headers, &uri),
        Ok(Ok(None)) | Ok(Err(StatusCode::NOT_FOUND)) => ocs_error("Room not found", StatusCode::NOT_FOUND, &headers, &uri),
        Ok(Err(st)) => ocs_error("Forbidden", st, &headers, &uri),
        Err(e) => ocs_error(&e, StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
    }
}


