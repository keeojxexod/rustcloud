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
    .expect("shares: schema");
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
    let Some(exp_date) = exp.get(..10) else {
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
    exp_date < today.as_str()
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
    effective_perms_from_shares(&shares_for_user(state, recipient), item_source)
}

/// Compute effective permissions from an already loaded share list. DAV
/// listings use this to avoid one database query per file/folder.
pub(crate) fn effective_perms_from_shares(shares: &[Share], item_source: &str) -> i64 {
    shares
        .iter()
        .filter(|s| covers(&s.item_source, item_source))
        .fold(1, |acc, s| acc | s.permissions)
}

/// True if this share's item is already accessible to the recipient through
/// another (parent) share — such a share must not create a second mount.
pub(crate) fn nested_in_other_share_from(shares: &[Share], share: &Share) -> bool {
    shares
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
    let item_path = share_fs_path(state, s, None);
    let file_id = item_path
        .as_ref()
        .map(|path| crate::util::file_id_of(state, path))
        .unwrap_or(0);
    let client_path = item_path
        .as_ref()
        .and_then(|path| crate::security::relative_user_path(state, &s.uid_initiator, path))
        .map(|path| if path.is_empty() { String::new() } else { format!("/{path}") })
        .unwrap_or_default();
    let mut obj = serde_json::json!({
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
        "uid_file_owner": s.uid_initiator,
        "displayname_file_owner": s.uid_initiator,
        "path": client_path,
        "item_type": s.item_type,
        "item_source": file_id,
        "file_source": file_id,
        "file_parent": 0,
        "file_target": s.file_target,
        "share_with": s.share_with,
        "share_with_displayname": s.share_with.clone(),
        "mail_send": 0,
        "hide_download": s.hide_download != 0,
        "note": s.note.clone().unwrap_or_default(),
        "label": s.label.clone(),
        "password": s.password.as_ref().map(|_| "***").unwrap_or_default(),
        "send_password_by_talk": false,
    });
    if s.share_type == 3 {
        if let Some(map) = obj.as_object_mut() {
            map.insert("token".into(), serde_json::json!(s.token));
            map.insert("url".into(), serde_json::json!(url));
        }
    }
    obj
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
    let path_filter = match q
        .split('&')
        .find_map(|kv| kv.strip_prefix("path="))
        .map(url_decode)
    {
        Some(path) => match crate::security::normalize_client_path(&path) {
            Some(path) => Some(path),
            None => return crate::ocs::ocs_error("unsafe path", StatusCode::BAD_REQUEST, &headers, &uri),
        },
        None => None,
    };
    let shares = if shared_with_me {
        shares_for_user(&state, &user)
    } else {
        shares_of(&state, &user)
    };
    let list: Vec<serde_json::Value> = shares
        .iter()
        .filter(|s| match &path_filter {
            Some(filter) => crate::security::normalize_client_path(&s.item_source)
                .as_deref()
                == Some(filter.as_str()),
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
        return crate::ocs::ocs_error("please specify a file or folder", StatusCode::BAD_REQUEST, &headers, &uri);
    };
    let share_type: i64 = get("shareType").and_then(|v| v.parse().ok()).unwrap_or(-1);
    let permissions: i64 = match get("permissions") {
        Some(value) => match value.parse::<i64>() {
            Ok(permissions) if (0..=31).contains(&permissions) => permissions,
            _ => return crate::ocs::ocs_error("invalid permissions", StatusCode::BAD_REQUEST, &headers, &uri),
        },
        None => 1,
    };
    let expiration = get("expireDate").filter(|value| !value.is_empty());
    if expiration.as_ref().is_some_and(|value| !valid_expiration(value)) {
        return crate::ocs::ocs_error("invalid expiration date", StatusCode::BAD_REQUEST, &headers, &uri);
    }
    let hide_download = match get("hideDownload") {
        Some(value) => match parse_share_bool(&value) {
            Some(value) => value,
            None => return crate::ocs::ocs_error("invalid hideDownload value", StatusCode::BAD_REQUEST, &headers, &uri),
        },
        None => false,
    };

    let root = state.user_root(&user);
    let rel = match crate::security::normalize_client_path(&path) {
        Some(rel) => rel,
        None => return crate::ocs::ocs_error("unsafe path", StatusCode::BAD_REQUEST, &headers, &uri),
    };
    let target = match crate::security::safe_join(&root, &rel) {
        Some(target) => target,
        None => return crate::ocs::ocs_error("unsafe path", StatusCode::BAD_REQUEST, &headers, &uri),
    };
    let md = match fs::metadata(&target) {
        Ok(m) => m,
        Err(_) => {
            return crate::ocs::ocs_error("wrong path, file/folder does not exist", StatusCode::NOT_FOUND, &headers, &uri);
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
            return crate::ocs::ocs_error("please specify a valid user", StatusCode::BAD_REQUEST, &headers, &uri);
        };
        if !state.users.contains_key(&share_with) {
            return crate::ocs::ocs_error("user does not exist", StatusCode::NOT_FOUND, &headers, &uri);
        }
        let already_shared = shares_of(&state, &user).iter().any(|s| {
            s.share_type == 0
                && s.share_with.as_deref() == Some(share_with.as_str())
                && crate::security::normalize_client_path(&s.item_source).as_deref() == Some(rel.as_str())
        });
        if already_shared {
            return crate::ocs::ocs_error("already shared with this user", StatusCode::BAD_REQUEST, &headers, &uri);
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
                rel.as_str(),
                file_target,
                permissions,
                now_secs(),
                share_with,
                get("note").filter(|v: &String| !v.is_empty()),
                i64::from(hide_download),
                expiration
            ],
        );
        if res.is_err() {
            return crate::ocs::ocs_error("failed to create share", StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri);
        }
        let id = conn.last_insert_rowid();
        drop(conn);
        let Some(s) = share_by_id(&state, id) else {
            return crate::ocs::ocs_error("failed to create share", StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri);
        };
        crate::activity::log(&state, &user, "share_created", &name, Path::new(&rel), 0);
        // Event for the recipient: "user X shared with you".
        crate::activity::log(
            &state, &share_with, "file_shared",
            &format!("{} shared {} with you", user, name),
            Path::new(&rel), 0,
        );
        // Tell the recipient's client to rescan: it will discover the new mount.
        let _ = state.push_tx.send(Arc::new(crate::state::PushPayload::Share {
            owner: user.clone(),
            path: rel.to_string(),
            recipient: Some(share_with.clone()),
        }));
        return ocs_json(share_json(&state, &s, &base_url), &headers, &uri);
    }

    if share_type == 10 {
        let Some(room_token) = get("shareWith").filter(|v| !v.is_empty()) else {
            return crate::ocs::ocs_error("please specify a valid conversation", StatusCode::BAD_REQUEST, &headers, &uri);
        };
        let fid = crate::util::file_id_of(&state, &target) as i64;
        let mime = if md.is_dir() {
            "httpd/unix-directory"
        } else {
            crate::util::guess_mime(&name)
        };
        let mut ref_id = get("referenceId").unwrap_or_default();
        if ref_id.is_empty() {
            if let Some(meta_raw) = get("talkMetaData") {
                if let Ok(mv) = serde_json::from_str::<serde_json::Value>(&meta_raw) {
                    if let Some(rid_s) = mv.get("referenceId").and_then(|v| v.as_str()) {
                        ref_id = rid_s.to_string();
                    }
                }
            }
        }
        if let Err(err) = crate::talk::post_shared_file_message(
            &state,
            &user,
            &room_token,
            fid,
            &name,
            rel.as_str(),
            md.len(),
            mime,
            &base_url,
            &ref_id,
        ) {
            return crate::ocs::ocs_error(&err, StatusCode::FORBIDDEN, &headers, &uri);
        }
        return ocs_json(
            serde_json::json!({
                "id": fid.to_string(),
                "share_type": 10,
                "uid_owner": user,
                "displayname_owner": user,
                "permissions": permissions,
                "stime": now_secs(),
                "parent": serde_json::Value::Null,
                "expiration": serde_json::Value::Null,
                "token": serde_json::Value::Null,
                "uid_file_owner": user,
                "displayname_file_owner": user,
                "path": format!("/{rel}"),
                "item_type": item_type,
                "mimetype": mime,
                "item_source": fid.to_string(),
                "file_source": fid,
                "file_target": format!("/{name}"),
                "share_with": room_token,
                "share_with_displayname": room_token,
            }),
            &headers,
            &uri,
        );
    }

    if share_type != 3 {
        return crate::ocs::ocs_error("unknown share type", StatusCode::BAD_REQUEST, &headers, &uri);
    }

    // Single public link per item (capabilities.files_sharing.public.multiple_links = false).
    if shares_of(&state, &user).iter().any(|s| {
        s.share_type == 3
            && crate::security::normalize_client_path(&s.item_source).as_deref()
                == Some(rel.as_str())
    }) {
        return crate::ocs::ocs_error(
            "Only one public link share is allowed",
            StatusCode::FORBIDDEN,
            &headers,
            &uri,
        );
    }

    // Public link (128-bit CSPRNG token).
    let token = rand_token();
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
            rel.as_str(),
            format!("/{name}"),
            permissions,
            token,
            now_secs(),
            get("note").filter(|v: &String| !v.is_empty()),
            i64::from(hide_download),
            expiration,
            password
        ],
    );
    if res.is_err() {
        return crate::ocs::ocs_error("failed to create share", StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri);
    }
    let id = conn.last_insert_rowid();
    drop(conn);
    let Some(s) = share_by_id(&state, id) else {
        return crate::ocs::ocs_error("failed to create share", StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri);
    };
    crate::activity::log(&state, &user, "link_created", &name, Path::new(&rel), 0);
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
        return crate::ocs::ocs_error("invalid share id", StatusCode::BAD_REQUEST, &headers, &uri);
    };
    let Some(s) = share_by_id(&state, id).filter(|s| {
        s.uid_initiator == user || s.share_with.as_deref() == Some(user.as_str())
    }) else {
        return crate::ocs::ocs_error("share not found", StatusCode::NOT_FOUND, &headers, &uri);
    };
    let base_url = public_base_url(&state, &headers, &uri);
    ocs_json(serde_json::json!([share_json(&state, &s, &base_url)]), &headers, &uri)
}

fn valid_expiration(value: &str) -> bool {
    let Some(date) = value.get(..10) else {
        return false;
    };
    let mut parts = date.split('-');
    let (Some(year), Some(month), Some(day), None) = (
        parts.next(),
        parts.next(),
        parts.next(),
        parts.next(),
    ) else {
        return false;
    };
    let (Ok(year), Ok(month), Ok(day)) = (
        year.parse::<i64>(),
        month.parse::<u32>(),
        day.parse::<u32>(),
    ) else {
        return false;
    };
    if year < 1 || !(1..=12).contains(&month) {
        return false;
    }
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let max_day = match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    if day == 0 || day > max_day {
        return false;
    }
    value.len() == 10
        || value
            .get(10..)
            .is_some_and(|suffix| suffix.starts_with('T') || suffix.starts_with(' '))
}

fn parse_share_bool(value: &str) -> Option<bool> {
    match value {
        "true" | "1" => Some(true),
        "false" | "0" => Some(false),
        _ => None,
    }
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
        return crate::ocs::ocs_error("invalid share id", StatusCode::BAD_REQUEST, &headers, &uri);
    };
    let Some(s) = share_by_id(&state, id).filter(|s| s.uid_initiator == user) else {
        return crate::ocs::ocs_error("share not found", StatusCode::NOT_FOUND, &headers, &uri);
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

    let mut assignments = Vec::new();
    let mut values = Vec::new();
    for (param, value) in &params {
        match param.as_str() {
            "permissions" => {
                let Ok(permissions) = value.parse::<i64>() else {
                    return crate::ocs::ocs_error("invalid permissions", StatusCode::BAD_REQUEST, &headers, &uri);
                };
                if !(0..=31).contains(&permissions) {
                    return crate::ocs::ocs_error("invalid permissions", StatusCode::BAD_REQUEST, &headers, &uri);
                }
                assignments.push("permissions = ?".to_string());
                values.push(rusqlite::types::Value::Integer(permissions));
            }
            "expireDate" => {
                if !value.is_empty() && !valid_expiration(value) {
                    return crate::ocs::ocs_error("invalid expiration date", StatusCode::BAD_REQUEST, &headers, &uri);
                }
                assignments.push("expiration = ?".to_string());
                values.push(if value.is_empty() {
                    rusqlite::types::Value::Null
                } else {
                    rusqlite::types::Value::Text(value.clone())
                });
            }
            "note" | "label" => {
                assignments.push(format!("{param} = ?"));
                values.push(rusqlite::types::Value::Text(value.clone()));
            }
            "hideDownload" => {
                let Some(hide) = parse_share_bool(value) else {
                    return crate::ocs::ocs_error("invalid hideDownload value", StatusCode::BAD_REQUEST, &headers, &uri);
                };
                assignments.push("hide_download = ?".to_string());
                values.push(rusqlite::types::Value::Integer(i64::from(hide)));
            }
            "password" => {
                if s.share_type != 3 {
                    return crate::ocs::ocs_error("password is only supported for public links", StatusCode::BAD_REQUEST, &headers, &uri);
                }
                assignments.push("password = ?".to_string());
                values.push(if value.is_empty() {
                    rusqlite::types::Value::Null
                } else {
                    rusqlite::types::Value::Text(crate::users::hash_password(value))
                });
            }
            _ => {}
        }
    }
    if assignments.is_empty() {
        return crate::ocs::ocs_error("no valid share fields supplied", StatusCode::BAD_REQUEST, &headers, &uri);
    }

    let sql = format!(
        "UPDATE shares SET {} WHERE id = ?{}",
        assignments.join(", "),
        values.len() + 1
    );
    let conn = state.db.lock().unwrap();
    let result = {
        let mut stmt = match conn.prepare(&sql) {
            Ok(stmt) => stmt,
            Err(_) => {
                return crate::ocs::ocs_error("failed to update share", StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri);
            }
        };
        let mut params: Vec<&dyn rusqlite::ToSql> = values
            .iter()
            .map(|value| value as &dyn rusqlite::ToSql)
            .collect();
        params.push(&id);
        stmt.execute(rusqlite::params_from_iter(params))
    };
    drop(conn);
    if result.is_err() {
        return crate::ocs::ocs_error("failed to update share", StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri);
    }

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
        return crate::ocs::ocs_error("invalid share id", StatusCode::BAD_REQUEST, &headers, &uri);
    };
    let Some(s) = share_by_id(&state, id).filter(|s| s.uid_initiator == user) else {
        return crate::ocs::ocs_error("share not found", StatusCode::NOT_FOUND, &headers, &uri);
    };
    let conn = state.db.lock().unwrap();
    let result = conn.execute("DELETE FROM shares WHERE id = ?1", [id]);
    drop(conn);
    if result.is_err() {
        return crate::ocs::ocs_error("failed to delete share", StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri);
    }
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
    let mut all_users: std::collections::BTreeSet<String> =
        state.users.keys().cloned().collect();
    if let Ok(conn) = state.db.lock() {
        if let Ok(mut stmt) = conn.prepare("SELECT username FROM users") {
            if let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(0)) {
                for u in rows.filter_map(Result::ok) {
                    all_users.insert(u);
                }
            }
        }
    }
    let users: Vec<serde_json::Value> = all_users
        .into_iter()
        .filter(|u| u != &me && (search.is_empty() || u.to_lowercase().contains(&search)))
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

fn parse_form(body: &Bytes, query: Option<&str>) -> Vec<(String, String)> {
    let mut out = vec![];
    if let Some(q) = query {
        for pair in q.split('&') {
            if pair.is_empty() {
                continue;
            }
            let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
            out.push((url_decode(k), url_decode(v)));
        }
    }
    let text = String::from_utf8_lossy(body);
    if text.trim_start().starts_with('{') {
        if let Ok(serde_json::Value::Object(map)) = serde_json::from_str::<serde_json::Value>(&text) {
            for (k, v) in map {
                let s = match v {
                    serde_json::Value::String(s) => s,
                    serde_json::Value::Number(n) => n.to_string(),
                    serde_json::Value::Bool(b) => b.to_string(),
                    _ => continue,
                };
                out.push((k, s));
            }
            return out;
        }
    }
    for pair in text.split('&') {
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

fn rand_token() -> String {
    let bytes: [u8; 16] = rand::random();
    bytes.iter().map(|b| format!("{b:02x}")).collect()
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
fn can_edit_share(share: &Share) -> bool {
    let p = share.permissions;
    p & (2 | 4 | 8 | 16) != 0 || p == 31
}

fn public_api_info(state: &AppState, share: &Share) -> Response {
    let Some(full) = share_fs_path(state, share, None) else {
        return (StatusCode::NOT_FOUND, "Invalid path").into_response();
    };
    let meta = fs::metadata(&full).ok();
    let is_dir = share.item_type == "folder" || meta.as_ref().map(|m| m.is_dir()).unwrap_or(false);
    let name = full
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| share.token.clone().unwrap_or_default());
    let size = if is_dir { 0 } else { meta.as_ref().map(|m| m.len()).unwrap_or(0) };
    let last_mod = meta
        .as_ref()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs());
    let body = serde_json::json!({
        "token": share.token,
        "name": name,
        "itemType": if is_dir { "folder" } else { "file" },
        "size": size,
        "lastModified": last_mod.map(|s| s * 1000),
        "canEdit": can_edit_share(share),
        "contentType": if is_dir { String::new() } else { crate::util::guess_mime(&name).to_string() },
    });
    (
        StatusCode::OK,
        [(axum::http::header::CONTENT_TYPE, "application/json")],
        body.to_string(),
    )
        .into_response()
}

fn public_api_list(state: &AppState, share: &Share, rel: &str) -> Response {
    let clean_rel = rel.trim_matches('/').to_string();
    let Some(full) = share_fs_path(state, share, Some(&clean_rel)) else {
        return (StatusCode::NOT_FOUND, "Invalid path").into_response();
    };
    if !full.is_dir() {
        return (StatusCode::NOT_FOUND, "Not a folder").into_response();
    }
    let mut items = Vec::new();
    if let Ok(rd) = fs::read_dir(&full) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let Ok(m) = e.metadata() else { continue };
            let is_dir = m.is_dir();
            let size = if is_dir { 0 } else { m.len() };
            let last_mod = m
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs() * 1000);
            let path = if clean_rel.is_empty() {
                name.clone()
            } else {
                format!("{clean_rel}/{name}")
            };
            let ct = if is_dir {
                String::new()
            } else {
                crate::util::guess_mime(&name).to_string()
            };
            items.push(serde_json::json!({
                "name": name,
                "path": path,
                "isDir": is_dir,
                "size": size,
                "lastModified": last_mod,
                "contentType": ct,
            }));
        }
    }
    let body = serde_json::json!({ "path": clean_rel, "items": items });
    (
        StatusCode::OK,
        [(axum::http::header::CONTENT_TYPE, "application/json")],
        body.to_string(),
    )
        .into_response()
}

fn public_api_mkdir(state: &AppState, share: &Share, body: &[u8]) -> Response {
    if !can_edit_share(share) {
        return (StatusCode::FORBIDDEN, "Read-only link").into_response();
    }
    let Ok(v) = serde_json::from_slice::<serde_json::Value>(body) else {
        return (StatusCode::BAD_REQUEST, "Invalid JSON").into_response();
    };
    let parent = v.get("path").and_then(|x| x.as_str()).unwrap_or("").trim_matches('/');
    let name = v.get("name").and_then(|x| x.as_str()).unwrap_or("").trim().trim_matches('/');
    if name.is_empty() || name.contains('\\') || name.split('/').any(|s| s.is_empty() || s == "." || s == "..") {
        return (StatusCode::BAD_REQUEST, "Invalid folder name").into_response();
    }
    let rel = if parent.is_empty() { name.to_string() } else { format!("{parent}/{name}") };
    let Some(full) = share_fs_path(state, share, Some(&rel)) else {
        return (StatusCode::BAD_REQUEST, "Invalid path").into_response();
    };
    match fs::create_dir_all(&full) {
        Ok(_) => (StatusCode::OK, "{}").into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    }
}

fn public_api_rename(state: &AppState, share: &Share, body: &[u8]) -> Response {
    if !can_edit_share(share) {
        return (StatusCode::FORBIDDEN, "Read-only link").into_response();
    }
    let Ok(v) = serde_json::from_slice::<serde_json::Value>(body) else {
        return (StatusCode::BAD_REQUEST, "Invalid JSON").into_response();
    };
    let rel = v.get("path").and_then(|x| x.as_str()).unwrap_or("").trim_matches('/');
    let new_name = v.get("newName").and_then(|x| x.as_str()).unwrap_or("").trim();
    if rel.is_empty() || new_name.is_empty() || new_name.contains('/') || new_name.contains('\\') {
        return (StatusCode::BAD_REQUEST, "Invalid name").into_response();
    }
    let Some(src) = share_fs_path(state, share, Some(rel)) else {
        return (StatusCode::BAD_REQUEST, "Invalid source path").into_response();
    };
    let parent = rel.rsplit_once('/').map(|(p, _)| p).unwrap_or("");
    let dst_rel = if parent.is_empty() { new_name.to_string() } else { format!("{parent}/{new_name}") };
    let Some(dst) = share_fs_path(state, share, Some(&dst_rel)) else {
        return (StatusCode::BAD_REQUEST, "Invalid target path").into_response();
    };
    match fs::rename(&src, &dst) {
        Ok(_) => (StatusCode::OK, "{}").into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    }
}

fn public_api_delete(state: &AppState, share: &Share, body: &[u8]) -> Response {
    if !can_edit_share(share) {
        return (StatusCode::FORBIDDEN, "Read-only link").into_response();
    }
    let Ok(v) = serde_json::from_slice::<serde_json::Value>(body) else {
        return (StatusCode::BAD_REQUEST, "Invalid JSON").into_response();
    };
    let Some(paths) = v.get("paths").and_then(|x| x.as_array()) else {
        return (StatusCode::BAD_REQUEST, "Missing paths").into_response();
    };
    for p in paths {
        let Some(rel) = p.as_str().map(|s| s.trim_matches('/')).filter(|s| !s.is_empty()) else {
            continue;
        };
        let Some(full) = share_fs_path(state, share, Some(rel)) else {
            continue;
        };
        let res = if full.is_dir() { fs::remove_dir_all(&full) } else { fs::remove_file(&full) };
        if let Err(e) = res {
            return (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response();
        }
    }
    (StatusCode::OK, "{}").into_response()
}

fn public_api_upload(state: &AppState, share: &Share, rel: &str, body: &[u8]) -> Response {
    if !can_edit_share(share) {
        return (StatusCode::FORBIDDEN, "Read-only link").into_response();
    }
    let clean_rel = rel.trim_matches('/');
    if clean_rel.is_empty() || clean_rel.ends_with('/') {
        return (StatusCode::BAD_REQUEST, "Missing file path").into_response();
    }
    let Some(full) = share_fs_path(state, share, Some(clean_rel)) else {
        return (StatusCode::BAD_REQUEST, "Invalid path").into_response();
    };
    if let Some(parent) = full.parent() {
        let _ = fs::create_dir_all(parent);
    }
    match fs::write(&full, body) {
        Ok(_) => (StatusCode::CREATED, "{}").into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    }
}

fn public_api_move(state: &AppState, share: &Share, body: &[u8]) -> Response {
    if !can_edit_share(share) {
        return (StatusCode::FORBIDDEN, "Read-only link").into_response();
    }
    let Ok(v) = serde_json::from_slice::<serde_json::Value>(body) else {
        return (StatusCode::BAD_REQUEST, "Invalid JSON").into_response();
    };
    let dest_dir = v.get("destDir").and_then(|x| x.as_str()).unwrap_or("").trim_matches('/');
    let Some(sources) = v.get("sources").and_then(|x| x.as_array()) else {
        return (StatusCode::BAD_REQUEST, "Missing sources").into_response();
    };
    for s in sources {
        let Some(rel) = s.as_str().map(|x| x.trim_matches('/')).filter(|x| !x.is_empty()) else {
            continue;
        };
        let Some(src) = share_fs_path(state, share, Some(rel)) else {
            continue;
        };
        let name = rel.rsplit('/').next().unwrap_or(rel);
        let dst_rel = if dest_dir.is_empty() { name.to_string() } else { format!("{dest_dir}/{name}") };
        let Some(dst) = share_fs_path(state, share, Some(&dst_rel)) else {
            continue;
        };
        if let Err(e) = fs::rename(&src, &dst) {
            return (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response();
        }
    }
    (StatusCode::OK, "{}").into_response()
}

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
        "download" | "preview" => return public_download(&state, &share, &rel).await,
        "api/info" => return public_api_info(&state, &share),
        "api/list" => return public_api_list(&state, &share, &rel),
        "api/mkdir" => return public_api_mkdir(&state, &share, &body),
        "api/rename" => return public_api_rename(&state, &share, &body),
        "api/delete" => return public_api_delete(&state, &share, &body),
        "api/move" => return public_api_move(&state, &share, &body),
        "api/upload" => return public_api_upload(&state, &share, &rel, &body),
        "api/zip" => return public_api_zip(&state, &share, &uri, &body).await,
        _ => {}
    }

    let Some(full) = share_fs_path(&state, &share, Some(&rel)) else {
        return not_found_page("Invalid path.");
    };
    if !full.exists() {
        return not_found_page("The shared file or folder no longer exists.");
    }
    if let Ok(html) = std::fs::read_to_string("web/dist/index.html") {
        return (
            StatusCode::OK,
            [(axum::http::header::CONTENT_TYPE, "text/html; charset=utf-8")],
            html,
        )
            .into_response();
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

fn not_found_page(msg: &str) -> Response {
    (
        StatusCode::NOT_FOUND,
        [("Content-Type", "text/html; charset=utf-8")],
        format!(
            r#"<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>Link unavailable — Rustcloud</title><style>
:root{{--bg:#f8fafc;--card:#ffffff;--border:#e2e8f0;--text:#0f172a;--muted:#64748b;--badge-bg:#eef2ff;--badge-fg:#4f46e5;--shadow:0 12px 32px rgba(15,23,42,.08)}}
@media(prefers-color-scheme:dark){{:root{{--bg:#0b0f17;--card:#131926;--border:#1e293b;--text:#f1f5f9;--muted:#94a3b8;--badge-bg:rgba(99,102,241,.14);--badge-fg:#818cf8;--shadow:0 16px 40px rgba(0,0,0,.4)}}}}
*{{box-sizing:border-box;margin:0;padding:0}}
body{{font-family:Inter,system-ui,-apple-system,Segoe UI,Roboto,sans-serif;background:var(--bg);color:var(--text);display:flex;align-items:center;justify-content:center;min-height:100vh;padding:24px}}
.card{{width:100%;max-width:400px;background:var(--card);border:1px solid var(--border);border-radius:16px;padding:36px 28px;text-align:center;box-shadow:var(--shadow)}}
.icon{{width:48px;height:48px;margin:0 auto 18px;border-radius:9999px;background:var(--badge-bg);color:var(--badge-fg);display:inline-flex;align-items:center;justify-content:center}}
h1{{font-size:17px;font-weight:600;letter-spacing:-0.01em;margin-bottom:8px}}
p{{font-size:13.5px;line-height:1.5;color:var(--muted)}}
</style></head><body><div class="card">
<div class="icon" aria-hidden="true"><svg width="22" height="22" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M9 17H7A5 5 0 0 1 7 7"/><path d="M15 7h2a5 5 0 0 1 4 8"/><line x1="8" y1="12" x2="12" y2="12"/><line x1="2" y1="2" x2="22" y2="22"/></svg></div>
<h1>Link unavailable</h1>
<p>{msg}</p>
</div></body></html>"#
        ),
    )
        .into_response()
}

async fn public_api_zip(state: &AppState, share: &Share, uri: &Uri, body: &[u8]) -> Response {
    if share.hide_download != 0 {
        return (StatusCode::FORBIDDEN, "Download is disabled for this share.").into_response();
    }
    let mut raw_paths: Vec<String> = Vec::new();
    if let Ok(v) = serde_json::from_slice::<serde_json::Value>(body) {
        if let Some(arr) = v.get("paths").and_then(|x| x.as_array()) {
            for p in arr {
                if let Some(s) = p.as_str() {
                    raw_paths.push(s.to_string());
                }
            }
        }
    }
    if raw_paths.is_empty() {
        let q = uri.query().unwrap_or_default();
        for kv in q.split('&') {
            if let Some(v) = kv.strip_prefix("path=") {
                raw_paths.push(url_decode(v));
            } else if let Some(v) = kv.strip_prefix("paths=") {
                let decoded = url_decode(v);
                if let Ok(arr) = serde_json::from_str::<Vec<String>>(&decoded) {
                    raw_paths.extend(arr);
                }
            }
        }
    }
    if raw_paths.is_empty() {
        return (StatusCode::BAD_REQUEST, "Missing paths").into_response();
    }
    let mut targets = Vec::new();
    for p in raw_paths {
        let rel = p.trim_matches('/');
        if let Some(full) = share_fs_path(state, share, Some(rel)) {
            if full.exists() {
                let name = full
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "item".into());
                targets.push((full, name));
            }
        }
    }
    if targets.is_empty() {
        return (StatusCode::BAD_REQUEST, "No valid paths").into_response();
    }
    let mut resp = Response::new(crate::streaming::zip_stream_body(targets));
    resp.headers_mut().insert("Content-Type", "application/zip".parse().unwrap());
    resp.headers_mut().insert("Content-Disposition", "attachment; filename=\"download.zip\"".parse().unwrap());
    resp
}

/// Download: a file as is; a folder as zip (store, no compression).
async fn public_download(state: &AppState, share: &Share, rel: &str) -> Response {
    if share.hide_download != 0 {
        return (StatusCode::FORBIDDEN, "Download is disabled for this share.").into_response();
    }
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
        let mut resp = Response::new(crate::streaming::zip_stream_body(vec![(full, item_name)]));
        resp.headers_mut()
            .insert("Content-Type", "application/zip".parse().unwrap());
        resp.headers_mut().insert(
            "Content-Disposition",
            format!("attachment; filename*=UTF-8''{}", url_encode(&archive_name))
                .parse()
                .unwrap(),
        );
        resp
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
        return (
            StatusCode::UNAUTHORIZED,
            [("WWW-Authenticate", "Basic realm=\"public.php/webdav\"")],
        )
            .into_response();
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
    if share.hide_download != 0 && matches!(method.as_str(), "GET" | "HEAD") {
        return StatusCode::FORBIDDEN.into_response();
    }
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
            let depth = headers
                .get("Depth")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("1");
            let encode_href = |p: &str| -> String {
                p.split('/')
                    .filter(|s| !s.is_empty())
                    .map(|seg| {
                        seg.bytes()
                            .map(|b| match b {
                                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                                    (b as char).to_string()
                                }
                                _ => format!("%{b:02X}"),
                            })
                            .collect::<String>()
                    })
                    .collect::<Vec<_>>()
                    .join("/")
            };
            let append_prop = |buf: &mut String, href_rel: &str, disk_path: &Path, display: &str| {
                let is_dir = disk_path.is_dir();
                let encoded = encode_href(href_rel);
                let href = if encoded.is_empty() {
                    "/public.php/webdav/".to_string()
                } else if is_dir {
                    format!("/public.php/webdav/{encoded}/")
                } else {
                    format!("/public.php/webdav/{encoded}")
                };
                let meta = fs::metadata(disk_path).ok();
                let size = if is_dir {
                    0
                } else {
                    meta.as_ref().map(|m| m.len()).unwrap_or(0)
                };
                let mtime = if meta.is_some() {
                    crate::util::http_date(disk_path)
                } else {
                    String::new()
                };
                let etag = if meta.is_some() {
                    crate::util::etag_of(disk_path)
                } else {
                    String::new()
                };
                let res_type = if is_dir { "<d:collection/>" } else { "" };
                let win32_attr = match (is_dir, can_edit_share(&share)) {
                    (true, false) => "00000011",
                    (false, false) => "00000001",
                    (true, true) => "00000010",
                    (false, true) => "00000080",
                };
                let len_xml = if is_dir {
                    String::new()
                } else {
                    format!("<d:getcontentlength>{size}</d:getcontentlength>")
                };
                buf.push_str(&format!(
                    "<d:response><d:href>{href}</d:href>\
                     <d:propstat><d:prop>\
                     <d:displayname>{}</d:displayname>\
                     <d:resourcetype>{res_type}</d:resourcetype>\
                     <d:getlastmodified>{mtime}</d:getlastmodified>\
                     <d:getetag>{}</d:getetag>\
                     <Z:Win32FileAttributes>{win32_attr}</Z:Win32FileAttributes>\
                     {len_xml}\
                     </d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>",
                    crate::util::xml_escape(display),
                    crate::util::xml_escape(&etag),
                ));
            };
            let root_name = if rel.is_empty() {
                share.file_target.trim_start_matches('/').to_string()
            } else {
                rel.rsplit('/').next().unwrap_or(&rel).to_string()
            };
            let mut body = String::from("<?xml version=\"1.0\" encoding=\"utf-8\"?><d:multistatus xmlns:d=\"DAV:\" xmlns:Z=\"urn:schemas-microsoft-com:\">");
            append_prop(&mut body, &rel, &full, &root_name);
            if full.is_dir() && depth != "0" {
                if let Ok(rd) = fs::read_dir(&full) {
                    for e in rd.flatten() {
                        let name = e.file_name().to_string_lossy().into_owned();
                        if name.starts_with('.') {
                            continue;
                        }
                        let child_rel = if rel.is_empty() {
                            name.clone()
                        } else {
                            format!("{rel}/{name}")
                        };
                        append_prop(&mut body, &child_rel, &e.path(), &name);
                    }
                }
            }
            body.push_str("</d:multistatus>");
            (StatusCode::MULTI_STATUS, [("Content-Type", "application/xml; charset=utf-8")], body).into_response()
        }
        "OPTIONS" => {
            let allow = if can_edit_share(&share) {
                "OPTIONS, GET, HEAD, DELETE, PROPFIND, PUT, MKCOL"
            } else {
                "OPTIONS, GET, HEAD, PROPFIND"
            };
            (
                StatusCode::OK,
                [("DAV", "1, 3, extended-mkcol, 2"),
                 ("Allow", allow),
                 ("MS-Author-Via", "DAV")],
            )
                .into_response()
        }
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
                return (
                    StatusCode::METHOD_NOT_ALLOWED,
                    [("Allow", "OPTIONS, GET, HEAD, PROPFIND")],
                )
                    .into_response();
            }
            let Some(base) = share_fs_path(&state, &share, None) else {
                return StatusCode::FORBIDDEN.into_response();
            };
            if !crate::security::is_strict_share_child(&base, &full) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::Arc;

    fn test_state(tag: &str) -> (AppState, PathBuf) {
        let dir = std::env::temp_dir().join(format!(
            "rustcloud-share-test-{tag}-{}",
            rand::random::<u64>()
        ));
        let _ = fs::remove_dir_all(&dir);
        let root = dir.join("non-standard-root");
        fs::create_dir_all(&root).unwrap();
        let mut user_roots = HashMap::new();
        user_roots.insert("test".to_string(), root);
        let state = AppState {
            data_dir: dir.clone(),
            public_base_url: None,
            port: 8080,
            max_versions: crate::config::DEFAULT_MAX_VERSIONS,
            uploads_root: dir.join("uploads"),
            users: HashMap::new(),
            user_roots,
            login_flow: Arc::new(std::sync::Mutex::new(HashMap::new())),
            push_tx: tokio::sync::broadcast::channel::<Arc<crate::state::PushPayload>>(16).0,
            db: Arc::new(std::sync::Mutex::new(
                rusqlite::Connection::open_in_memory().unwrap(),
            )),
            db_read: Arc::new(std::sync::Mutex::new(Vec::new())),
            locks: Arc::new(std::sync::Mutex::new(HashMap::new())),
        };
        crate::index::db_init(&state);
        db_init(&state);
        (state, dir)
    }

    #[test]
    fn share_json_uses_file_id_and_relative_path() {
        let (state, dir) = test_state("json");
        let path = state.user_root("test").join("docs/file.txt");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, b"content").unwrap();
        let expected = crate::index::fileid_get_or_create(&state, &path, 12345);
        let share = Share {
            id: 99,
            share_type: 3,
            uid_initiator: "test".into(),
            item_type: "file".into(),
            item_source: "docs/file.txt".into(),
            file_target: "/file.txt".into(),
            permissions: 1,
            token: Some("token".into()),
            stime: 0,
            note: None,
            label: None,
            hide_download: 0,
            password: None,
            expiration: None,
            share_with: None,
        };
        let json = share_json(&state, &share, "https://public.example");
        assert_eq!(json["item_source"], expected);
        assert_eq!(json["file_source"], expected);
        assert_ne!(json["item_source"], share.id);
        assert_eq!(json["path"], "/docs/file.txt");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn public_url_uses_configuration_and_forwarded_authority() {
        let (mut state, dir) = test_state("url");
        let uri: Uri = "/ocs/v2.php/apps/files_sharing/api/v1/shares".parse().unwrap();
        let mut headers = HeaderMap::new();
        headers.insert("host", "cloud.example".parse().unwrap());
        headers.insert("x-forwarded-proto", "https".parse().unwrap());
        assert_eq!(public_base_url(&state, &headers, &uri), "https://cloud.example");

        state.public_base_url = Some("https://public.example:444/".into());
        assert_eq!(
            public_base_url(&state, &headers, &uri),
            "https://public.example:444"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn hide_download_blocks_direct_and_webdav_downloads() {
        let (state, dir) = test_state("hide-download");
        let path = state.user_root("test").join("file.txt");
        fs::write(&path, b"secret").unwrap();
        {
            let conn = state.db.lock().unwrap();
            conn.execute(
                "INSERT INTO shares(share_type, uid_initiator, item_type, item_source, file_target, permissions, token, stime, hide_download)
                 VALUES (3, 'test', 'file', 'file.txt', '/file.txt', 1, 'token', 0, 1)",
                [],
            )
            .unwrap();
        }
        let share = share_by_token(&state, "token").unwrap();
        let response = public_download(&state, &share, "").await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN);

        let mut headers = HeaderMap::new();
        headers.insert("authorization", "Basic dG9rZW46".parse().unwrap());
        let response = public_webdav(
            State(state),
            axum::http::Method::GET,
            headers,
            "/public.php/webdav/file.txt".parse().unwrap(),
            axum::body::Body::empty(),
        )
        .await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn update_persists_fields_and_clears_password() {
        let (mut state, dir) = test_state("update");
        state.users.insert("test".into(), crate::users::hash_password("secret"));
        let path = state.user_root("test").join("file.txt");
        fs::write(&path, b"content").unwrap();
        {
            let conn = state.db.lock().unwrap();
            conn.execute(
                "INSERT INTO shares(id, share_type, uid_initiator, item_type, item_source, file_target, permissions, token, stime, note, label, hide_download, password, expiration, share_with)
                 VALUES (1, 3, 'test', 'file', 'file.txt', '/file.txt', 1, 'token', 0, NULL, NULL, 0, ?1, NULL, NULL)",
                [crate::users::hash_password("old")],
            )
            .unwrap();
        }
        let mut headers = HeaderMap::new();
        headers.insert("authorization", "Bearer secret".parse().unwrap());
        let uri: Uri = "/ocs/v2.php/apps/files_sharing/api/v1/shares/1?format=json".parse().unwrap();
        let response = shares_update(
            State(state.clone()),
            headers,
            uri,
            AxumPath("1".into()),
            Bytes::from_static(
                b"password=&hideDownload=true&permissions=3&expireDate=2099-01-01&note=new&label=label",
            ),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        let updated = share_by_id(&state, 1).unwrap();
        assert!(updated.password.is_none());
        assert_eq!(updated.hide_download, 1);
        assert_eq!(updated.permissions, 3);
        assert_eq!(updated.expiration.as_deref(), Some("2099-01-01"));
        assert_eq!(updated.note.as_deref(), Some("new"));
        assert_eq!(updated.label.as_deref(), Some("label"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn share_update_validation_rejects_invalid_values() {
        assert!(valid_expiration("2024-02-29"));
        assert!(valid_expiration("2099-01-01T00:00:00Z"));
        for value in ["2023-02-29", "not-a-date", "2024-13-01", "2024-01-32"] {
            assert!(!valid_expiration(value), "accepted {value}");
        }
        assert_eq!(parse_share_bool("true"), Some(true));
        assert_eq!(parse_share_bool("0"), Some(false));
        assert_eq!(parse_share_bool("yes"), None);
    }

    #[test]
    fn rand_token_is_128_bit_hex_and_unique() {
        let a = rand_token();
        let b = rand_token();
        assert_eq!(a.len(), 32);
        assert_eq!(b.len(), 32);
        assert!(a.chars().all(|c| matches!(c, '0'..='9' | 'a'..='f')));
        assert_ne!(a, b);
    }

    #[tokio::test]
    async fn public_webdav_unauth_returns_www_authenticate() {
        let (state, dir) = test_state("webdav_unauth");
        for method in [axum::http::Method::OPTIONS, axum::http::Method::from_bytes(b"PROPFIND").unwrap()] {
            let response = public_webdav(
                State(state.clone()),
                method,
                HeaderMap::new(),
                "/public.php/webdav/".parse().unwrap(),
                axum::body::Body::empty(),
            )
            .await;
            assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
            let www = response
                .headers()
                .get("www-authenticate")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("");
            assert!(www.contains("Basic"), "missing WWW-Authenticate: {www}");
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn public_webdav_readonly_options_delete_and_propfind() {
        let (state, dir) = test_state("webdav_ro");
        let folder = state.user_root("test").join("Shared Folder");
        fs::create_dir_all(&folder).unwrap();
        let file = folder.join("hello world.txt");
        fs::write(&file, b"hello").unwrap();
        {
            let conn = state.db.lock().unwrap();
            conn.execute(
                "INSERT INTO shares(share_type, uid_initiator, item_type, item_source, file_target, permissions, token, stime, hide_download)
                 VALUES (3, 'test', 'folder', 'Shared Folder', '/Shared Folder', 1, 'rotoken', 0, 0)",
                [],
            )
            .unwrap();
        }
        let mut headers = HeaderMap::new();
        headers.insert("authorization", "Basic cm90b2tlbjo=".parse().unwrap()); // "rotoken:"

        let opt = public_webdav(
            State(state.clone()),
            axum::http::Method::OPTIONS,
            headers.clone(),
            "/public.php/webdav/".parse().unwrap(),
            axum::body::Body::empty(),
        )
        .await;
        assert_eq!(opt.status(), StatusCode::OK);
        let allow = opt.headers().get("allow").unwrap().to_str().unwrap();
        assert!(!allow.contains("DELETE") && !allow.contains("PUT") && !allow.contains("MKCOL"));

        let del = public_webdav(
            State(state.clone()),
            axum::http::Method::DELETE,
            headers.clone(),
            "/public.php/webdav/hello%20world.txt".parse().unwrap(),
            axum::body::Body::empty(),
        )
        .await;
        assert_eq!(del.status(), StatusCode::METHOD_NOT_ALLOWED);
        assert!(file.exists(), "read-only DELETE must not remove file on disk");

        let mut pf_headers = headers;
        pf_headers.insert("depth", "1".parse().unwrap());
        let pf = public_webdav(
            State(state),
            axum::http::Method::from_bytes(b"PROPFIND").unwrap(),
            pf_headers,
            "/public.php/webdav/".parse().unwrap(),
            axum::body::Body::empty(),
        )
        .await;
        assert_eq!(pf.status(), StatusCode::MULTI_STATUS);
        let body = axum::body::to_bytes(pf.into_body(), 1024 * 1024).await.unwrap();
        let xml = std::str::from_utf8(&body).unwrap();
        assert!(xml.contains("<d:collection/>"));
        assert!(xml.contains("/public.php/webdav/hello%20world.txt"));
        assert!(xml.contains("<d:getcontentlength>5</d:getcontentlength>"));
        assert!(xml.contains("<Z:Win32FileAttributes>00000001</Z:Win32FileAttributes>"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn public_webdav_delete_on_share_root_is_forbidden() {
        let (state, dir) = test_state("webdav_del_root");
        let folder = state.user_root("test").join("EditableRoot");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("keep.txt"), b"ok").unwrap();
        {
            let conn = state.db.lock().unwrap();
            conn.execute(
                "INSERT INTO shares(share_type, uid_initiator, item_type, item_source, file_target, permissions, token, stime, hide_download)
                 VALUES (3, 'test', 'folder', 'EditableRoot', '/EditableRoot', 31, 'rwtoken', 0, 0)",
                [],
            )
            .unwrap();
        }
        let mut headers = HeaderMap::new();
        headers.insert("authorization", "Basic cnd0b2tlbjo=".parse().unwrap()); // "rwtoken:"
        let del = public_webdav(
            State(state),
            axum::http::Method::DELETE,
            headers,
            "/public.php/webdav/".parse().unwrap(),
            axum::body::Body::empty(),
        )
        .await;
        assert_eq!(del.status(), StatusCode::FORBIDDEN);
        assert!(folder.join("keep.txt").exists(), "share root must never be deleted via public_webdav");
        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn shares_get_returns_array_and_element_in_xml() {
        let (mut state, dir) = test_state("shares-get-xml");
        state.users.insert("test".into(), crate::users::hash_password("secret"));
        fs::write(state.user_root("test").join("note.txt"), b"hello").unwrap();
        {
            let conn = state.db.lock().unwrap();
            conn.execute(
                "INSERT INTO shares(id, share_type, uid_initiator, share_with, item_type, item_source, file_target, permissions, stime)
                 VALUES (77, 0, 'test', 'alex', 'file', 'note.txt', '/note.txt', 1, 1000)",
                [],
            )
            .unwrap();
        }
        let mut headers = HeaderMap::new();
        headers.insert("authorization", "Basic dGVzdDpzZWNyZXQ=".parse().unwrap());
        let uri: Uri = "/ocs/v2.php/apps/files_sharing/api/v1/shares/77?include_tags=true".parse().unwrap();
        let resp = shares_get(State(state.clone()), headers, uri, AxumPath("77".into())).await;
        assert_eq!(resp.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(resp.into_body(), 1024 * 64).await.unwrap();
        let xml = String::from_utf8(bytes.to_vec()).unwrap();
        assert!(xml.contains("<data>\n    <element>"), "expected <element> wrapper in XML, got:\n{xml}");
        assert!(xml.contains("<share_with>alex</share_with>"), "xml={xml}");
        assert!(!xml.contains("<url>"), "user share XML must not contain <url>:\n{xml}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn single_public_link_per_item_enforced() {
        let (mut state, dir) = test_state("single-link");
        state.users.insert("test".into(), crate::users::hash_password("secret"));
        fs::create_dir_all(state.user_root("test").join("Docs")).unwrap();
        crate::index::db_init(&state);
        let mut headers = HeaderMap::new();
        headers.insert("authorization", "Basic dGVzdDpzZWNyZXQ=".parse().unwrap());
        let uri: Uri = "/ocs/v2.php/apps/files_sharing/api/v1/shares?format=json".parse().unwrap();

        let r1 = shares_create(
            State(state.clone()),
            headers.clone(),
            uri.clone(),
            Bytes::from_static(b"path=%2FDocs&shareType=3"),
        )
        .await;
        assert_eq!(r1.status(), StatusCode::OK);

        let r2 = shares_create(
            State(state.clone()),
            headers,
            uri,
            Bytes::from_static(b"path=%2FDocs&shareType=3"),
        )
        .await;
        assert_eq!(r2.status(), StatusCode::FORBIDDEN);
        let _ = fs::remove_dir_all(&dir);
    }
}
