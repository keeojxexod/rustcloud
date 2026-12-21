//! Chunked upload: /remote.php/dav/uploads/...
use std::fs;
use std::path::PathBuf;

use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};

use super::{DAV_BASE, parse_destination_path, path_of, resolve_safe};
use crate::state::AppState;
use crate::util::*;
use crate::auth::*;
pub(crate) const UPLOADS_BASE: &str = "/remote.php/dav/uploads";

/// Parses /remote.php/dav/uploads/<user>/<id>[/<chunk>] -> (user, Path).

pub(crate) fn uploads_user_and_path(state: &AppState, uri: &Uri) -> Result<Option<(String, PathBuf)>, ()> {
    let rest = path_of(uri);
    let rel = match rest.strip_prefix(UPLOADS_BASE) {
        Some(r) if r.starts_with('/') => &r[1..],
        _ => return Ok(None),
    };
    let (user, sub) = rel.split_once('/').unwrap_or((rel, ""));
    let user = user.trim();
    if user.is_empty() {
        return Ok(None);
    }
    if !state.user_roots.contains_key(user) {
        return Ok(None);
    }
    let sub_parts: Vec<&str> = sub.split('/').filter(|s| !s.is_empty()).collect();
    let mut parts = vec![user];
    parts.extend(sub_parts);
    let target = crate::security::safe_join(&state.uploads_root, &parts.join("/"))
        .ok_or(())?;
    Ok(Some((user.to_string(), target)))
}

/// Parses Destination (absolute URL or path) into a path inside the file storage.

pub(crate) fn resolve_destination_file(
    state: &AppState,
    dest: &str,
    auth_user: &str,
) -> Option<(PathBuf, Option<crate::shares::Share>)> {
    let path = parse_destination_path(dest);
    let rel = path.strip_prefix(DAV_BASE)?;
    let rel = rel.strip_prefix('/')?;
    let (user, sub) = rel.split_once('/').unwrap_or((rel, ""));
    if user != auth_user {
        return None;
    }
    let sub_parts: Vec<&str> = sub.split('/').filter(|s| !s.is_empty()).collect();
    let own = resolve_safe(state, &state.user_root(user), &sub_parts);

    // An existing own item takes precedence over a same-named share mount.
    if own.as_ref().is_some_and(|path| path.exists()) {
        let dest = own?;
        if !crate::security::authorize_user_path(state, auth_user, &dest) {
            return None;
        }
        return Some((dest, None));
    }

    // A missing own path may be an incoming share mounted at the recipient's
    // root. Return the physical owner path so the chunks are not written into
    // the recipient's own directory.
    if let Some((share, _, physical)) = crate::dav::resolve_shared(state, auth_user, &path) {
        return Some((physical, Some(share)));
    }

    let dest = own?;
    if !crate::security::authorize_user_path(state, auth_user, &dest) {
        return None;
    }
    Some((dest, None))
}

pub(crate) async fn uploads_handler(
    State(state): State<AppState>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: axum::body::Body,
) -> Response {
    let Some(auth_user) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    let (upload_user, target) = match uploads_user_and_path(&state, &uri) {
        Ok(Some(ut)) => ut,
        _ => return StatusCode::BAD_REQUEST.into_response(),
    };
    if upload_user != auth_user {
        return StatusCode::FORBIDDEN.into_response();
    }
    let m = method.as_str();
    // Chunk PUT bodies remain streams; other methods do not need to consume them.
    let mut request_body = Some(body);

    if m == "OPTIONS" {
        let mut resp = StatusCode::OK.into_response();
        resp.headers_mut().insert("DAV", HeaderValue::from_static("1, 3"));
        return resp;
    }

    // PROPFIND: listing of already uploaded chunks (for resuming). We return
    // each chunk's size; the client sorts chunk names itself.
    if m == "PROPFIND" {
        if !target.exists() {
            return StatusCode::NOT_FOUND.into_response();
        }
        let depth = headers.get("Depth").and_then(|v| v.to_str().ok()).unwrap_or("0");
        let mut responses = String::new();
        let mut entries = vec![target.clone()];
        if target.is_dir() && depth != "0" {
            let mut children: Vec<PathBuf> = fs::read_dir(&target)
                .map(|rd| rd.filter_map(|e| e.ok()).map(|e| e.path()).collect())
                .unwrap_or_default();
            children.sort();
            entries.extend(children);
        }
        for entry in entries {
            let rel = entry.strip_prefix(&state.uploads_root).map(|p| p.to_string_lossy().replace('\\', "/")).unwrap_or_default();
            let href = if rel.is_empty() { format!("{UPLOADS_BASE}/{auth_user}") } else { format!("{UPLOADS_BASE}/{rel}") };
            let is_dir = entry.is_dir();
            let (len, rtype) = if is_dir {
                (0, "<d:resourcetype><d:collection/></d:resourcetype>")
            } else {
                (fs::metadata(&entry).map(|md| md.len()).unwrap_or(0), "<d:resourcetype/>")
            };
            responses.push_str(&format!(
                "<d:response><d:href>{href}</d:href><d:propstat><d:prop>\
                 {rtype}<d:getcontentlength>{len}</d:getcontentlength>\
                 <d:getetag>{}</d:getetag></d:prop>\
                 <d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>",
                etag_of(&entry)
            ));
        }
        let xml = format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\
             <d:multistatus xmlns:d=\"DAV:\" xmlns:oc=\"http://owncloud.org/ns\">{responses}</d:multistatus>"
        );
        let mut resp = (StatusCode::MULTI_STATUS, xml).into_response();
        resp.headers_mut().insert("Content-Type", HeaderValue::from_static("application/xml; charset=utf-8"));
        return resp;
    }

    if m == "MKCOL" {
        if target.exists() {
            return StatusCode::METHOD_NOT_ALLOWED.into_response();
        }
        return match fs::create_dir_all(&target) {
            Ok(_) => StatusCode::CREATED.into_response(),
            Err(_) => StatusCode::CONFLICT.into_response(),
        };
    }

    if m == "PUT" {
        // PUT of a chunk: <id>/<chunk number>.
        if !target.parent().map(|p| p.is_dir()).unwrap_or(false) {
            return StatusCode::CONFLICT.into_response();
        }
        return match crate::streaming::store_body(
            request_body.take().expect("chunk PUT body"),
            &target,
        )
        .await
        {
            Ok(_) => StatusCode::CREATED.into_response(),
            Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
        };
    }

    if m == "DELETE" {
        if !target.exists() {
            return StatusCode::NOT_FOUND.into_response();
        }
        return match remove_recursive(&target) {
            Ok(_) => StatusCode::NO_CONTENT.into_response(),
            Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
        };
    }

    if m == "MOVE" {
        // MOVE <id>/.file (or the <id> folder itself) with Destination: join the chunks.
        let folder = if target.is_dir() { target.clone() } else { target.parent().map(|p| p.to_path_buf()).unwrap_or(target.clone()) };
        if !folder.is_dir() {
            return StatusCode::CONFLICT.into_response();
        }
        let destination = headers
            .get("Destination")
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default();
        let Some((dest, share)) = resolve_destination_file(&state, destination, &auth_user) else {
            return StatusCode::BAD_REQUEST.into_response();
        };
        // Share permissions apply to the chunked upload too. Use PUT semantics:
        // overwriting needs update(2), creating needs create(4).
        if let Some(share) = share {
            let rel = dest
                .strip_prefix(state.user_root(&share.uid_initiator))
                .map(|p| p.to_string_lossy().replace('\\', "/"))
                .unwrap_or_default();
            let required = crate::shares::required_mask("PUT", dest.exists());
            if crate::shares::effective_perms(&state, &auth_user, &rel) & required == 0 {
                return StatusCode::FORBIDDEN.into_response();
            }
        }
        // Assemble chunks alphabetically by name (the client sends them zero-padded).
        let mut chunks: Vec<PathBuf> = fs::read_dir(&folder)
            .map(|rd| {
                rd.filter_map(|e| e.ok())
                    .map(|e| e.path())
                    .filter(|p| p.is_file())
                    .collect()
            })
            .unwrap_or_default();
        chunks.sort();
        if let Some(parent) = dest.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if crate::streaming::assemble_files(&chunks, &dest).await.is_err() {
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        }
        // The final file must be visible to the security index immediately;
        // the filesystem watcher may lag behind the MOVE response.
        crate::index::update_file(&state, &dest);
        crate::web::warm_preview(&state, &dest);
        // X-OC-MTime during assembly: the client sends it in MOVE (modtime of the final file).
        if let Some(v) = headers.get("X-OC-MTime").and_then(|v| v.to_str().ok()) {
            if let Ok(secs) = v.parse::<u64>() {
                if set_mtime(&dest, secs).is_ok() {
                    let mut resp = StatusCode::CREATED.into_response();
                    resp.headers_mut().insert("X-OC-MTime", HeaderValue::from_static("accepted"));
                    let _ = remove_recursive(&folder);
                    return resp;
                }
            }
        }
        let _ = remove_recursive(&folder);
        return StatusCode::CREATED.into_response();
    }

    StatusCode::OK.into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::Arc;

    #[test]
    fn chunked_destination_cannot_escape_authenticated_user() {
        let dir = std::env::temp_dir().join(format!(
            "rustcloud-upload-security-{}",
            rand::random::<u64>()
        ));
        let _ = fs::remove_dir_all(&dir);
        let alice = dir.join("alice-root");
        let bob = dir.join("bob-root");
        fs::create_dir_all(&alice).unwrap();
        fs::create_dir_all(&bob).unwrap();
        let file = alice.join("file.txt");
        fs::write(&file, b"alice").unwrap();
        let mut user_roots = HashMap::new();
        user_roots.insert("alice".to_string(), alice);
        user_roots.insert("bob".to_string(), bob);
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

        assert!(resolve_destination_file(
            &state,
            "/remote.php/dav/files/alice/file.txt",
            "bob"
        )
        .is_none());
        let (destination, share) = resolve_destination_file(
            &state,
            "/remote.php/dav/files/alice/file.txt",
            "alice",
        )
        .unwrap();
        assert_eq!(destination, file);
        assert!(share.is_none());
        let _ = fs::remove_dir_all(&dir);
    }
}
