//! Chunked upload: /remote.php/dav/uploads/...
use std::fs;
use std::path::PathBuf;

use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};

use super::{DAV_BASE, parse_destination_path, path_of, resolve_safe, resolve_shared};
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
    let sub_parts: Vec<&str> = sub.split('/').filter(|s| !s.is_empty()).collect();
    let mut parts = vec![user];
    parts.extend(sub_parts);
    // Traversal check: lexical (canonicalization impossible — paths don't exist yet).
    let mut target = state.uploads_root.clone();
    for p in &parts {
        if *p == ".." || p.contains('\\') || p.contains(':') {
            return Err(());
        }
        target.push(p);
    }
    Ok(Some((user.to_string(), target)))
}

/// Parses Destination (absolute URL or path) into a path inside the file storage.

pub(crate) fn resolve_destination_file(state: &AppState, dest: &str) -> Option<PathBuf> {
    let path = parse_destination_path(dest);
    let rel = path.strip_prefix(DAV_BASE)?;
    let rel = rel.strip_prefix('/')?;
    let (user, sub) = rel.split_once('/').unwrap_or((rel, ""));
    let sub_parts: Vec<&str> = sub.split('/').filter(|s| !s.is_empty()).collect();
    resolve_safe(state, &state.user_root(user), &sub_parts)
}

pub(crate) async fn uploads_handler(
    State(state): State<AppState>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let Some(_user) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    let (_user, target) = match uploads_user_and_path(&state, &uri) {
        Ok(Some(ut)) => ut,
        _ => return StatusCode::BAD_REQUEST.into_response(),
    };
    let m = method.as_str();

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
            let href = if rel.is_empty() { format!("{UPLOADS_BASE}/{_user}") } else { format!("{UPLOADS_BASE}/{rel}") };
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
        return match fs::write(&target, &body) {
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
        let Some(dest) = headers
            .get("Destination")
            .and_then(|v| v.to_str().ok())
            .and_then(|d| resolve_destination_file(&state, d))
        else {
            return StatusCode::BAD_REQUEST.into_response();
        };
        // Share permissions apply to the chunked upload too: the final MOVE
        // into a read-only share (no update/create bit) is rejected with 403.
        {
            let dest_dav_path = parse_destination_path(
                headers.get("Destination").and_then(|v| v.to_str().ok()).unwrap_or_default(),
            );
            if let Some((share, _, phys)) = crate::dav::resolve_shared(&state, &_user, &dest_dav_path) {
                // Effective permissions for the exact destination path (a
                // nested share may grant the write).
                let rel = phys
                    .strip_prefix(state.user_root(&share.uid_initiator))
                    .map(|p| p.to_string_lossy().replace('\\', "/"))
                    .unwrap_or_default();
                if crate::shares::effective_perms(&state, &_user, &rel) & 4 == 0 {
                    return StatusCode::FORBIDDEN.into_response();
                }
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
        let mut out = match fs::File::create(&dest) {
            Ok(f) => f,
            Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
        };
        use std::io::Write;
        let mut ok = true;
        for c in &chunks {
            match fs::read(c) {
                Ok(data) => {
                    if out.write_all(&data).is_err() {
                        ok = false;
                        break;
                    }
                }
                Err(_) => {
                    ok = false;
                    break;
                }
            }
        }
        drop(out);
        if !ok {
            let _ = fs::remove_file(&dest);
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        }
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
