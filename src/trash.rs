//! Trash bin (analogous to files_trashbin): a WebDAV DELETE moves the file to
//! the hidden folder <root>/.rc-trashbin under the name <name>.d<timestamp> (as in NC),
//! restore — MOVE from the DAV collection /remote.php/dav/trashbin/trashbin/<user>/.
use std::fs;
use std::path::{Path, PathBuf};

use axum::extract::{Path as AxumPath, RawQuery, State};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::{IntoResponse, Response};

use crate::auth::unauthorized;
use crate::index::path_str;
use crate::state::AppState;
use crate::util::*;

pub(crate) const TRASH_DIR: &str = ".rustcloud/trashbin";
pub(crate) const OLD_TRASH_DIR: &str = ".rc-trashbin";

pub(crate) fn trash_root(state: &AppState, user: &str) -> PathBuf {
    state.user_root(user).join(TRASH_DIR)
}

/// Trash entries are direct children of the user's trash directory. In
/// particular, an encoded slash or `..` must never be joined to the trash root.
fn trash_entry_path(troot: &Path, entry: &str) -> Option<PathBuf> {
    if entry.contains('/') {
        return None;
    }
    crate::security::safe_join(troot, entry)
}

/// Hidden folder (dotfile) — not indexed and not visible in listings.
pub(crate) fn is_hidden(path: &Path) -> bool {
    path.file_name()
        .map(|n| n.to_string_lossy().starts_with('.'))
        .unwrap_or(false)
}

/// Move a file/folder to the user's trash bin. Returns the path in the trash bin.
pub(crate) fn move_to_trash(state: &AppState, user: &str, target: &Path) -> std::io::Result<PathBuf> {
    let troot = trash_root(state, user);
    let _ = fs::create_dir_all(&troot);
    let name = target
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".into());
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let mut tpath = troot.join(format!("{name}.d{ts}"));
    let mut n = 0u32;
    while tpath.exists() {
        n += 1;
        tpath = troot.join(format!("{name}.d{ts}-{n}"));
    }
    fs::rename(target, &tpath)?;
    // Record for restoration: path in the trash bin -> original location.
    let orig = path_str(&target);
    {
        let conn = state.db.lock().unwrap();
        let _ = conn.execute(
            "INSERT OR REPLACE INTO trashbin(tpath, orig, name, deleted_at) VALUES (?1, ?2, ?3, ?4)",
            rusqlite::params![path_str(&tpath), orig, name, ts as i64],
        );
        // Remove favorites of the deleted paths.
        let prefix = target.to_string_lossy().into_owned();
        let pattern = format!(
            "{}\\\\%",
            prefix.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")
        );
        let _ = conn.execute("DELETE FROM favorites WHERE path = ?1", [prefix]);
        let _ = conn.execute("DELETE FROM favorites WHERE path LIKE ?1 ESCAPE '\\'", [&pattern]);
    }
    // Remove from the file index (files in the trash bin are not indexed).
    crate::index::db_remove_prefix(state, target);
    Ok(tpath)
}

/// Delete an entry from the trash table (on restore/erase).
fn trash_row_remove(state: &AppState, tpath: &Path) {
    let conn = state.db.lock().unwrap();
    let _ = conn.execute("DELETE FROM trashbin WHERE tpath = ?1", [path_str(tpath)]);
}

fn trash_list(state: &AppState, user: &str) -> Vec<(PathBuf, String, String, i64)> {
    let conn = state.db.lock().unwrap();
    let mut stmt = match conn.prepare("SELECT tpath, orig, name, deleted_at FROM trashbin") {
        Ok(s) => s,
        Err(_) => return vec![],
    };
    let prefix = trash_root(state, user);
    stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, i64>(3)?,
        ))
    })
    .ok()
    .map(|rows| {
        rows.flatten()
            .filter(|r| {
                let path = Path::new(&r.0);
                let Some(name) = path.file_name().map(|name| name.to_string_lossy().into_owned()) else {
                    return false;
                };
                path.parent() == Some(prefix.as_path())
                    && trash_entry_path(&prefix, &name).as_deref() == Some(path)
            })
            .map(|r| (PathBuf::from(r.0), r.1, r.2, r.3))
            .collect()
    })
    .unwrap_or_default()
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn href_escape(s: &str) -> String {
    // Encode everything except unreserved characters and '/'.
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn entry_response(state: &AppState, user: &str, tpath: &Path, orig: &str, name: &str, deleted_at: i64) -> Option<String> {
    let href = format!("/remote.php/dav/trashbin/{user}/trash/{}", tpath.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
    let is_dir = tpath.is_dir();
    let (rtype, size) = if is_dir {
        ("<d:resourcetype><d:collection/></d:resourcetype>".to_string(), crate::index::folder_size(state, tpath))
    } else {
        ("<d:resourcetype/>".to_string(), fs::metadata(tpath).map(|m| m.len()).unwrap_or(0))
    };
    let modified = std::time::UNIX_EPOCH + std::time::Duration::from_secs(deleted_at as u64);
    let original_client = crate::security::relative_user_path(state, user, Path::new(orig))
        .map(|path| if path.is_empty() { path } else { format!("/{}", path) })?;
    Some(format!(
        "<d:response><d:href>{}</d:href>\
         <d:propstat><d:prop>\
         <d:getlastmodified>{}</d:getlastmodified>\
         {rtype}\
         <d:getcontentlength>{size}</d:getcontentlength>\
         <d:getetag>{:x}</d:getetag>\
         <nc:trashbin-filename>{}</nc:trashbin-filename>\
         <nc:trashbin-original-location>{}</nc:trashbin-original-location>\
         <nc:trashbin-deletion-time>{}</nc:trashbin-deletion-time>\
         <oc:permissions>GDNRKS</oc:permissions>\
         </d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>",
        href_escape(&href),
        httpdate::fmt_http_date(modified),
        deleted_at as u64,
        xml_escape(name),
        xml_escape(&original_client),
        deleted_at
    ))
}

fn multistatus(responses: String) -> Response {
    let body = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\
         <d:multistatus xmlns:d=\"DAV:\" xmlns:oc=\"http://owncloud.org/ns\" \
         xmlns:nc=\"http://nextcloud.org/ns\">{responses}</d:multistatus>"
    );
    let mut resp = (StatusCode::MULTI_STATUS, body).into_response();
    resp.headers_mut().insert(
        "Content-Type",
        axum::http::HeaderValue::from_static("application/xml; charset=utf-8"),
    );
    resp
}

/// Trash bin DAV handler: /remote.php/dav/trashbin[/{*rest}].
pub(crate) async fn handler(
    State(state): State<AppState>,
    method: Method,
    AxumPath(rest): AxumPath<String>,
    headers: HeaderMap,
    RawQuery(_query): RawQuery,
    _body: axum::body::Body,
) -> Response {
    let Some(user) = crate::auth::check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    let parts: Vec<String> = rest
        .split('/')
        .filter(|s| !s.is_empty())
        .map(url_decode)
        .collect();
    // /trashbin/<user>/trash[/<entry>] — as on the real server (clients
    // (Nextcloud Android) list /trashbin/<user>/trash/).
    // Also allow /trashbin/trashbin/<user>[/<entry>] (older clients).
    let segs: Vec<&str> = parts.iter().map(|s| s.as_str()).collect();
    let (entry, owner) = match segs.as_slice() {
        ["trashbin", u, "trash"] => (None, *u),
        ["trashbin", u, "trash", e] => (Some(*e), *u),
        [u, "trash"] => (None, *u),
        [u, "trash", e] => (Some(*e), *u),
        ["trashbin", u, e] => (Some(*e), *u),
        ["trashbin", u] => (None, *u),
        [u, e] => (Some(*e), *u),
        [u] => (None, *u),
        [] => return multistatus(String::new()),
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    if owner != user {
        return StatusCode::FORBIDDEN.into_response();
    }
    let m = method.as_str();
    let troot = trash_root(&state, &user);

    match (m, entry) {
        // PROPFIND of the root/entry
        ("PROPFIND", None) => {
            let _ = fs::create_dir_all(&troot);
            let mut responses = format!(
                "<d:response><d:href>/remote.php/dav/trashbin/{user}/trash/</d:href>\
                 <d:propstat><d:prop><d:resourcetype><d:collection/></d:resourcetype>\
                 </d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>"
            );
            let depth = headers.get("Depth").and_then(|v| v.to_str().ok()).unwrap_or("0");
            if depth != "0" {
                for (tpath, orig, name, ts) in trash_list(&state, &user) {
                    if tpath.exists() {
                        if let Some(response) = entry_response(&state, &user, &tpath, &orig, &name, ts) {
                            responses.push_str(&response);
                        }
                    }
                }
            }
            multistatus(responses)
        }
        ("PROPFIND", Some(e)) => {
            let Some(tpath) = trash_entry_path(&troot, e) else {
                return StatusCode::BAD_REQUEST.into_response();
            };
            if !tpath.exists() {
                return StatusCode::NOT_FOUND.into_response();
            }
            match trash_row(&state, &tpath) {
                Some((orig, name, ts)) => {
                    match entry_response(&state, &user, &tpath, &orig, &name, ts) {
                        Some(response) => multistatus(response),
                        None => StatusCode::NOT_FOUND.into_response(),
                    }
                }
                None => StatusCode::NOT_FOUND.into_response(),
            }
        }
        // GET/HEAD — download a file from the trash bin.
        ("GET" | "HEAD", Some(e)) => {
            let Some(tpath) = trash_entry_path(&troot, e) else {
                return StatusCode::BAD_REQUEST.into_response();
            };
            if !tpath.is_file() {
                return StatusCode::NOT_FOUND.into_response();
            }
            let name = trash_row(&state, &tpath).map(|r| r.1).unwrap_or_else(|| e.to_string());
            let mime = guess_mime(&name);
            let length = match fs::metadata(&tpath) {
                Ok(metadata) => metadata.len(),
                Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
            };
            let mut resp = if m == "HEAD" {
                Response::new(axum::body::Body::empty())
            } else {
                let file = match tokio::fs::File::open(&tpath).await {
                    Ok(file) => file,
                    Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
                };
                Response::new(crate::streaming::file_body(file, length))
            };
            resp.headers_mut().insert("Content-Type", mime.parse().unwrap());
            resp.headers_mut().insert(
                "Content-Length",
                length.to_string().parse().unwrap(),
            );
            resp
        }
        // DELETE of an entry — erase permanently; DELETE of the root — empty the trash bin.
        ("DELETE", Some(e)) => {
            let Some(tpath) = trash_entry_path(&troot, e) else {
                return StatusCode::BAD_REQUEST.into_response();
            };
            if !tpath.exists() {
                return StatusCode::NOT_FOUND.into_response();
            }
            // On permanent erase, also remove the file's versions (by original-location).
            if let Some((orig, _, _)) = trash_row(&state, &tpath) {
                crate::versions::purge(&state, &user, Path::new(&orig));
            }
            match remove_recursive(&tpath) {
                Ok(_) => {
                    trash_row_remove(&state, &tpath);
                    StatusCode::NO_CONTENT.into_response()
                }
                Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
            }
        }
        ("DELETE", None) => {
            for (tpath, orig, _, _) in trash_list(&state, &user) {
                // Emptying the trash bin also erases the versions of the
                // deleted files, exactly like erasing a single entry.
                crate::versions::purge(&state, &user, Path::new(&orig));
                let _ = remove_recursive(&tpath);
                trash_row_remove(&state, &tpath);
            }
            StatusCode::NO_CONTENT.into_response()
        }
        // MOVE of an entry — restore. Destination: /dav/files/<user>/<path>.
        ("MOVE", Some(e)) => {
            let Some(tpath) = trash_entry_path(&troot, e) else {
                return StatusCode::BAD_REQUEST.into_response();
            };
            if !tpath.exists() {
                return StatusCode::NOT_FOUND.into_response();
            }
            let Some((orig, name, _ts)) = trash_row(&state, &tpath) else {
                return StatusCode::NOT_FOUND.into_response();
            };
            let dest_raw = headers
                .get("Destination")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("");
            // Destination: /remote.php/dav/files/<user>/<path> (or a full URL).
            // A malformed or cross-user destination is an error, never a
            // fallback to an arbitrary original path from the database.
            let dest = if dest_raw.is_empty() {
                let original = PathBuf::from(&orig);
                if !crate::security::authorize_user_path(&state, &user, &original) {
                    return StatusCode::FORBIDDEN.into_response();
                }
                original
            } else {
                let dest_path = crate::dav::parse_destination_path(dest_raw);
                let Some((dest_user, sub)) = dest_path
                    .strip_prefix("/remote.php/dav/files/")
                    .and_then(|rest| rest.split_once('/'))
                else {
                    return StatusCode::BAD_REQUEST.into_response();
                };
                if dest_user != user {
                    return StatusCode::FORBIDDEN.into_response();
                }
                let Some(dest) = crate::security::safe_join(
                    &state.user_root(&user),
                    sub,
                ) else {
                    return StatusCode::BAD_REQUEST.into_response();
                };
                dest
            };
            if let Some(parent) = dest.parent() {
                let _ = fs::create_dir_all(parent);
            }
            let overwrite = headers.get("Overwrite").and_then(|v| v.to_str().ok()).unwrap_or("T");
            if dest.exists() && overwrite == "F" {
                return StatusCode::PRECONDITION_FAILED.into_response();
            }
            match fs::rename(&tpath, &dest) {
                Ok(_) => {
                    trash_row_remove(&state, &tpath);
                    crate::index::update_file(&state, &dest);
                    crate::activity::log(&state, &user, "file_restored", "You restored file",
                        &dest, crate::util::file_id_of(&state, &dest));
                    StatusCode::CREATED.into_response()
                }
                Err(_) => match fs_extra_copy(&tpath, &dest) {
                    Ok(_) => {
                        let _ = remove_recursive(&tpath);
                        trash_row_remove(&state, &tpath);
                        crate::index::update_file(&state, &dest);
                        crate::activity::log(&state, &user, "file_restored", "You restored file",
                            &dest, crate::util::file_id_of(&state, &dest));
                        StatusCode::CREATED.into_response()
                    }
                    Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
                },
            }
        }
        _ => StatusCode::METHOD_NOT_ALLOWED.into_response(),
    }
}

fn trash_row(state: &AppState, tpath: &Path) -> Option<(String, String, i64)> {
    let conn = state.db.lock().unwrap();
    conn.query_row(
        "SELECT orig, name, deleted_at FROM trashbin WHERE tpath = ?1",
        [path_str(tpath)],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )
    .ok()
}

/// Migration: move the contents of old .trashbin into .rc-trashbin
/// (performed once at server startup).
pub(crate) fn migrate_old_trash(state: &AppState) {
    for root in state.all_roots() {
        // Intermediate migration .rc-trashbin -> .rustcloud/trashbin.
        let new = root.join(TRASH_DIR);
        let mid = root.join(OLD_TRASH_DIR);
        if mid.exists() && !new.exists() {
            let _ = fs::create_dir_all(new.parent().unwrap_or(&new));
            match fs::rename(&mid, &new) {
                Ok(()) => {
                // DB paths refer to the old directory — rewrite them.
                let old_s = path_str(&mid);
                let new_s = path_str(&new);
                let conn = state.db.lock().unwrap();
                let _ = conn.execute(
                    "UPDATE trashbin SET tpath = REPLACE(tpath, ?1, ?2) WHERE instr(tpath, ?1) > 0",
                    rusqlite::params![old_s, new_s],
                );
                let _ = fs::remove_dir(&mid);
            }
                Err(e) => eprintln!("trash: миграция {} не удалась: {e}", mid.display()),
            }
        }
        let old = root.join(".trashbin");
        if !old.exists() {
            continue;
        }
        let new = root.join(TRASH_DIR);
        let _ = fs::create_dir_all(&new);
        if let Ok(rd) = fs::read_dir(&old) {
            for e in rd.flatten() {
                let from = e.path();
                let Some(fname) = from.file_name().map(|n| n.to_string_lossy().into_owned()) else { continue };
                let to = new.join(&fname);
                if fs::rename(&from, &to).is_ok() {
                    let old_s = path_str(&from);
                    let new_s = path_str(&to);
                    let conn = state.db.lock().unwrap();
                    let _ = conn.execute(
                        "UPDATE OR REPLACE trashbin SET tpath = ?2 WHERE tpath = ?1",
                        rusqlite::params![old_s, new_s],
                    );
                }
            }
        }
        let _ = fs::remove_dir(&old);
    }
}

#[cfg(test)]
mod tests {
    use super::{move_to_trash, trash_root, trash_entry_path};
    use std::path::Path;

    #[test]
    fn trash_entries_cannot_escape_or_contain_nested_paths() {
        let root = Path::new("/tmp/rustcloud-trash-test");
        assert_eq!(
            trash_entry_path(root, "file.txt.d1700000000"),
            Some(root.join("file.txt.d1700000000"))
        );
        for entry in ["", ".", "..", "../escape", "a/b", "a\\b", "C:/escape"] {
            assert!(trash_entry_path(root, entry).is_none(), "accepted {entry}");
        }
    }

    /// Permanent erase (single entry and emptying the trash bin) must also
    /// delete the versions of the deleted files.
    #[tokio::test]
    async fn permanent_erase_removes_file_versions() {
        use axum::extract::{Path as AxumPath, RawQuery, State};
        use axum::http::{HeaderMap, Method, HeaderValue};
        use std::collections::HashMap;
        use std::sync::{Arc, Mutex};

        let dir = std::env::temp_dir().join(format!(
            "rustcloud-trash-versions-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let root = dir.join("demo");
        std::fs::create_dir_all(&root).unwrap();
        let mut user_roots = HashMap::new();
        user_roots.insert("demo".to_string(), root.clone());
        let mut users = HashMap::new();
        users.insert("demo".to_string(), crate::users::hash_password("test"));
        let db = rusqlite::Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE files(path TEXT PRIMARY KEY, size INTEGER NOT NULL, mtime INTEGER NOT NULL);
             CREATE TABLE dirs(path TEXT PRIMARY KEY, size INTEGER NOT NULL, nfiles INTEGER NOT NULL, maxmtime INTEGER NOT NULL);
             CREATE TABLE favorites(path TEXT PRIMARY KEY, fav INTEGER NOT NULL);
             CREATE TABLE fileids(path TEXT PRIMARY KEY, fid INTEGER NOT NULL);
             CREATE TABLE trashbin(tpath TEXT PRIMARY KEY, orig TEXT NOT NULL, name TEXT NOT NULL, deleted_at INTEGER NOT NULL);",
        )
        .unwrap();
        let state = crate::state::AppState {
            data_dir: dir.clone(),
            public_base_url: None,
            port: 8080,
            max_versions: 20,
            uploads_root: dir.join("uploads"),
            users,
            user_roots,
            login_flow: Arc::new(Mutex::new(HashMap::new())),
            push_tx: tokio::sync::broadcast::channel::<Arc<crate::state::PushPayload>>(16).0,
            db: Arc::new(Mutex::new(db)),
            db_read: Arc::new(Mutex::new(Vec::new())),
            locks: Arc::new(Mutex::new(HashMap::new())),
        };

        // Two trashed files, each with two stored versions.
        let mut entries = Vec::new();
        for name in ["a.txt", "b.txt"] {
            let current = root.join(name);
            std::fs::write(&current, b"content").unwrap();
            let vdir = root.join(crate::versions::VERSIONS_DIR);
            std::fs::create_dir_all(&vdir).unwrap();
            for ts in [100, 101] {
                std::fs::write(vdir.join(format!("{name}.v{ts}")), b"old").unwrap();
            }
            let tpath = move_to_trash(&state, "demo", &current).unwrap();
            entries.push((name.to_string(), tpath));
        }
        let vdir = root.join(crate::versions::VERSIONS_DIR);
        assert_eq!(std::fs::read_dir(&vdir).unwrap().count(), 4);

        let mut headers = HeaderMap::new();
        // Basic auth for demo:test
        headers.insert(
            axum::http::header::AUTHORIZATION,
            HeaderValue::from_static("Basic ZGVtbzp0ZXN0"),
        );

        // 1) Permanent erase of a single entry removes only its versions.
        let (name_a, tpath_a) = &entries[0];
        let entry = tpath_a.file_name().unwrap().to_string_lossy().into_owned();
        let resp = super::handler(
            State(state.clone()),
            Method::DELETE,
            AxumPath(format!("demo/trash/{entry}")),
            headers.clone(),
            RawQuery(None),
            axum::body::Body::empty(),
        )
        .await;
        assert_eq!(resp.status(), axum::http::StatusCode::NO_CONTENT);
        let left: Vec<String> = std::fs::read_dir(&vdir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert!(!left.iter().any(|n| n.starts_with(&format!("{name_a}.v"))), "versions of {name_a} not purged: {left:?}");
        assert!(left.iter().any(|n| n.starts_with("b.txt.v")), "versions of b.txt must be kept: {left:?}");

        // 2) Emptying the whole trash bin removes the remaining versions.
        let resp = super::handler(
            State(state.clone()),
            Method::DELETE,
            AxumPath("demo/trash".to_string()),
            headers,
            RawQuery(None),
            axum::body::Body::empty(),
        )
        .await;
        assert_eq!(resp.status(), axum::http::StatusCode::NO_CONTENT);
        assert_eq!(std::fs::read_dir(&vdir).unwrap().count(), 0, "versions left after empty trash");
        assert_eq!(std::fs::read_dir(trash_root(&state, "demo")).unwrap().count(), 0);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
