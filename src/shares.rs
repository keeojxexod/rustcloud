//! Sharing: OCS Share API + public links /s/{token}.
//!
//! Data model: the shares table in index.db.
//!   share_type: 0 — user share, 3 — public link.
//!   item_source — path inside the owner's root (as in the files/dirs DB).
//!   permissions: 1=read 2=update 4=create 8=delete 16=reshare.
//!
//! Public link: the /s/{token} page (web interface: browse the folder,
//! download files, folders as a zip archive) + the public.php/webdav WebDAV proxy
//! with the token as the login (for rclone and similar tools).
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path as AxumPath, State};
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::response::{IntoResponse, Response};

use crate::state::AppState;
use crate::util::*;

// ---------------------------------------------------------------- DB schema

pub(crate) fn db_init(state: &AppState) {
    let conn = state.db.lock().unwrap();
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS shares(
             id           INTEGER PRIMARY KEY AUTOINCREMENT,
             share_type   INTEGER NOT NULL,
             uid_initiator TEXT NOT NULL,
             item_type    TEXT NOT NULL,
             item_source  TEXT NOT NULL,
             file_target  TEXT NOT NULL,
             permissions  INTEGER NOT NULL,
             token        TEXT,
             expiration   TEXT,
             stime        INTEGER NOT NULL);
         CREATE INDEX IF NOT EXISTS shares_token ON shares(token);
         CREATE INDEX IF NOT EXISTS shares_init ON shares(uid_initiator, id DESC);",
    )
    .expect("shares: схема");
    // Soft migration: settings columns (may already exist).
    for stmt in [
        "ALTER TABLE shares ADD COLUMN note TEXT",
        "ALTER TABLE shares ADD COLUMN label TEXT",
        "ALTER TABLE shares ADD COLUMN hide_download INTEGER NOT NULL DEFAULT 0",
        "ALTER TABLE shares ADD COLUMN password TEXT",
        "ALTER TABLE shares ADD COLUMN share_with TEXT",
    ] {
        let _ = conn.execute(stmt, []);
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Share {
    pub id: i64,
    pub share_type: i64,
    pub uid_initiator: String,
    pub item_type: String,
    pub item_source: String,
    pub file_target: String,
    pub permissions: i64,
    pub token: Option<String>,
    pub stime: i64,
    pub note: Option<String>,
    pub label: Option<String>,
    pub hide_download: i64,
    pub password: Option<String>,
    pub expiration: Option<String>,
    pub share_with: Option<String>,
}

fn row_to_share(r: &rusqlite::Row) -> rusqlite::Result<Share> {
    Ok(Share {
        id: r.get(0)?,
        share_type: r.get(1)?,
        uid_initiator: r.get(2)?,
        item_type: r.get(3)?,
        item_source: r.get(4)?,
        file_target: r.get(5)?,
        permissions: r.get(6)?,
        token: r.get(7)?,
        stime: r.get(8)?,
        note: r.get(9)?,
        label: r.get(10)?,
        hide_download: r.get(11).unwrap_or(0),
        password: r.get(12)?,
        expiration: r.get(13).ok().flatten(),
        share_with: r.get(14).ok().flatten(),
    })
}

const SHARE_COLS: &str = "id, share_type, uid_initiator, item_type, item_source, file_target, permissions, token, stime, note, label, hide_download, password, expiration, share_with";

/// Whether the share is expired (expireDate format is the ISO date "YYYY-MM-DD[...]", inclusive).
fn share_expired(s: &Share) -> bool {
    let Some(exp) = s.expiration.as_deref().filter(|e| e.len() >= 10) else {
        return false;
    };
    let today = {
        let d = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        // UTC date in ISO, without external libraries.
        let days = (d / 86400) as i64;
        let (y, m, dd) = civil_from_days(days);
        format!("{y:04}-{m:02}-{dd:02}")
    };
    &exp[..10] < today.as_str()
}

/// Days -> (year, month, day), Howard Hinnant's algorithm.
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

pub(crate) fn share_by_id(state: &AppState, id: i64) -> Option<Share> {
    let conn = state.db.lock().unwrap();
    conn.query_row(
        &format!("SELECT {SHARE_COLS} FROM shares WHERE id = ?1"),
        [id],
        row_to_share,
    )
    .ok()
}

pub(crate) fn share_by_token(state: &AppState, token: &str) -> Option<Share> {
    let conn = state.db.lock().unwrap();
    conn.query_row(
        &format!("SELECT {SHARE_COLS} FROM shares WHERE token = ?1"),
        [token],
        row_to_share,
    )
    .ok()
}

pub(crate) fn shares_of(state: &AppState, user: &str) -> Vec<Share> {
    let conn = state.db.lock().unwrap();
    let mut stmt = match conn.prepare(&format!(
        "SELECT {SHARE_COLS} FROM shares WHERE uid_initiator = ?1 ORDER BY id DESC"
    )) {
        Ok(s) => s,
        Err(_) => return vec![],
    };
    stmt.query_map([user], row_to_share)
        .map(|rows| rows.filter_map(|r| r.ok()).filter(|s| !share_expired(s)).collect())
        .unwrap_or_default()
}

/// Shares shared to this user (share_type = 0, shareWith = user).
pub(crate) fn shares_for_user(state: &AppState, user: &str) -> Vec<Share> {
    // Shares shared TO this user (share_type=0, share_with=user).
    let conn = state.db.lock().unwrap();
    let mut stmt = match conn.prepare(&format!(
        "SELECT {SHARE_COLS} FROM shares WHERE share_type = 0 AND share_with = ?1 ORDER BY id DESC"
    )) {
        Ok(s) => s,
        Err(_) => return vec![],
    };
    stmt.query_map([user], row_to_share)
        .map(|rows| rows.filter_map(|r| r.ok()).filter(|s| !share_expired(s)).collect())
        .unwrap_or_default()
}


/// Permission bit mask required for a DAV method on a path (NC bits:
/// 1 read, 2 update, 4 create, 8 delete). PUT on an existing item needs the
/// update bit, on a new one — the create bit; MOVE/COPY from a share need
/// the delete bit at the source and the create bit at the destination.
pub(crate) fn required_mask(method: &str, exists: bool) -> i64 {
    match method {
        "PUT" => {
            if exists {
                2
            } else {
                4
            }
        }
        "MKCOL" => 4,
        "DELETE" => 8,
        "PROPPATCH" => 2,
        "MOVE" | "COPY" => 8,
        _ => 0,
    }
}

/// True if `inner` is `outer` itself or a path inside it (component-wise).
fn covers(outer: &str, inner: &str) -> bool {
    outer == inner || inner.starts_with(&format!("{}/", outer.trim_end_matches('/')))
}

/// Effective permissions for a shared item, Nextcloud-style: the union (OR)
/// of the bits of every incoming share that covers this path. A more
/// restrictive nested share cannot take rights away, a more permissive one
/// grants them.
pub(crate) fn effective_perms(state: &AppState, recipient: &str, item_source: &str) -> i64 {
    shares_for_user(state, recipient)
        .iter()
        .filter(|s| covers(&s.item_source, item_source))
        .fold(1, |acc, s| acc | s.permissions)
}

/// True if this share's item is already accessible to the recipient through
/// another (parent) share — such a share must not create a second mount.
pub(crate) fn nested_in_other_share(state: &AppState, recipient: &str, share: &Share) -> bool {
    shares_for_user(state, recipient)
        .iter()
        .any(|o| o.id != share.id && covers(&o.item_source, &share.item_source))
}

/// Physical path of the share's item (or a subpath of it) in the owner's root.
pub(crate) fn share_fs_path(state: &AppState, share: &Share, rel: Option<&str>) -> Option<PathBuf> {
    let root = state.user_root(&share.uid_initiator);
    let base = if share.item_source.is_empty() {
        root
    } else {
        crate::security::safe_join(&root, &share.item_source)?
    };
    match rel {
        None | Some("") => Some(base),
        Some(r) => crate::security::safe_join(&base, r),
    }
}

// ---------------------------------------------------------------- OCS API

fn ocs_json(data: serde_json::Value, headers: &HeaderMap, uri: &Uri) -> Response {
    crate::ocs::ocs_response(data, headers, uri)
}

fn share_json(state: &AppState, s: &Share, base_url: &str) -> serde_json::Value {
    let url = match s.share_type {
        3 => format!("{}/s/{}", base_url.trim_end_matches('/'), s.token.clone().unwrap_or_default()),
        _ => String::new(),
    };
    serde_json::json!({
        "id": s.id.to_string(),
        "share_type": s.share_type,
        "uid_owner": s.uid_initiator,
        "displayname_owner": s.uid_initiator,
        "permissions": s.permissions,
        "can_edit": s.permissions & 2 != 0,
        "can_delete": s.permissions & 8 != 0,
        "stime": s.stime,
        "parent": null,
        "expiration": s.expiration,
        "token": s.token,
        "uid_file_owner": s.uid_initiator,
        "note": "",
        "label": null,
        "displayname_file_owner": s.uid_initiator,
        "path": format!("/{}", s.item_source.replace('\\', "/")),
        "item_type": s.item_type,
        "item_source": s.id,
        "file_source": s.id,
        "file_parent": 0,
        "file_target": s.file_target,
        "share_with": s.share_with,
        "share_with_displayname": s.share_with.clone(),
        "share_with_link": "",
        "mail_send": 0,
        "hide_download": s.hide_download != 0,
        "note": s.note.clone().unwrap_or_default(),
        "label": s.label.clone(),
        "password": s.password.as_ref().map(|_| "***").unwrap_or_default(),
        "send_password_by_talk": false,
        "url": url,
    })
}

/// GET /shares — list of the user's shares.
pub(crate) async fn shares_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
) -> Response {
    let Some(user) = crate::auth::check_basic_auth(&headers, &state) else {
        return crate::auth::unauthorized();
    };
    let base_url = public_base_url(&state, &headers, &uri);
    let q = uri.query().unwrap_or_default();
    let shared_with_me = q.contains("shared_with_me=true");
    let path_filter = q
        .split('&')
        .find_map(|kv| kv.strip_prefix("path="))
        .map(url_decode);
    let shares = if shared_with_me {
        shares_for_user(&state, &user)
    } else {
        shares_of(&state, &user)
    };
    let list: Vec<serde_json::Value> = shares
        .iter()
        .filter(|s| match &path_filter {
            Some(f) => format!("/{}", s.item_source.replace('\\', "/")).ends_with(f.as_str()),
            None => true,
        })
        .map(|s| share_json(&state, s, &base_url))
        .collect();
    ocs_json(serde_json::json!(list), &headers, &uri)
}

/// POST /shares — create a share.
pub(crate) async fn shares_create(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
    body: Bytes,
) -> Response {
    let Some(user) = crate::auth::check_basic_auth(&headers, &state) else {
        return crate::auth::unauthorized();
    };
    let base_url = public_base_url(&state, &headers, &uri);
    let params = parse_form(&body, uri.query());
    let get = |k: &str| params.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());

    let Some(path) = get("path") else {
        return ocs_json(
            serde_json::json!({"message": "please specify a file or folder"}),
            &headers,
            &uri,
        )
        .with_status(StatusCode::BAD_REQUEST);
    };
    let share_type: i64 = get("shareType").and_then(|v| v.parse().ok()).unwrap_or(-1);
    let permissions: i64 = get("permissions").and_then(|v| v.parse().ok()).unwrap_or(1);

    let root = state.user_root(&user);
    let rel = path.trim_start_matches('/');
    let target = match crate::security::safe_join(&root, rel) {
        Some(target) => target,
        None => {
            return ocs_json(
                serde_json::json!({"message": "unsafe path"}),
                &headers,
                &uri,
            )
            .with_status(StatusCode::BAD_REQUEST)
        }
    };
    let md = match fs::metadata(&target) {
        Ok(m) => m,
        Err(_) => {
            return ocs_json(
                serde_json::json!({"message": "wrong path, file/folder does not exist"}),
                &headers,
                &uri,
            )
            .with_status(StatusCode::NOT_FOUND)
        }
    };
    let item_type = if md.is_dir() { "folder" } else { "file" };
    if !crate::security::authorize_read_path(&state, &user, &target) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let name = target
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();

    // User-to-user shares (shareType 0) are only stored for now;
    // accepting them as the recipient is the next step.
    if share_type == 0 {
        let Some(share_with) = get("shareWith") else {
            return ocs_json(
                serde_json::json!({"message": "please specify a valid user"}),
                &headers,
                &uri,
            )
            .with_status(StatusCode::BAD_REQUEST);
        };
        if !state.users.contains_key(&share_with) {
            return ocs_json(
                serde_json::json!({"message": "user does not exist"}),
                &headers,
                &uri,
            )
            .with_status(StatusCode::NOT_FOUND);
        }
        // Unique file_target for the recipient (like real Nextcloud): if they
        // already have an own item or another share with the same name, the
        // share is mounted as "name (2)", "name (3)", ...
        let recip_root = state.user_root(&share_with);
        let taken = |t: &str| {
            recip_root.join(t.trim_start_matches('/')).exists()
                || shares_for_user(&state, &share_with)
                    .iter()
                    .any(|s| s.file_target == t)
        };
        let mut file_target = format!("/{name}");
        let mut n = 2;
        while taken(&file_target) {
            file_target = format!("/{name} ({n})");
            n += 1;
        }
        let conn = state.db.lock().unwrap();
        let res = conn.execute(
            "INSERT INTO shares(share_type, uid_initiator, item_type, item_source, file_target, permissions, token, stime, share_with, note, hide_download, expiration)
             VALUES (0, ?1, ?2, ?3, ?4, ?5, NULL, ?6, ?7, ?8, ?9, ?10)",
            rusqlite::params![
                user,
                item_type,
                rel,
                file_target,
                permissions,
                now_secs(),
                share_with,
                get("note").filter(|v: &String| !v.is_empty()),
                i64::from(get("hideDownload").map(|v| v == "true" || v == "1").unwrap_or(false)),
                get("expireDate").filter(|v: &String| !v.is_empty())
            ],
        );
        if res.is_err() {
            return ocs_json(
                serde_json::json!({"message": "failed to create share"}),
                &headers,
                &uri,
            )
            .with_status(StatusCode::INTERNAL_SERVER_ERROR);
        }
        let id = conn.last_insert_rowid();
        drop(conn);
        let Some(s) = share_by_id(&state, id) else {
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        };
        crate::activity::log(&state, &user, "share_created", &name, Path::new(rel), 0);
        // Event for the recipient: "user X shared with you".
        crate::activity::log(
            &state, &share_with, "file_shared",
            &format!("{} shared {} with you", user, name),
            Path::new(rel), 0,
        );
        // Tell the recipient's client to rescan: it will discover the new mount.
        let _ = state.push_tx.send(Arc::new(crate::state::PushPayload::Share {
            owner: user.clone(),
            path: rel.to_string(),
            recipient: Some(share_with.clone()),
        }));
        return ocs_json(share_json(&state, &s, &base_url), &headers, &uri);
    }

    if share_type != 3 {
        return ocs_json(
            serde_json::json!({"message": "unknown share type"}),
            &headers,
            &uri,
        )
        .with_status(StatusCode::BAD_REQUEST);
    }

    // Public link.
    let token = format!("{:012x}", rand_token());
    let password = get("password")
        .filter(|value| !value.is_empty())
        .map(|value| crate::users::hash_password(&value));
    let conn = state.db.lock().unwrap();
    let res = conn.execute(
        "INSERT INTO shares(share_type, uid_initiator, item_type, item_source, file_target, permissions, token, stime, note, hide_download, expiration, password)
         VALUES (3, ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        rusqlite::params![
            user,
            item_type,
            rel,
            format!("/{name}"),
            permissions,
            token,
            now_secs(),
            get("note").filter(|v: &String| !v.is_empty()),
            i64::from(get("hideDownload").map(|v| v == "true" || v == "1").unwrap_or(false)),
            get("expireDate").filter(|v: &String| !v.is_empty()),
            password
        ],
    );
    if res.is_err() {
        return ocs_json(
            serde_json::json!({"message": "failed to create share"}),
            &headers,
            &uri,
        )
        .with_status(StatusCode::INTERNAL_SERVER_ERROR);
    }
    let id = conn.last_insert_rowid();
    drop(conn);
    let Some(s) = share_by_id(&state, id) else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    crate::activity::log(&state, &user, "link_created", &name, Path::new(rel), 0);
    let _ = state.push_tx.send(Arc::new(crate::state::PushPayload::Share {
        owner: user.clone(),
        path: rel.to_string(),
        recipient: None,
    }));
    ocs_json(share_json(&state, &s, &base_url), &headers, &uri)
}

/// DELETE /shares/{id} — delete a share.
/// GET /shares/{id} — share data by id (the Android client requests it
/// right after creation; without this route it considers the share not created).
pub(crate) async fn shares_get(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
    AxumPath(id): AxumPath<String>,
) -> Response {
    let Some(user) = crate::auth::check_basic_auth(&headers, &state) else {
        return crate::auth::unauthorized();
    };
    let Ok(id) = id.parse::<i64>() else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Some(s) = share_by_id(&state, id).filter(|s| s.uid_initiator == user) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let base_url = public_base_url(&state, &headers, &uri);
    ocs_json(share_json(&state, &s, &base_url), &headers, &uri)
}

/// PUT /shares/{id} — update share settings (permissions, password, expiry, note).
/// Clients send both form-encoded and JSON; we accept both.
pub(crate) async fn shares_update(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
    AxumPath(id): AxumPath<String>,
    body: Bytes,
) -> Response {
    let Some(user) = crate::auth::check_basic_auth(&headers, &state) else {
        return crate::auth::unauthorized();
    };
    let Ok(id) = id.parse::<i64>() else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Some(s) = share_by_id(&state, id).filter(|s| s.uid_initiator == user) else {
        return StatusCode::NOT_FOUND.into_response();
    };

    // Parameters: try JSON first, then form.
    let mut params: Vec<(String, String)> = vec![];
    if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&body) {
        if let Some(obj) = v.as_object() {
            for (k, val) in obj {
                let sv = match val {
                    serde_json::Value::String(x) => x.clone(),
                    serde_json::Value::Number(n) => n.to_string(),
                    serde_json::Value::Bool(b) => b.to_string(),
                    _ => continue,
                };
                params.push((k.clone(), sv));
            }
        }
    }
    if params.is_empty() {
        params = parse_form(&body, uri.query());
    }

    let sets: &[(&str, &str)] = &[
        ("permissions", "permissions"),
        ("expireDate", "expiration"),
        ("note", "note"),
        ("label", "label"),
        ("hideDownload", "hide_download"),
        ("password", "password"),
    ];
    let conn = state.db.lock().unwrap();
    for (param, col) in sets {
        if let Some((_, v)) = params.iter().find(|(k, _)| k == param) {
            let val: String = if *param == "password" {
                // Public link password: an empty value removes it.
                if v.is_empty() {
                    String::new()
                } else {
                    crate::users::hash_password(v)
                }
            } else if *param == "hideDownload" {
                // INTEGER column: "true"/"false" -> 1/0.
                if v == "true" || v == "1" {
                    "1".into()
                } else {
                    "0".into()
                }
            } else {
                v.clone()
            };
            let _ = conn.execute(
                &format!("UPDATE shares SET {col} = ?1 WHERE id = ?2"),
                rusqlite::params![val, id],
            );
        }
    }
    // Separately: a permission change recalculates can_edit/can_delete at response time.
    drop(conn);
    let s = share_by_id(&state, id).unwrap_or(s);
    // Permission/expiry change affects the recipient: tell clients to rescan.
    let _ = state.push_tx.send(Arc::new(crate::state::PushPayload::Share {
        owner: s.uid_initiator.clone(),
        path: s.item_source.clone(),
        recipient: s.share_with.clone(),
    }));
    let base_url = public_base_url(&state, &headers, &uri);
    ocs_json(share_json(&state, &s, &base_url), &headers, &uri)
}

pub(crate) async fn shares_delete(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
    AxumPath(id): AxumPath<String>,
) -> Response {
    let Some(user) = crate::auth::check_basic_auth(&headers, &state) else {
        return crate::auth::unauthorized();
    };
    let Ok(id) = id.parse::<i64>() else {
        return StatusCode::NOT_FOUND.into_response();
    };
    match share_by_id(&state, id) {
        Some(s) if s.uid_initiator == user => {
            let conn = state.db.lock().unwrap();
            let _ = conn.execute("DELETE FROM shares WHERE id = ?1", [id]);
            drop(conn);
            crate::activity::log(
                &state,
                &user,
                "share_removed",
                s.file_target.trim_start_matches('/'),
                Path::new(&s.item_source),
                0,
            );
            // The mount disappears for the recipient: tell clients to rescan.
            let _ = state.push_tx.send(Arc::new(crate::state::PushPayload::Share {
                owner: s.uid_initiator.clone(),
                path: s.item_source.clone(),
                recipient: s.share_with.clone(),
            }));
            ocs_json(serde_json::json!({}), &headers, &uri)
        }
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

/// GET /sharees — recipient search: all users matching the string.
pub(crate) async fn sharees(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
) -> Response {
    let Some(me) = crate::auth::check_basic_auth(&headers, &state) else {
        return crate::auth::unauthorized();
    };
    let q = uri.query().unwrap_or_default();
    let search = q
        .split('&')
        .find_map(|kv| kv.strip_prefix("search="))
        .map(url_decode)
        .unwrap_or_default()
        .to_lowercase();
    let users: Vec<serde_json::Value> = state
        .users
        .keys()
        .filter(|u| u.as_str() != me && (search.is_empty() || u.to_lowercase().contains(&search)))
        .map(|u| {
            serde_json::json!({
                "label": u, "subline": "", "icon": "icon-user",
                "value": {"shareType": 0, "shareWith": u},
                "shareWithDisplayNameUnique": u
            })
        })
        .collect();
    ocs_json(
        serde_json::json!({
            "exact": {"users": [], "groups": [], "remotes": [], "remote_groups": [],
                      "emails": [], "circles": [], "rooms": []},
            "users": users,
            "groups": [], "remotes": [], "remote_groups": [], "emails": [],
            "circles": [], "rooms": [], "lookup": []
        }),
        &headers,
        &uri,
    )
}

fn public_base_url(state: &AppState, headers: &HeaderMap, uri: &Uri) -> String {
    if let Some(configured) = &state.public_base_url {
        return configured.trim_end_matches('/').to_string();
    }

    let scheme = headers
        .get("x-forwarded-proto")
        .and_then(|value| value.to_str().ok())
        .unwrap_or("http");
    let host = headers
        .get(axum::http::header::HOST)
        .and_then(|value| value.to_str().ok())
        .map(str::to_string)
        .or_else(|| uri.host().map(str::to_string));
    match host {
        Some(host) if host.contains(':') => format!("{}://{}", scheme, host),
        Some(host) => format!("{}://{}:{}", scheme, host, state.port),
        None => format!("{}://127.0.0.1:{}", scheme, state.port),
    }
}

fn parse_form(body: &Bytes, query: Option<&str>) -> Vec<(String, String)> {
    let mut out = vec![];
    let text = String::from_utf8_lossy(body);
    for pair in text.split('&').chain(query.unwrap_or_default().split('&')) {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        out.push((url_decode(k), url_decode(v)));
    }
    out
}

fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn rand_token() -> u64 {
    // Unique enough for links: time + sub-milliseconds.
    let t = now_secs() as u64;
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos() as u64)
        .unwrap_or(0);
    t.wrapping_mul(0x9E3779B97F4A7C15).wrapping_add(ms)
}

trait WithStatus {
    fn with_status(self, code: StatusCode) -> Response;
}
impl WithStatus for Response {
    fn with_status(mut self, code: StatusCode) -> Response {
        *self.status_mut() = code;
        self
    }
}

// ---------------------------------------------------------------- public page

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn fmt_size(n: u64) -> String {
    if n >= 1 << 30 {
        format!("{:.1} GB", n as f64 / (1 << 30) as f64)
    } else if n >= 1 << 20 {
        format!("{:.1} MB", n as f64 / (1 << 20) as f64)
    } else if n >= 1 << 10 {
        format!("{:.1} KB", n as f64 / (1 << 10) as f64)
    } else {
        format!("{n} B")
    }
}

/// GET /s/{token} and /s/{token}/{*rest} — public share page.
/// Navigation: /s/{token}?path=<rel>. Download: /s/{token}/download?path=<rel>.
pub(crate) async fn public_page(
    State(state): State<AppState>,
    headers: HeaderMap,
    AxumPath(rest): AxumPath<String>,
    uri: Uri,
    body: Bytes,
) -> Response {
    let mut parts = rest.splitn(2, '/');
    let token = parts.next().unwrap_or_default().to_string();
    let action = parts.next().unwrap_or_default().to_string();
    let Some(share) = share_by_token(&state, &token) else {
        return not_found_page("This share does not exist or is no longer available.");
    };
    if share_expired(&share) {
        return not_found_page("This link has expired.");
    }

    // Password protection: the cookie stores the password hash; on mismatch — an entry form.
    if let Some(pw) = share.password.as_deref().filter(|p| !p.is_empty()) {
        let cookie_name = format!("rc_share_pw_{}", token);
        let got = headers
            .get_all(axum::http::header::COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .flat_map(|v| v.split(';'))
            .map(|c| c.trim())
            .find_map(|c| c.strip_prefix(&format!("{}=", cookie_name)))
            .unwrap_or_default()
            .to_string();
        if got != pw {
            if action == "auth" {
                let sent = String::from_utf8_lossy(&body);
                let sent = sent
                    .split('&')
                    .find_map(|kv| kv.strip_prefix("password="))
                    .map(url_decode)
                    .unwrap_or_default();
                if crate::users::verify_password(&sent, pw) {
                    return (
                        StatusCode::SEE_OTHER,
                        [(
                            "Set-Cookie",
                            format!(
                                "{}={}; Path=/s/{}; HttpOnly; SameSite=Lax",
                                cookie_name, pw, token
                            ),
                        )],
                        [("Location", format!("/s/{}", token))],
                    )
                        .into_response();
                }
                return password_page(&token, true);
            }
            return password_page(&token, false);
        }
    }

    let q = uri.query().unwrap_or_default();
    let rel = q
        .split('&')
        .find_map(|kv| kv.strip_prefix("path="))
        .map(url_decode)
        .unwrap_or_default();

    match action.as_str() {
        "download" => return public_download(&state, &share, &rel).await,
        _ => {}
    }

    let Some(full) = share_fs_path(&state, &share, Some(&rel)) else {
        return not_found_page("Invalid path.");
    };
    if !full.exists() {
        return not_found_page("The shared file or folder no longer exists.");
    }
    // File linked directly (the token points to a file) — serve it right away.
    if share.item_type == "file" || full.is_file() {
        return public_download(&state, &share, &rel).await;
    }

    // Folder listing.
    let mut items: Vec<(String, bool, u64)> = vec![];
    if let Ok(rd) = fs::read_dir(&full) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let (is_dir, size) = match e.metadata() {
                Ok(m) => (m.is_dir(), if m.is_dir() { 0 } else { m.len() }),
                Err(_) => (false, 0),
            };
            items.push((name, is_dir, size));
        }
    }
    items.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.to_lowercase().cmp(&b.0.to_lowercase())));

    let base = format!("/s/{token}");
    // Breadcrumbs.
    let mut crumbs = format!("<a class=\"crumb\" href=\"{base}/\">Home</a>");
    let mut acc = String::new();
    for part in rel.split('/').filter(|p| !p.is_empty()) {
        acc.push('/');
        acc.push_str(part);
        crumbs.push_str(&format!(
            " <span class=\"sep\">/</span> <a class=\"crumb\" href=\"{base}/?path={}\">{}</a>",
            url_encode(&acc.trim_start_matches('/')),
            esc(part)
        ));
    }

    let mut rows = String::new();
    for (name, is_dir, size) in &items {
        let href = if *is_dir {
            format!(
                "{base}/?path={}",
                url_encode(&if rel.is_empty() {
                    name.clone()
                } else {
                    format!("{rel}/{name}")
                })
            )
        } else {
            format!(
                "{base}/download?path={}",
                url_encode(&if rel.is_empty() {
                    name.clone()
                } else {
                    format!("{rel}/{name}")
                })
            )
        };
        let (icon, size_txt) = if *is_dir {
            ("&#128193;", String::new())
        } else {
            ("&#128196;", format!("<td class=\"size\">{}</td>", fmt_size(*size)))
        };
        rows.push_str(&format!(
            "<tr><td class=\"icon\">{icon}</td><td><a href=\"{href}\">{}</a></td>{size_txt}</tr>",
            esc(name)
        ));
    }
    if rows.is_empty() {
        rows = "<tr><td colspan=\"3\" class=\"empty\">This folder is empty</td></tr>".into();
    }

    let zip_href = format!(
        "{base}/download?path={}&zip=1",
        url_encode(&rel)
    );
    let title = share
        .file_target
        .trim_start_matches('/')
        .to_string();

    // hideDownload: no download button on the public page.
    let zip_btn = if share.hide_download != 0 {
        String::new()
    } else {
        format!(
            "<div class=\"btnrow\"><a class=\"btn\" href=\"{zip_href}\">&#11015;&#65039; Download all as ZIP</a></div>"
        )
    };

    (
        [("Content-Type", "text/html; charset=utf-8")],
        format!(
            r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title} — Rustcloud Share</title>
<style>
  * {{ box-sizing: border-box; margin: 0; padding: 0; }}
  body {{ font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, Arial, sans-serif;
         background: #f3f6f9; min-height: 100vh; color: #222; }}
  .wrap {{ max-width: 860px; margin: 0 auto; padding: 32px 16px; }}
  .card {{ background: #fff; border-radius: 14px; padding: 28px; box-shadow: 0 2px 10px rgba(0,0,0,.06); }}
  h1 {{ font-size: 20px; margin-bottom: 6px; word-break: break-all; }}
  .crumbs {{ margin: 10px 0 18px; font-size: 14px; }}
  .crumb {{ color: #0e6199; text-decoration: none; }}
  .crumb:hover {{ text-decoration: underline; }}
  .sep {{ color: #9ab; }}
  table {{ width: 100%; border-collapse: collapse; }}
  td {{ padding: 10px 8px; border-bottom: 1px solid #eef2f6; font-size: 15px; }}
  td.icon {{ width: 28px; }}
  td.size {{ text-align: right; color: #789; white-space: nowrap; width: 80px; }}
  a {{ color: #0e6199; text-decoration: none; word-break: break-all; }}
  a:hover {{ text-decoration: underline; }}
  .empty {{ text-align: center; color: #9ab; padding: 32px 0; }}
  .btnrow {{ margin-top: 18px; }}
  .btn {{ display: inline-block; padding: 10px 18px; background: #0e6199; color: #fff;
          border-radius: 8px; font-weight: 600; text-decoration: none; font-size: 14px; }}
  .btn:hover {{ background: #0b5280; }}
  .foot {{ text-align: center; color: #9ab; font-size: 12px; margin-top: 18px; }}
</style>
</head>
<body>
<div class="wrap">
  <div class="card">
    <h1>&#128279; {title}</h1>
    <div class="crumbs">{crumbs}</div>
    <table>{rows}</table>
    {zip_btn}
    <div class="foot">Shared via Rustcloud</div>
  </div>
</div>
</body>
</html>"#
        ),
    )
        .into_response()
}

/// Password entry form for a protected link.
fn password_page(token: &str, wrong: bool) -> Response {
    (
        StatusCode::OK,
        [("Content-Type", "text/html; charset=utf-8")],
        format!(
            r#"<!doctype html><html lang="en"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Protected share — Rustcloud</title><style>body{{font-family:sans-serif;
background:#f3f6f9;display:flex;align-items:center;justify-content:center;min-height:100vh}}
.card{{background:#fff;border-radius:14px;padding:36px;text-align:center;
box-shadow:0 2px 10px rgba(0,0,0,.06)}}input{{padding:10px 12px;border:1px solid #ccd4dc;
border-radius:8px;font-size:15px;margin:12px 0;width:220px}}
button{{padding:10px 22px;border:0;border-radius:8px;background:#00679e;color:#fff;
font-size:15px;cursor:pointer}}p.err{{color:#c0392b;font-size:14px}}</style></head>
<body><div class="card"><h1>&#128274; This share is protected</h1>
<p>Enter the password to view this share.</p>
{wrong}<form method="post" action="/s/{token}/auth">
<input type="password" name="password" placeholder="Password" autofocus><br>
<button type="submit">Continue</button></form></div></body></html>"#,
            wrong = if wrong {
                r#"<p class="err">Wrong password, please try again.</p>"#
            } else {
                ""
            },
        ),
    )
        .into_response()
}

fn not_found_page(msg: &str) -> Response {    (
        StatusCode::NOT_FOUND,
        [("Content-Type", "text/html; charset=utf-8")],
        format!(
            r#"<!doctype html><html lang="en"><head><meta charset="utf-8">
<title>Rustcloud</title><style>body{{font-family:sans-serif;background:#f3f6f9;
display:flex;align-items:center;justify-content:center;min-height:100vh}}
.card{{background:#fff;border-radius:14px;padding:36px;text-align:center;
box-shadow:0 2px 10px rgba(0,0,0,.06)}}h1{{font-size:20px;margin-bottom:8px}}
p{{color:#789}}</style></head><body><div class="card"><h1>&#128273; Link unavailable</h1>
<p>{msg}</p></div></body></html>"#
        ),
    )
        .into_response()
}

/// Download: a file as is; a folder as zip (store, no compression).
async fn public_download(state: &AppState, share: &Share, rel: &str) -> Response {
    let Some(full) = share_fs_path(state, share, Some(rel)) else {
        return not_found_page("Invalid path.");
    };
    if !full.exists() {
        return not_found_page("File not found.");
    }
    if full.is_file() {
        let name = full
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let length = match fs::metadata(&full) {
            Ok(metadata) => metadata.len(),
            Err(_) => return not_found_page("File not readable."),
        };
        let file = match tokio::fs::File::open(&full).await {
            Ok(file) => file,
            Err(_) => return not_found_page("File not readable."),
        };
        let mut resp = Response::new(crate::streaming::file_body(file, length));
        resp.headers_mut().insert(
            "Content-Type",
            "application/octet-stream".parse().unwrap(),
        );
        resp.headers_mut().insert(
            "Content-Length",
            length.to_string().parse().unwrap(),
        );
        resp.headers_mut().insert(
            "Content-Disposition",
            format!("attachment; filename*=UTF-8''{}", url_encode(&name))
                .parse()
                .unwrap(),
        );
        resp
    } else {
        let archive_name = format!(
            "{}.zip",
            full.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "download".into())
        );
        let item_name = full
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "download".into());
        match crate::streaming::zip_body(vec![(full, item_name)], "public-share").await {
            Ok((body, length)) => {
                let mut resp = Response::new(body);
                resp.headers_mut()
                    .insert("Content-Type", "application/zip".parse().unwrap());
                resp.headers_mut().insert(
                    "Content-Length",
                    length.to_string().parse().unwrap(),
                );
                resp.headers_mut().insert(
                    "Content-Disposition",
                    format!("attachment; filename*=UTF-8''{}", url_encode(&archive_name))
                        .parse()
                        .unwrap(),
                );
                resp
            }
            Err(_) => not_found_page("Failed to build archive."),
        }
    }
}

// ---------------------------------------------------------------- public WebDAV

/// PROPFIND/GET public.php/webdav — Basic auth with the token as the login.
pub(crate) async fn public_webdav(
    State(state): State<AppState>,
    method: axum::http::Method,
    headers: HeaderMap,
    uri: Uri,
    body: axum::body::Body,
) -> Response {
    let auth = headers
        .get("Authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Basic "))
        .and_then(|v| base64_decode(v))
        .unwrap_or_default();
    let token = auth.split(':').next().unwrap_or_default().to_string();
    let Some(share) = share_by_token(&state, &token) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    // Password protection: Basic auth format is "token:password".
    if let Some(pw) = share.password.as_deref().filter(|p| !p.is_empty()) {
        let pass = auth.splitn(2, ':').nth(1).unwrap_or_default();
        if !crate::users::verify_password(pass, pw) {
            return (
                StatusCode::UNAUTHORIZED,
                [("WWW-Authenticate", "Basic realm=\"public.php/webdav\"")],
            )
                .into_response();
        }
    }
    let path = uri.path().trim_start_matches("/public.php/webdav");
    if share_expired(&share) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let path = path.trim_start_matches('/');
    let decoded = url_decode(path);
    // Share of a single file: any path inside is the file itself.
    let rel = if share.item_type == "file" {
        String::new()
    } else {
        if decoded.is_empty() || decoded == share.file_target.trim_start_matches('/') {
            String::new()
        } else {
            decoded
                .strip_prefix(&format!("{}/", share.file_target.trim_start_matches('/')))
                .unwrap_or(&decoded)
                .to_string()
        }
    };
    let Some(full) = share_fs_path(&state, &share, Some(&rel)) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    match method.as_str() {
        "GET" | "HEAD" => {
            if !full.is_file() {
                return StatusCode::NOT_FOUND.into_response();
            }
            let metadata = match fs::metadata(&full) {
                Ok(metadata) => metadata,
                Err(_) => return StatusCode::NOT_FOUND.into_response(),
            };
            let total = metadata.len();
            let range = headers
                .get("Range")
                .and_then(|value| value.to_str().ok())
                .and_then(|value| parse_range(value, total));
            let (start, end, length) = if total == 0 {
                (0, 0, 0)
            } else {
                let (start, end) = range.unwrap_or((0, total - 1));
                (start, end, end - start + 1)
            };
            let mut response = if method.as_str() == "HEAD" {
                Response::new(axum::body::Body::empty())
            } else {
                let file = match tokio::fs::File::open(&full).await {
                    Ok(file) => file,
                    Err(_) => return StatusCode::NOT_FOUND.into_response(),
                };
                let mut file = file;
                if start > 0 {
                    use tokio::io::AsyncSeekExt;
                    if file.seek(std::io::SeekFrom::Start(start)).await.is_err() {
                        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
                    }
                }
                let status = if range.is_some() {
                    StatusCode::PARTIAL_CONTENT
                } else {
                    StatusCode::OK
                };
                let mut response = (status, crate::streaming::file_body(file, length)).into_response();
                response.headers_mut().insert(
                    "Content-Length",
                    length.to_string().parse().unwrap(),
                );
                if range.is_some() {
                    response.headers_mut().insert(
                        "Content-Range",
                        format!("bytes {start}-{end}/{total}").parse().unwrap(),
                    );
                }
                response
            };
            response.headers_mut().insert(
                "Content-Type",
                "application/octet-stream".parse().unwrap(),
            );
            response.headers_mut().insert(
                "Accept-Ranges",
                "bytes".parse().unwrap(),
            );
            if method.as_str() == "HEAD" {
                response.headers_mut().insert(
                    "Content-Length",
                    total.to_string().parse().unwrap(),
                );
            }
            response
        }
        "PROPFIND" => {
            let mut body = format!(
                "<?xml version=\"1.0\" encoding=\"utf-8\"?>\
                 <d:multistatus xmlns:d=\"DAV:\"><d:response><d:href>/public.php/webdav/{}</d:href>\
                 <d:propstat><d:prop><d:resourcetype>{}</d:resourcetype></d:prop>\
                 <d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>",
                rel,
                if full.is_dir() { "<d:collection/>" } else { "" }
            );
            if full.is_dir() {
                if let Ok(rd) = fs::read_dir(&full) {
                    for e in rd.flatten() {
                        let name = e.file_name().to_string_lossy().into_owned();
                        if name.starts_with('.') {
                            continue;
                        }
                        let is_dir = e.metadata().map(|m| m.is_dir()).unwrap_or(false);
                        body.push_str(&format!(
                            "<d:response><d:href>/public.php/webdav/{}/{}</d:href>\
                             <d:propstat><d:prop><d:resourcetype>{}</d:resourcetype></d:prop>\
                             <d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>",
                            rel,
                            name,
                            if is_dir { "<d:collection/>" } else { "" }
                        ));
                    }
                }
            }
            body.push_str("</d:multistatus>");
            (StatusCode::MULTI_STATUS, [("Content-Type", "application/xml; charset=utf-8")], body).into_response()
        }
        "OPTIONS" => (
            StatusCode::OK,
            [("DAV", "1, 3, extended-mkcol, 2"),
             ("Allow", "OPTIONS, GET, HEAD, DELETE, PROPFIND, PUT, MKCOL"),
             ("MS-Author-Via", "DAV")],
        )
            .into_response(),
        "PUT" => {
            // Permissions: overwriting an existing file — update(2), creating — create(4).
            let existed = full.is_file();
            if full.is_dir() {
                return StatusCode::CONFLICT.into_response();
            }
            if existed && share.permissions & 2 == 0 {
                return StatusCode::FORBIDDEN.into_response();
            }
            if !existed && share.permissions & 4 == 0 {
                return StatusCode::FORBIDDEN.into_response();
            }
            if let Some(parent) = full.parent() {
                if parent.exists() && !parent.is_dir() {
                    return StatusCode::CONFLICT.into_response();
                }
            }
            if existed {
                crate::versions::save(&state, &share.uid_initiator, &full);
            }
            let _ = fs::create_dir_all(full.parent().unwrap_or(Path::new(".")));
            match crate::streaming::store_body(body, &full).await {
                Ok(_) => {
                    crate::index::update_file(&state, &full);
                    crate::web::warm_preview(&state, &full);
                    crate::activity::log(
                        &state, &share.uid_initiator,
                        if existed { "file_changed" } else { "file_created" },
                        if existed { "You changed file" } else { "You created file" },
                        &full, crate::util::file_id_of(&state, &full),
                    );
                    let code = if existed { StatusCode::NO_CONTENT } else { StatusCode::CREATED };
                    let etag = crate::util::etag_of(&full);
                    (
                        code,
                        [("ETag", etag.clone()), ("OC-ETag", etag)],
                        Bytes::new(),
                    )
                        .into_response()
                }
                Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
            }
        }
        "MKCOL" => {
            if share.permissions & 4 == 0 {
                return StatusCode::FORBIDDEN.into_response();
            }
            if full.exists() {
                return StatusCode::METHOD_NOT_ALLOWED.into_response();
            }
            match fs::create_dir_all(&full) {
                Ok(_) => {
                    {
                        let conn = state.db.lock().unwrap();
                        let _ = conn.execute(
                            "INSERT OR REPLACE INTO dirs(path, size, nfiles, maxmtime) VALUES (?1, 0, 0, 0)",
                            [crate::index::path_str(&full)],
                        );
                        let now = std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .map(|d| d.as_millis() as i64)
                            .unwrap_or(0);
                        crate::index::adjust_dirs(&conn, &state.root_of(&full), &full, 0, 0, now);
                    }
                    StatusCode::CREATED.into_response()
                }
                Err(_) => StatusCode::CONFLICT.into_response(),
            }
        }
        "DELETE" => {
            if share.permissions & 8 == 0 {
                return StatusCode::FORBIDDEN.into_response();
            }
            if !full.exists() {
                return StatusCode::NOT_FOUND.into_response();
            }
            crate::versions::save(&state, &share.uid_initiator, &full);
            let fid = crate::util::file_id_of(&state, &full);
            crate::activity::log(&state, &share.uid_initiator, "file_deleted", "You deleted file", &full, fid);
            match crate::trash::move_to_trash(&state, &share.uid_initiator, &full) {
                Ok(_) => StatusCode::NO_CONTENT.into_response(),
                Err(_) => match crate::util::remove_recursive(&full) {
                    Ok(_) => StatusCode::NO_CONTENT.into_response(),
                    Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
                },
            }
        }
        _ => StatusCode::METHOD_NOT_ALLOWED.into_response(),
    }
}
