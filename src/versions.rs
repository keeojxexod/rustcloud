//! File versions (analogous to files_versions): when a file is overwritten/deleted, its
//! previous content is saved to the hidden folder <root>/.rc-versions/
//! with a mirrored path structure and the suffix .v<timestamp> (as in NC:
//! files_versions/<rel>.v<mtime>). Access via DAV:
//!   PROPFIND /remote.php/dav/versions/<user>/versions/<fileid>/  — list
//!   GET/HEAD /remote.php/dav/versions/<user>/versions/<fileid>/<ts>
//!   DELETE   /remote.php/dav/versions/<user>/versions/<fileid>/<ts>
//!   MOVE     .../versions/<fileid>/<ts> -> .../restore/target   — restore
use std::fs;
use std::path::{Path, PathBuf};

use axum::extract::{Path as AxumPath, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};

use crate::index::path_str;
use crate::state::AppState;
use crate::util::*;

pub(crate) const VERSIONS_DIR: &str = ".rustcloud/versions";
pub(crate) const OLD_VERSIONS_DIR: &str = ".rc-versions";

/// One-time migration of the old versions directory .rc-versions -> .rustcloud/versions.
pub(crate) fn migrate_old_versions(state: &AppState) {
    for root in state.all_roots() {
        let old = root.join(OLD_VERSIONS_DIR);
        if !old.exists() {
            continue;
        }
        let new = root.join(VERSIONS_DIR);
        if !new.exists() {
            let _ = fs::create_dir_all(new.parent().unwrap_or(&new));
            if fs::rename(&old, &new).is_ok() {
                let _ = fs::remove_dir(&old);
            }
        }
    }
}

fn versions_root(state: &AppState, user: &str) -> PathBuf {
    state.user_root(user).join(VERSIONS_DIR)
}

/// Version file path for the given file: <root>/.rc-versions/<rel>.v<ts>.
fn version_file(state: &AppState, user: &str, current: &Path, ts: u64) -> PathBuf {
    let root = state.user_root(user);
    let rel = current.strip_prefix(&root).unwrap_or(current);
    versions_root(state, user).join(format!("{}.v{}", rel.display(), ts))
}

/// Save the file's current content as a version (before overwrite/deletion).
pub(crate) fn save(state: &AppState, user: &str, current: &Path) {
    save_impl(state, user, current, true);
}

fn save_impl(state: &AppState, user: &str, current: &Path, prune_old: bool) {
    let Ok(md) = fs::metadata(current) else { return };
    if md.is_dir() {
        return;
    }
    let ts = md
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    if ts == 0 {
        return;
    }
    let mut ts = ts;
    let mut dst = version_file(state, user, current, ts);
    // The mtime is the public version identifier. If two writes happen in the
    // same second (or a restore reused an old mtime), keep both versions by
    // advancing the identifier instead of silently dropping the new one.
    while dst.exists() {
        let Some(next) = ts.checked_add(1) else { return };
        ts = next;
        dst = version_file(state, user, current, ts);
    }
    if let Some(parent) = dst.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if fs::copy(current, &dst).is_ok() && prune_old {
        prune(state, user, current);
    }
}

/// Keep only the last `max_versions` of the file. 0 means keep all versions.
fn prune(state: &AppState, user: &str, current: &Path) {
    let max = state.max_versions;
    if max == 0 {
        return;
    }
    let mut vers: Vec<(u64, PathBuf)> = list_versions(state, user, current)
        .into_iter()
        .map(|(ts, _size, p)| (ts, p))
        .collect();
    if vers.len() <= max {
        return;
    }
    vers.sort_by_key(|(ts, _)| *ts);
    let extra = vers.len() - max;
    for (_, p) in vers.into_iter().take(extra) {
        let _ = fs::remove_file(p);
    }
}

/// List of (ts, size, path) versions of a file, ascending by ts.
fn list_versions(state: &AppState, user: &str, current: &Path) -> Vec<(u64, u64, PathBuf)> {
    let root = state.user_root(user);
    let rel = match current.strip_prefix(&root) {
        Ok(r) => r,
        Err(_) => return vec![],
    };
    let dir = versions_root(state, user).join(rel.parent().unwrap_or(Path::new("")));
    let prefix = format!("{}.v", rel.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
    let mut out = Vec::new();
    if let Ok(rd) = fs::read_dir(&dir) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if let Some(ts) = name.strip_prefix(&prefix) {
                if !ts.is_empty() && ts.chars().all(|c| c.is_ascii_digit()) {
                    if let Ok(md) = e.metadata() {
                        if md.is_file() {
                            out.push((ts.parse::<u64>().unwrap_or(0), md.len(), e.path()));
                        }
                    }
                }
            }
        }
    }
    out.sort_by_key(|(ts, _, _)| *ts);
    out
}

/// Move a version directory tree without scanning unrelated files.
fn move_version_tree(source: &Path, destination: &Path) {
    if source == destination || destination.starts_with(source) {
        return;
    }
    let Ok(rd) = fs::read_dir(source) else { return };
    for entry in rd.flatten() {
        let src = entry.path();
        let dst = destination.join(entry.file_name());
        if src.is_dir() {
            move_version_tree(&src, &dst);
        } else {
            if let Some(parent) = dst.parent() {
                let _ = fs::create_dir_all(parent);
            }
            let _ = fs::rename(src, dst);
        }
    }
}

/// On MOVE/rename, move the versions of a file or a folder subtree.
pub(crate) fn move_versions(state: &AppState, user: &str, from: &Path, to: &Path) {
    let root = state.user_root(user);
    let (rel_from, rel_to) = match (from.strip_prefix(&root), to.strip_prefix(&root)) {
        (Ok(a), Ok(b)) => (path_str(a), path_str(b)),
        _ => return,
    };
    let vroot = versions_root(state, user);
    let from_name = from.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let to_name = to.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();

    // A file has versions only beside its mirrored path. Reading that one
    // directory avoids scanning the whole versions tree for every MOVE.
    for (_, _, vp) in list_versions(state, user, from) {
        let fname = vp.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let Some(suffix) = fname.strip_prefix(&from_name) else { continue };
        // Keep the ".v<timestamp>" suffix when renaming the version.
        let dst = vroot.join(&rel_to).with_file_name(format!("{}{}", to_name, suffix));
        if let Some(parent) = dst.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let _ = fs::rename(vp, dst);
    }

    // A folder can have versions for any descendant. Only its mirrored
    // subtree needs to be walked, not every other file in the user's versions.
    if to.is_dir() {
        move_version_tree(&vroot.join(&rel_from), &vroot.join(&rel_to));
    }
}

/// Delete all versions of a file (on permanent erase from the trash bin).
pub(crate) fn purge(state: &AppState, user: &str, current: &Path) {
    for (_, _, p) in list_versions(state, user, current) {
        let _ = fs::remove_file(p);
    }
}

fn path_by_fileid(state: &AppState, fid: u64) -> Option<PathBuf> {
    let conn = state.db.lock().unwrap();
    conn.query_row(
        "SELECT path FROM fileids WHERE fid = ?1",
        [fid as i64],
        |r| r.get::<_, String>(0),
    )
    .ok()
    .map(PathBuf::from)
}

/// A file ID is a capability only inside the authenticated user's namespace.
/// Keep versions of deleted files accessible to their owner, but never resolve
/// another user's ID through the versions endpoint.
fn authorized_path_by_fileid(state: &AppState, user: &str, fid: u64) -> Option<PathBuf> {
    let path = path_by_fileid(state, fid)?;
    if crate::security::authorize_user_path(state, user, &path) {
        return Some(path);
    }
    let via_share = crate::shares::shares_for_user(state, user)
        .into_iter()
        .any(|s| {
            crate::shares::share_fs_path(state, &s, None)
                .map(|base| path.starts_with(base))
                .unwrap_or(false)
        });
    if via_share && path.exists() {
        Some(path)
    } else {
        None
    }
}

fn valid_restore_destination(raw: &str, user: &str) -> bool {
    if raw.is_empty() {
        return false;
    }
    let path = crate::dav::parse_destination_path(raw);
    let prefix = format!("/remote.php/dav/versions/{user}/restore/");
    let Some(target) = path.strip_prefix(&prefix) else {
        return false;
    };
    !target.is_empty()
        && !target.contains(['?', '#'])
        && crate::security::normalize_client_path(target).is_some()
}

fn multistatus(responses: String) -> Response {
    let body = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\
         <d:multistatus xmlns:d=\"DAV:\" xmlns:oc=\"http://owncloud.org/ns\" xmlns:nc=\"http://nextcloud.org/ns\">{responses}</d:multistatus>"
    );
    let mut resp = (StatusCode::MULTI_STATUS, body).into_response();
    resp.headers_mut()
        .insert("Content-Type", HeaderValue::from_static("application/xml; charset=utf-8"));
    resp
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn href_escape(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'.' | b'-' | b'_' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn entry_xml(href: &str, ts: u64, size: u64, mime: &str, etag: &str, is_current: bool) -> String {
    let lm = httpdate::fmt_http_date(std::time::UNIX_EPOCH + std::time::Duration::from_secs(ts));
    format!(
        "<d:response><d:href>{}</d:href><d:propstat><d:prop>\
         <d:getlastmodified>{lm}</d:getlastmodified><d:resourcetype/>\
         <d:getcontentlength>{size}</d:getcontentlength>\
         <d:getcontenttype>{}</d:getcontenttype>\
         <d:getetag>\"{}\"</d:getetag><oc:is-current>{}</oc:is-current></d:prop>\
         <d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>",
        xml_escape(&href_escape(href)),
        xml_escape(mime),
        xml_escape(etag),
        if is_current { 1 } else { 0 },
    )
}

/// Handler for /remote.php/dav/versions/{*rest}.
pub(crate) async fn handler(
    State(state): State<AppState>,
    method: Method,
    AxumPath(rest): AxumPath<String>,
    headers: HeaderMap,
    _body: axum::body::Body,
) -> Response {
    let Some(user) = crate::auth::check_basic_auth(&headers, &state) else {
        return crate::auth::unauthorized();
    };
    let parts: Vec<String> = rest.split('/').filter(|s| !s.is_empty()).map(url_decode).collect();
    let mut segs: Vec<&str> = parts.iter().map(|s| s.as_str()).collect();
    // Tolerate URLs like //remote.php/dav/versions/... (the double slash
    // gives {*rest} a leading '/'): strip the remote.php/dav prefix.
    if segs.first() == Some(&"remote.php") {
        let n = if segs.get(1).copied() == Some("dav") { 2 } else { 1 };
        segs.drain(..n);
    }
    let m = method.as_str();
    let uroot = state.user_root(&user);
    let owner_for = |p: &Path| -> String {
        state
            .user_roots
            .iter()
            .find(|(_, r)| p.starts_with(r.as_path()))
            .map(|(u, _)| u.clone())
            .unwrap_or_else(|| user.clone())
    };

    // Shapes: [user, "versions", fid] | [user, "versions", fid, ts]
    //         | [user, "restore", ...] (a MOVE target — respond 200).
    match (m, segs.as_slice()) {
        (_, [u, "restore", ..]) if *u == user => {
            // The restore target is not an independently executable endpoint.
            // The actual operation is performed by the version source MOVE.
            StatusCode::BAD_REQUEST.into_response()
        },
        ("PROPFIND", [u, "versions", fid]) if *u == user => {
            let Some(path) = authorized_path_by_fileid(&state, &user, fid.parse().unwrap_or(0)) else {
                return StatusCode::NOT_FOUND.into_response();
            };
            let owner = owner_for(&path);
            let mut responses = format!(
                "<d:response><d:href>/remote.php/dav/versions/{user}/versions/{fid}/</d:href>\
                 <d:propstat><d:prop><d:resourcetype><d:collection/></d:resourcetype>\
                 </d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>"
            );
            let depth = headers.get("Depth").and_then(|v| v.to_str().ok()).unwrap_or("0");
            if depth != "0" {
                // Current version (as in NC: revisionId = current mtime).
                if let Ok(md) = fs::metadata(&path) {
                    let ts = md
                        .modified()
                        .ok()
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|d| d.as_secs())
                        .unwrap_or(0);
                    let fname = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    let mime = guess_mime(&fname);
                    responses.push_str(&entry_xml(
                        &format!("/remote.php/dav/versions/{user}/versions/{fid}/{ts}"),
                        ts,
                        md.len(),
                        mime,
                        &etag_of(&path),
                        true,
                    ));
                }
                for (ts, size, _p) in list_versions(&state, &owner, &path) {
                    let fname = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    let mime = guess_mime(&fname);
                    responses.push_str(&entry_xml(
                        &format!("/remote.php/dav/versions/{user}/versions/{fid}/{ts}"),
                        ts,
                        size,
                        mime,
                        &format!("{ts:x}"),
                        false,
                    ));
                }
            }
            multistatus(responses)
        }
        ("GET" | "HEAD", [u, "versions", fid, ts]) if *u == user => {
            let Some(path) = authorized_path_by_fileid(&state, &user, fid.parse().unwrap_or(0)) else {
                return StatusCode::NOT_FOUND.into_response();
            };
            let owner = owner_for(&path);
            // Current version: ts matches the current mtime -> serve the file itself.
            let cur_ts = fs::metadata(&path)
                .ok()
                .and_then(|md| md.modified().ok())
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let vpath = if ts.parse::<u64>().unwrap_or(0) == cur_ts {
                path.clone()
            } else {
                version_file(&state, &owner, &path, ts.parse().unwrap_or(0))
            };
            let fname = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let mime = guess_mime(&fname);
            let length = match fs::metadata(&vpath) {
                Ok(metadata) => metadata.len(),
                Err(_) => return StatusCode::NOT_FOUND.into_response(),
            };
            let mut resp = if m == "HEAD" {
                Response::new(axum::body::Body::empty())
            } else {
                let file = match tokio::fs::File::open(&vpath).await {
                    Ok(file) => file,
                    Err(_) => return StatusCode::NOT_FOUND.into_response(),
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
        ("DELETE", [u, "versions", fid, ts]) if *u == user => {
            let Some(path) = authorized_path_by_fileid(&state, &user, fid.parse().unwrap_or(0)) else {
                return StatusCode::NOT_FOUND.into_response();
            };
            let vpath = version_file(&state, &user, &path, ts.parse().unwrap_or(0));
            if vpath.exists() {
                let _ = fs::remove_file(&vpath);
                StatusCode::NO_CONTENT.into_response()
            } else {
                StatusCode::NOT_FOUND.into_response()
            }
        }
        ("MOVE", [u, "versions", fid, ts]) if *u == user => {
            // Restore: Destination = /remote.php/dav/versions/<user>/restore/target.
            let destination = headers
                .get("Destination")
                .and_then(|value| value.to_str().ok())
                .unwrap_or_default();
            if !valid_restore_destination(destination, &user) {
                return StatusCode::BAD_REQUEST.into_response();
            }
            let Some(path) = authorized_path_by_fileid(&state, &user, fid.parse().unwrap_or(0)) else {
                return StatusCode::NOT_FOUND.into_response();
            };
            if !path.is_file() {
                return StatusCode::NOT_FOUND.into_response();
            }
            let vpath = version_file(&state, &user, &path, ts.parse().unwrap_or(0));
            if !vpath.exists() {
                return StatusCode::NOT_FOUND.into_response();
            }
            // Preserve the current content as a new version without pruning
            // any existing history during the restore operation.
            save_impl(&state, &user, &path, false);
            match fs::copy(&vpath, &path) {
                Ok(_) => {
                    // fs::copy on Windows preserves the source mtime. That can
                    // make the current entry and the restored version have the
                    // same public timestamp, so give the current file a fresh,
                    // unused identifier while retaining the restored version.
                    let now = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .ok()
                        .map(|d| d.as_secs())
                        .unwrap_or(0);
                    let versions = list_versions(&state, &user, &path);
                    let after_latest = versions
                        .iter()
                        .map(|(version_ts, _, _)| version_ts.saturating_add(1))
                        .max()
                        .unwrap_or(now);
                    let mut current_ts = now.max(after_latest);
                    while versions.iter().any(|(version_ts, _, _)| *version_ts == current_ts) {
                        let Some(next) = current_ts.checked_add(1) else {
                            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
                        };
                        current_ts = next;
                    }
                    if set_mtime(&path, current_ts).is_err() {
                        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
                    }
                    crate::index::update_file(&state, &path);
                    crate::activity::log(
                        &state, &user, "file_restored_version",
                        &format!("You restored {} to an earlier version",
                                 path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()),
                        &path, file_id_of(&state, &path),
                    );
                    StatusCode::NO_CONTENT.into_response()
                }
                Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
            }
        }
        ("PROPFIND", [u]) if *u == user => multistatus(format!(
            "<d:response><d:href>/remote.php/dav/versions/{user}/</d:href>\
             <d:propstat><d:prop><d:resourcetype><d:collection/></d:resourcetype>\
             </d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>"
        )),
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::{move_versions, prune, save, save_impl, valid_restore_destination, VERSIONS_DIR};
    use crate::state::AppState;
    use std::collections::HashMap;
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};

    fn test_state(tag: &str, max_versions: usize) -> (AppState, PathBuf) {
        let dir = std::env::temp_dir().join(format!(
            "rustcloud-versions-test-{tag}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let root = dir.join("demo");
        std::fs::create_dir_all(&root).unwrap();
        let mut user_roots = HashMap::new();
        user_roots.insert("demo".to_string(), root);
        let state = AppState {
            data_dir: dir.clone(),
            public_base_url: None,
            port: 8080,
            max_versions,
            uploads_root: dir.join("uploads"),
            users: HashMap::new(),
            user_roots,
            login_flow: Arc::new(Mutex::new(HashMap::new())),
            push_tx: tokio::sync::broadcast::channel::<Arc<crate::state::PushPayload>>(16).0,
            db: Arc::new(Mutex::new(rusqlite::Connection::open_in_memory().unwrap())),
            db_read: Arc::new(Mutex::new(Vec::new())),
            locks: Arc::new(Mutex::new(HashMap::new())),
        };
        (state, dir)
    }

    /// Creates a current file and `count` versions with ascending timestamps.
    fn make_versions(state: &AppState, count: u64) -> PathBuf {
        let root = state.user_root("demo");
        let current = root.join("file.txt");
        std::fs::write(&current, b"current").unwrap();
        let vdir = root.join(VERSIONS_DIR);
        std::fs::create_dir_all(&vdir).unwrap();
        for i in 0..count {
            std::fs::write(vdir.join(format!("file.txt.v{}", 100 + i)), b"old").unwrap();
        }
        current
    }

    fn remaining(state: &AppState, current: &std::path::Path) -> Vec<u64> {
        let mut out: Vec<u64> = super::list_versions(state, "demo", current)
            .into_iter()
            .map(|(ts, _, _)| ts)
            .collect();
        out.sort_unstable();
        out
    }

    #[test]
    fn prune_keeps_newest_versions_and_evicts_oldest() {
        let (state, dir) = test_state("prune", 3);
        let current = make_versions(&state, 5);
        prune(&state, "demo", &current);
        assert_eq!(remaining(&state, &current), vec![102, 103, 104]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn prune_zero_keeps_all_versions() {
        let (state, dir) = test_state("unlimited", 0);
        let current = make_versions(&state, 25);
        prune(&state, "demo", &current);
        assert_eq!(remaining(&state, &current).len(), 25);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn prune_default_limit_is_twenty() {
        let (state, dir) = test_state("default", crate::config::DEFAULT_MAX_VERSIONS);
        let current = make_versions(&state, 25);
        prune(&state, "demo", &current);
        let left = remaining(&state, &current);
        assert_eq!(left.len(), 20);
        assert_eq!(left[0], 105); // versions 100..104 were evicted
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn move_versions_only_moves_the_target_file_or_folder_tree() {
        let (state, dir) = test_state("move-targeted", 0);
        let root = state.user_root("demo");
        let vroot = root.join(VERSIONS_DIR);
        let from = root.join("old/file.txt");
        let to = root.join("new/file.txt");
        std::fs::create_dir_all(from.parent().unwrap()).unwrap();
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::write(&from, b"current").unwrap();
        std::fs::create_dir_all(vroot.join("old")).unwrap();
        std::fs::write(vroot.join("old/file.txt.v100"), b"old").unwrap();
        std::fs::write(vroot.join("old/sibling.txt.v100"), b"sibling").unwrap();

        move_versions(&state, "demo", &from, &to);

        assert!(!vroot.join("old/file.txt.v100").exists());
        assert!(vroot.join("new/file.txt.v100").exists());
        assert!(vroot.join("old/sibling.txt.v100").exists());

        let folder_from = root.join("old-folder");
        let folder_to = root.join("new-folder");
        std::fs::create_dir_all(&folder_to).unwrap();
        std::fs::create_dir_all(vroot.join("old-folder/sub")).unwrap();
        std::fs::create_dir_all(vroot.join("unrelated")).unwrap();
        std::fs::write(vroot.join("old-folder/sub/file.txt.v101"), b"nested").unwrap();
        std::fs::write(vroot.join("old-folder/other.txt.v102"), b"other").unwrap();
        std::fs::write(vroot.join("unrelated/file.txt.v103"), b"unrelated").unwrap();

        move_versions(&state, "demo", &folder_from, &folder_to);

        assert!(vroot.join("new-folder/sub/file.txt.v101").exists());
        assert!(vroot.join("new-folder/other.txt.v102").exists());
        assert!(vroot.join("unrelated/file.txt.v103").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn config_max_versions_defaults_and_accepts_zero() {
        let base = r#"{"host":"127.0.0.1","port":8080,"storage_root":"files"}"#;
        let cfg: crate::config::Config = serde_json::from_str(base).unwrap();
        assert_eq!(cfg.max_versions, 20);
        let cfg: crate::config::Config =
            serde_json::from_str(r#"{"host":"h","port":1,"storage_root":"f","max_versions":0}"#)
                .unwrap();
        assert_eq!(cfg.max_versions, 0);
        let cfg: crate::config::Config =
            serde_json::from_str(r#"{"host":"h","port":1,"storage_root":"f","max_versions":5}"#)
                .unwrap();
        assert_eq!(cfg.max_versions, 5);
    }

    #[test]
    fn save_keeps_same_second_writes_as_distinct_versions() {
        let (state, dir) = test_state("save-collision", 0);
        let current = state.user_root("demo").join("file.txt");
        std::fs::write(&current, b"one").unwrap();
        crate::util::set_mtime(&current, 100).unwrap();
        save(&state, "demo", &current);
        std::fs::write(&current, b"two").unwrap();
        crate::util::set_mtime(&current, 100).unwrap();
        save(&state, "demo", &current);
        assert_eq!(remaining(&state, &current), vec![100, 101]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn restore_save_does_not_prune_existing_versions() {
        let (state, dir) = test_state("restore-preserve", 1);
        let current = state.user_root("demo").join("file.txt");
        std::fs::write(&current, b"one").unwrap();
        crate::util::set_mtime(&current, 100).unwrap();
        save_impl(&state, "demo", &current, false);
        std::fs::write(&current, b"two").unwrap();
        crate::util::set_mtime(&current, 101).unwrap();
        save_impl(&state, "demo", &current, false);
        assert_eq!(remaining(&state, &current), vec![100, 101]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn restore_destination_must_stay_in_owner_restore_namespace() {
        assert!(valid_restore_destination(
            "/remote.php/dav/versions/test/restore/target",
            "test"
        ));
        assert!(valid_restore_destination(
            "https://cloud.example/remote.php/dav/versions/test/restore/nested/target",
            "test"
        ));
        for destination in [
            "",
            "/remote.php/dav/versions/test/restore/../secret",
            "/remote.php/dav/versions/test/restore/%2e%2e%2fsecret",
            "/remote.php/dav/versions/other/restore/target",
            "/remote.php/dav/files/test/restore/target",
            "/remote.php/dav/versions/test/restore/C:/secret",
        ] {
            assert!(!valid_restore_destination(destination, "test"), "accepted {destination}");
        }
    }
}
