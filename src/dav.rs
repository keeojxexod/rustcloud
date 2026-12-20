//! WebDAV: /remote.php/dav/files/...
use std::fs;
use std::path::{Path, PathBuf};

use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};

pub mod uploads;

use crate::state::AppState;
use crate::util::*;
use crate::auth::*;
use crate::index::*;
pub(crate) const DAV_BASE: &str = "/remote.php/dav/files";

/// HEAD/GET /remote.php/dav — availability probe for the Android client.
pub(crate) async fn dav_root() -> Response {
    // OPTIONS is available without auth — that's how the Android client checks DAV.
    (
        StatusCode::OK,
        [
            ("DAV", "1, 3, extended-mkcol, access-control, nc-paginate, 2"),
            ("Allow", "OPTIONS, GET, HEAD, DELETE, PROPFIND, PUT, PROPPATCH, COPY, MOVE, REPORT, SEARCH, LOCK, UNLOCK"),
            ("MS-Author-Via", "DAV"),
            ("DASL", "<DAV:basicsearch>"),
        ],
    ).into_response()
}

/// SEARCH/REPORT on /remote.php/dav (without the user in the path) — the way
/// the client requests favorites (DASL basicsearch on oc:favorite).
pub(crate) async fn dav_favorites_root(
    State(state): State<AppState>,
    method: Method,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if method == Method::OPTIONS {
        return dav_root().await;
    }
    let user = match check_basic_auth(&headers, &state) {
        Some(u) => u,
        None => return unauthorized(),
    };
    let m = method.as_str();
    if (m == "SEARCH" || m == "REPORT") && String::from_utf8_lossy(&body).contains("favorite") {
        let prefix = path_str(&state.user_root(&user));
        let favs: Vec<std::path::PathBuf> = {
            let conn = state.db.lock().unwrap();
            let mut stmt = match conn.prepare("SELECT path FROM favorites WHERE path LIKE ?1 || '%'") {
                Ok(s) => s,
                Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
            };
            stmt.query_map([prefix], |r| r.get::<_, String>(0))
                .ok()
                .map(|rows| rows.filter_map(|r| r.ok()).map(std::path::PathBuf::from).collect())
                .unwrap_or_default()
        };
        let entries: Vec<std::path::PathBuf> = favs.into_iter().filter(|p| p.exists()).collect();
        return entries_multistatus(&state, &user, &entries);
    }
    StatusCode::METHOD_NOT_ALLOWED.into_response()
}

/// Checks HTTP Basic auth; returns the login or None.

pub(crate) fn path_of(uri: &Uri) -> String {
    url_decode_path(uri.path())
}

/// Path inside the storage: None when escaping it (path traversal).

pub(crate) fn resolve_safe(_state: &AppState, base: &Path, parts: &[&str]) -> Option<PathBuf> {
    let mut target = base.to_path_buf();
    for p in parts {
        if *p == ".." || p.contains('\\') || p.contains(':') {
            return None;
        }
        target.push(p);
    }
    // Escape check: canonicalize the nearest existing ancestor and append the
    // non-existent tail to it.
    let root_canon = base.canonicalize().unwrap_or_else(|_| base.to_path_buf());
    let mut existing = target.clone();
    let mut tail: Vec<PathBuf> = Vec::new();
    while !existing.exists() {
        match (existing.parent(), existing.file_name()) {
            (Some(p), Some(name)) => {
                tail.push(name.into());
                existing = p.to_path_buf();
            }
            _ => return None,
        }
    }
    let canon = match existing.canonicalize() {
        Ok(c) => c,
        Err(_) => return None,
    };
    if !canon.starts_with(&root_canon) {
        return None;
    }
    // The tail is lexically safe: ".." and ':' were rejected above.
    Some(target)
}

/// Parses /remote.php/dav/files/<user>/<sub>/... -> (user, Path).

/// Returns Err(()) on path traversal, None if the path is not DAV.

/// Access context via a share: hrefs are built in the recipient's space,
/// physical paths live under the owner's root.
#[derive(Clone, Copy)]
pub(crate) struct SharedCtx<'a> {
    pub recipient: &'a str,
    pub share_name: &'a str,
    pub base: &'a Path,
    /// The share's item path relative to the owner's root (for per-entry
    /// effective permission computation).
    pub item_source: &'a str,
}

/// Incoming shares are mounted at the recipient's root level (like real
/// Nextcloud): /files/<recipient>/<share_target>/... maps into the share
/// owner's root. None — if the path is not "someone else's via a share".
pub(crate) fn resolve_shared(
    state: &AppState,
    recipient: &str,
    path: &str,
) -> Option<(crate::shares::Share, String, PathBuf)> {
    let rest = path.strip_prefix(DAV_BASE)?.strip_prefix('/')?;
    let (path_user, sub) = rest.split_once('/')?;
    if path_user != recipient {
        return None;
    }
    let mut it = sub.split('/').filter(|s| !s.is_empty());
    let name = it.next()?;
    let share = crate::shares::shares_for_user(state, recipient)
        .into_iter()
        .find(|s| s.file_target.trim_start_matches('/') == name)?;
    let base = state.user_root(&share.uid_initiator).join(&share.item_source);
    let parts: Vec<&str> = it.collect();
    let phys = resolve_safe(state, &base, &parts)?;
    Some((share, name.to_string(), phys))
}

pub(crate) fn dav_user_and_path(state: &AppState, uri: &Uri) -> Result<Option<(String, PathBuf)>, ()> {
    let rest = path_of(uri);
    let rel = match rest.strip_prefix(DAV_BASE) {
        Some(r) if r.starts_with('/') => &r[1..],
        _ => return Ok(None),
    };
    let (user, sub) = rel.split_once('/').unwrap_or((rel, ""));
    let user = user.trim();
    if user.is_empty() {
        return Ok(None);
    }
    let sub_parts: Vec<&str> = sub.split('/').filter(|s| !s.is_empty()).collect();
    match resolve_safe(state, &state.user_root(user), &sub_parts) {
        Some(p) => Ok(Some((user.to_string(), p))),
        None => Err(()),
    }
}

/// href for d:response: the full path from the server root

/// ("/remote.php/dav/files/demo", "/remote.php/dav/files/demo/sub", ...).

/// The client (networkjobs.cpp:233) requires the href to start with the request path.

pub(crate) fn dav_href(state: &AppState, user: &str, target: &Path) -> String {
    let rel = target
        .strip_prefix(state.user_root(user))
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_default();
    // href must be percent-encoded: raw spaces/brackets/Cyrillic make the
    // URL invalid and the client drops the entry.
    let encoded = encode_href(&rel);
    if rel.is_empty() {
        format!("{DAV_BASE}/{user}/")
    } else if target.is_dir() {
        format!("{DAV_BASE}/{user}/{encoded}/")
    } else {
        format!("{DAV_BASE}/{user}/{encoded}")
    }
}

/// Percent-encoding for d:href: slashes are kept, everything else

/// outside the unreserved set is encoded (including Cyrillic — like the real server).

pub(crate) fn propfind_response(
    state: &AppState,
    user: &str,
    target: &Path,
    depth: &str,
    shared: Option<&SharedCtx>,
) -> Response {
    if !target.exists() {
        return StatusCode::NOT_FOUND.into_response();
    }
    // Does the user have incoming shares (a virtual /Shared entry in the root listing)?
    let has_incoming = !crate::shares::shares_for_user(state, user).is_empty();

    let mut entries = vec![target.to_path_buf()];
    if target.is_dir() && (depth == "1" || depth == "infinity") {
        let mut children: Vec<PathBuf> = match fs::read_dir(target) {
            Ok(rd) => rd
                .filter_map(|e| e.ok())
                .map(|e| e.path())
                // System hidden folders (.rc-*) are not visible in the listing.
                .filter(|p| !crate::trash::is_hidden(p))
                .collect(),
            Err(_) => vec![],
        };
        // Folders first, then by case-insensitive name.
        children.sort_by_key(|p| {
            let is_dir = !p.is_dir();
            let name = p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
            (is_dir, name)
        });
        entries.extend(children);
    }

    let mut xml = entries_multistatus_xml(state, user, &entries, shared);
    // The user's root: append incoming shares mounted at the root level (like
    // real Nextcloud), with the full propset of the owner's item so discovery
    // picks them up and etag changes propagate.
    if has_incoming && target == state.user_root(user) && depth != "0" {
        for s in crate::shares::shares_for_user(state, user) {
            let base = state.user_root(&s.uid_initiator).join(&s.item_source);
            if !base.exists() {
                continue;
            }
            // A share nested inside another share is already accessible
            // through the parent mount — no second mount (like real NC).
            if crate::shares::nested_in_other_share(state, user, &s) {
                continue;
            }
            // A legacy target colliding with the recipient's own item is
            // shadowed by it — do not list a duplicate.
            if target.join(s.file_target.trim_start_matches('/')).exists() {
                continue;
            }
            let ctx = SharedCtx {
                recipient: user,
                share_name: s.file_target.trim_start_matches('/'),
                base: &base,
                item_source: &s.item_source,
            };
            xml.push_str(&entries_multistatus_xml(state, user, std::slice::from_ref(&base), Some(&ctx)));
        }
    }
    let body = multistatus_wrap(&xml);
    let mut resp = (StatusCode::MULTI_STATUS, body).into_response();
    resp.headers_mut().insert("Content-Type", HeaderValue::from_static("application/xml; charset=utf-8"));
    resp
}

pub(crate) fn xml_error_multistatus(href: &str) -> Response {
    let body = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\
         <d:multistatus xmlns:d=\"DAV:\"><d:response><d:href>{href}</d:href>\
         <d:propstat><d:prop/><d:status>HTTP/1.1 200 OK</d:status></d:propstat>\
         </d:response></d:multistatus>"
    );
    let mut resp = (StatusCode::MULTI_STATUS, body).into_response();
    resp.headers_mut().insert("Content-Type", HeaderValue::from_static("application/xml; charset=utf-8"));
    resp
}

// ---------------------------------------------------------------- WebDAV handler

/// Extend the etag chain of ancestors (maxmtime in dirs, ms) — so that clients
/// polling with depth 0 see the change (folder created/deleted/renamed).
fn bump_dir_tree(state: &AppState, path: &Path) {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    let conn = state.db.lock().unwrap();
    crate::index::adjust_dirs(&conn, &state.root_of(path), path, 0, 0, now);
}


// ---------------------------------------------------------------- LOCK/UNLOCK

/// An active WebDAV lock.
#[derive(Clone, Debug)]
pub(crate) struct LockInfo {
    pub token: String,
    pub owner: String,
    pub depth_infinity: bool,
    pub expires_at: u64,
    pub owner_xml: String,
}

const LOCK_DEFAULT_SECS: u64 = 600;
const LOCK_MAX_SECS: u64 = 3600;

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn rand_token() -> u64 {
    let mut b = [0u8; 8];
    let _ = getrandom(&mut b);
    u64::from_le_bytes(b)
}

fn getrandom(buf: &mut [u8]) -> std::io::Result<()> {
    // Light entropy source without external crates: /dev/urandom not needed —
    // process-unique values suffice, the token is not a cryptographic secret.
    use std::time::{SystemTime, UNIX_EPOCH};
    let n = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(0);
    let mut x = n ^ (std::process::id() as u64) << 32;
    for chunk in buf.chunks_mut(8) {
        // xorshift64*
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        let v = x.wrapping_mul(0x2545F4914F6CDD1D);
        for (i, c) in chunk.iter_mut().enumerate() {
            *c = (v >> (i * 8)) as u8;
        }
    }
    Ok(())
}

/// Remove expired locks (called on every check).
fn locks_purge(state: &AppState) {
    let now = now_secs();
    state.locks.lock().unwrap().retain(|_, l| l.expires_at > now);
}

/// Lock applying to a path: on the path itself or on an ancestor with depth infinity.
fn lock_on(state: &AppState, path: &Path) -> Option<LockInfo> {
    locks_purge(state);
    let locks = state.locks.lock().unwrap();
    if let Some(l) = locks.get(path) {
        return Some(l.clone());
    }
    let mut p = path.parent().map(Path::to_path_buf);
    while let Some(a) = p {
        if let Some(l) = locks.get(&a) {
            if l.depth_infinity {
                return Some(l.clone());
            }
        }
        p = a.parent().map(Path::to_path_buf);
    }
    None
}

/// Whether user is allowed to write to path (no foreign lock, or the lock
/// token is passed in the request via If).
fn lock_check_allowed(state: &AppState, user: &str, path: &Path, headers: &HeaderMap) -> bool {
    let Some(l) = lock_on(state, path) else { return true };
    if l.owner == user {
        return true;
    }
    let if_hdr = headers
        .get("If")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    if_hdr.contains(&l.token)
}

/// Timeout header -> seconds.
fn lock_timeout(headers: &HeaderMap) -> u64 {
    headers
        .get("Timeout")
        .and_then(|v| v.to_str().ok())
        .and_then(|t| t.split(',').find_map(|p| p.trim().strip_prefix("Second-")?.parse::<u64>().ok()))
        .map(|s| s.clamp(1, LOCK_MAX_SECS))
        .unwrap_or(LOCK_DEFAULT_SECS)
}

fn lock_xml(state: &AppState, user: &str, path: &Path, l: &LockInfo, secs: u64) -> String {
    let href = dav_href(state, user, path);
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>         <d:prop xmlns:d=\"DAV:\"><d:lockdiscovery><d:activelock>         <d:locktype><d:write/></d:locktype><d:lockscope><d:exclusive/></d:lockscope>         <d:depth>{}</d:depth>{}         <d:timeout>Second-{secs}</d:timeout>         <d:locktoken><d:href>{}</d:href></d:locktoken>         <d:lockroot><d:href>{href}</d:href></d:lockroot>         </d:activelock></d:lockdiscovery></d:prop>",
        if l.depth_infinity { "infinity" } else { "0" },
        l.owner_xml,
        l.token
    )
}

pub(crate) async fn dav_handler(
    State(state): State<AppState>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: axum::body::Body,
) -> Response {
    let auth_user = match check_basic_auth(&headers, &state) {
        Some(u) => u,
        None => return unauthorized(),
    };
    let user = auth_user.clone();
    // Alias /remote.php/webdav/<path> == /remote.php/dav/files/<user>/<path>.
    let path = path_of(&uri);
    let uri = if let Some(rest) = path.strip_prefix("/remote.php/webdav") {
        // /remote.php/webdav/... — the user's root. But clients like Yaga build
        // the full dav path (/webdav/files/<user>/dir) — don't duplicate it.
        let new_path = if rest.starts_with("/files/") {
            format!("/remote.php/dav{rest}")
        } else {
            format!("/remote.php/dav/files/{user}{rest}")
        };
        Uri::builder().path_and_query(new_path).build().unwrap_or(uri)
    } else {
        uri
    };
    let (path_user, target) = match dav_user_and_path(&state, &uri) {
        Ok(Some(ut)) => ut,
        Ok(None) => return StatusCode::BAD_REQUEST.into_response(),
        Err(()) => {
            eprintln!("security: rejected unsafe DAV path {}", path_of(&uri));
            return StatusCode::BAD_REQUEST.into_response();
        }
    };
    // User isolation: the path /files/<user>/... is only allowed for the user
    // themselves — either their own files, or an incoming share mounted at
    // the root level (physically under the share owner's root).
    let mut shared: Option<(crate::shares::Share, String)> = None;
    let target = {
        let p = path_of(&uri);
        if path_user != user {
            // Someone else's root without a share — 404, like real Nextcloud.
            eprintln!("security: denied cross-user DAV path user={} path={}", user, p);
            return StatusCode::NOT_FOUND.into_response();
        }
        let is_root = p.trim_end_matches('/')
            == format!("{DAV_BASE}/{user}");
        if !is_root && !target.exists() {
            // A missing own path may be a share mounted in the root.
            match resolve_shared(&state, &user, &p) {
                Some((share, name, phys)) => {
                    shared = Some((share, name));
                    phys
                }
                None => target,
            }
        } else {
            target
        }
    };
    // Operations run on behalf of the physical file's owner: trash, versions,
    // fileid and activity live in their space.
    let owner = shared
        .as_ref()
        .map(|(s, _)| s.uid_initiator.clone())
        .unwrap_or_else(|| path_user.clone());
    let shared_base = shared
        .as_ref()
        .map(|(s, _)| state.user_root(&s.uid_initiator).join(&s.item_source));
    let shared_ref = shared.as_ref().map(|(s, name)| SharedCtx {
        recipient: &user,
        share_name: name,
        base: shared_base.as_ref().unwrap().as_path(),
        item_source: &s.item_source,
    });
    let user = owner;

    let m = method.as_str();

    // Central ownership/share checks apply to every DAV method. Reads of
    // existing own files must also be present in the SQLite index.
    if shared.is_none() && !crate::security::authorize_user_path(&state, &auth_user, &target) {
        return StatusCode::FORBIDDEN.into_response();
    }
    if let Some((share, _)) = shared.as_ref() {
        let base = shared_base.as_ref().unwrap();
        if !target.starts_with(base) {
            eprintln!("security: denied path outside share user={} share={}", auth_user, share.id);
            return StatusCode::FORBIDDEN.into_response();
        }
    }
    if matches!(m, "GET" | "HEAD" | "PROPFIND" | "SEARCH" | "REPORT") && target.exists() {
        if shared.is_none() && !crate::security::authorize_read_path(&state, &auth_user, &target) {
            return StatusCode::FORBIDDEN.into_response();
        }
    }

    // Share permissions: writing (update/create) requires the update or
    // create bit (2|4) of the effective permissions for this exact path; a
    // read-only share answers 403 on modifying methods.
    let share_write_denied = shared
        .as_ref()
        .map(|(s, _)| {
            let base = shared_base.as_ref().unwrap().as_path();
            let rel = target
                .strip_prefix(base)
        .map(|p| p.to_string_lossy().replace('\\', "/"))
                .unwrap_or_default();
            let full = if rel.is_empty() {
                s.item_source.clone()
            } else {
                format!("{}/{}", s.item_source.trim_end_matches('/'), rel)
            };
            crate::shares::effective_perms(&state, &auth_user, &full)
                & crate::shares::required_mask(m, target.exists())
                == 0
        })
        .unwrap_or(false);
    if share_write_denied && matches!(m, "PUT" | "DELETE" | "MKCOL" | "PROPPATCH" | "MOVE") {
        return StatusCode::FORBIDDEN.into_response();
    }

    // Keep large PUT bodies as streams. Only methods that actually parse an
    // XML/body payload are collected; GET and other bodyless methods drop it.
    let mut request_body = Some(body);
    let body = if m == "PUT" {
        Bytes::new()
    } else if matches!(m, "SEARCH" | "REPORT" | "LOCK" | "PROPPATCH") {
        let collect_limit: usize = 4 * 1024 * 1024 * 1024;
        match axum::body::to_bytes(request_body.take().unwrap(), collect_limit).await {
            Ok(bytes) => bytes,
            Err(_) => return StatusCode::BAD_REQUEST.into_response(),
        }
    } else {
        drop(request_body.take());
        Bytes::new()
    };

    if m == "OPTIONS" {
        let mut resp = StatusCode::OK.into_response();
        // Like the real server: the client (Android "Favorites") checks
        // REPORT support via this header and truncates the request without it.
        resp.headers_mut().insert(
            "DAV",
            HeaderValue::from_static(
                "1, 3, extended-mkcol, access-control, nc-paginate, 2",
            ),
        );
        resp.headers_mut().insert(
            "Allow",
            HeaderValue::from_static(
                "OPTIONS, GET, HEAD, DELETE, PROPFIND, PUT, PROPPATCH, COPY, MOVE, REPORT, SEARCH, LOCK, UNLOCK",
            ),
        );
        resp.headers_mut().insert("MS-Author-Via", HeaderValue::from_static("DAV"));
        resp.headers_mut().insert("DASL", HeaderValue::from_static("<DAV:basicsearch>"));
        return resp;
    }

    if m == "REPORT" || m == "SEARCH" {
        // oc:filter-files with the favorite rule — fetch favorites (Android "Favorites" screen).
        // SEARCH (DASL basicsearch) — the same list: the client uses it for favorites.
        let b = String::from_utf8_lossy(&body);
        let is_favorites = b.contains("filter-files") && b.contains("favorite")
            || m == "SEARCH" && b.contains("favorite");
        if is_favorites {
            let prefix = path_str(&target);
            let favs: Vec<PathBuf> = {
                let conn = state.db.lock().unwrap();
                let mut stmt = match conn.prepare("SELECT path FROM favorites WHERE path LIKE ?1 || '%'") {
                    Ok(s) => s,
                    Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
                };
                stmt.query_map([prefix], |r| r.get::<_, String>(0))
                    .ok()
                    .map(|rows| rows.filter_map(|r| r.ok()).map(PathBuf::from).collect())
                    .unwrap_or_default()
            };
            let entries: Vec<PathBuf> = favs.into_iter().filter(|p| p.exists()).collect();
            return entries_multistatus(&state, &user, &entries);
        }
        return StatusCode::BAD_REQUEST.into_response();
    }

    if m == "PROPFIND" {
        let depth = headers.get("Depth").and_then(|v| v.to_str().ok()).unwrap_or("0");
        if !target.exists() {
            return StatusCode::NOT_FOUND.into_response();
        }
        return propfind_response(&state, &user, &target, depth, shared_ref.as_ref());
    }

    if m == "LOCK" {
        // Lock an existing file/folder; for a non-existent one, create an empty
        // file (simplified lock-null, as office editors expect).
        if !target.exists() {
            if let Some(parent) = target.parent() {
                let _ = fs::create_dir_all(parent);
            }
            let _ = fs::write(&target, b"");
        }
        if let Some(l) = lock_on(&state, &target) {
            if l.owner == auth_user {
                // Renewal: update the timeout, return the same token.
                let secs = lock_timeout(&headers);
                let token = l.token.clone();
                let depth_inf = headers.get("Depth").and_then(|v| v.to_str().ok()) == Some("infinity");
                let mut locks = state.locks.lock().unwrap();
                let l2 = locks.get_mut(&target).unwrap();
                l2.expires_at = now_secs() + secs;
                l2.depth_infinity = depth_inf;
                let l3 = l2.clone();
                drop(locks);
                let mut resp = (StatusCode::OK, lock_xml(&state, &user, &target, &l3, secs)).into_response();
                resp.headers_mut().insert("Content-Type", HeaderValue::from_static("application/xml; charset=utf-8"));
                return resp;
            }
            return StatusCode::LOCKED.into_response();
        }
        let secs = lock_timeout(&headers);
        let token = format!("opaquelocktoken:{}-{:04x}-{:04x}-{:06x}", rand_token(), rand_token() & 0xffff, rand_token() & 0xffff, rand_token() & 0xffffff);
        let depth_inf = headers.get("Depth").and_then(|v| v.to_str().ok()).unwrap_or("infinity") != "0";
        let owner_xml = {
            let b = String::from_utf8_lossy(&body);
            match (b.find("<d:owner"), b.find("</d:owner>")) {
                (Some(a), Some(b2)) => format!("<d:owner>{}</d:owner>", &b[a..b2 + "</d:owner>".len()].split_once('>').map(|(_, r)| r).unwrap_or("")),
                _ => String::new(),
            }
        };
        let l = LockInfo { token: token.clone(), owner: auth_user.clone(), depth_infinity: depth_inf, expires_at: now_secs() + secs, owner_xml };
        let xml = lock_xml(&state, &user, &target, &l, secs);
        state.locks.lock().unwrap().insert(target.clone(), l);
        let mut resp = (StatusCode::OK, xml).into_response();
        resp.headers_mut().insert("Content-Type", HeaderValue::from_static("application/xml; charset=utf-8"));
        resp.headers_mut().insert("Lock-Token", format!("<{token}>").parse().unwrap());
        return resp;
    }

    if m == "UNLOCK" {
        let token = headers
            .get("Lock-Token")
            .and_then(|v| v.to_str().ok())
            .map(|t| t.trim().trim_start_matches('<').trim_end_matches('>').to_string())
            .unwrap_or_default();
        let Some(l) = lock_on(&state, &target) else {
            return StatusCode::CONFLICT.into_response();
        };
        if l.owner != auth_user {
            return StatusCode::FORBIDDEN.into_response();
        }
        state.locks.lock().unwrap().remove(&target);
        return StatusCode::NO_CONTENT.into_response();
    }

    if m == "GET" || m == "HEAD" {
        // HEAD on an existing folder: how the Android client checks its existence.
        if m == "HEAD" && target.is_dir() {
            let mut resp = StatusCode::OK.into_response();
            let h = resp.headers_mut();
            let fetag = folder_etag(&state, &target);
            h.insert("ETag", fetag.parse().unwrap());
            h.insert("OC-ETag", fetag.parse().unwrap());
            h.insert("Content-Length", HeaderValue::from_static("0"));
            h.insert("Last-Modified", http_date(&target).parse().unwrap());
            return resp;
        }
        if !target.is_file() {
            return StatusCode::NOT_FOUND.into_response();
        }
        let meta = match fs::metadata(&target) {
            Ok(md) => md,
            Err(_) => return StatusCode::NOT_FOUND.into_response(),
        };
        let etag = etag_of(&target);
        let name = target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let total = meta.len();
        // Range: bytes=a-b / a- / -N (a single range only, as the client does).
        let range = headers
            .get("Range")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| parse_range(v, total));
        if m == "HEAD" {
            let mut resp = StatusCode::OK.into_response();
            let h = resp.headers_mut();
            h.insert("ETag", etag.parse().unwrap());
            h.insert("OC-ETag", etag.parse().unwrap());
            h.insert("Accept-Ranges", HeaderValue::from_static("bytes"));
            h.insert("Content-Length", meta.len().to_string().parse().unwrap());
            h.insert("Last-Modified", http_date(&target).parse().unwrap());
            return resp;
        }
        let (start, end, len) = if total == 0 {
            (0, 0, 0)
        } else {
            let (start, end) = range.unwrap_or((0, total - 1));
            (start, end, end - start + 1)
        };
        let mut file = match tokio::fs::File::open(&target).await {
            Ok(file) => file,
            Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
        };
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
        let mut resp = (status, crate::streaming::file_body(file, len)).into_response();
        let h = resp.headers_mut();
        h.insert("Content-Type", guess_mime(&name).parse().unwrap());
        h.insert("ETag", etag.parse().unwrap());
        h.insert("OC-ETag", etag.parse().unwrap());
        h.insert("Accept-Ranges", HeaderValue::from_static("bytes"));
        h.insert("Content-Length", len.to_string().parse().unwrap());
        if range.is_some() {
            h.insert(
                "Content-Range",
                format!("bytes {start}-{end}/{total}").parse().unwrap(),
            );
        }
        resp
    } else if m == "PUT" {
        if !lock_check_allowed(&state, &auth_user, &target, &headers) {
        return StatusCode::LOCKED.into_response();
    }
            // As in the Python reference: missing parents are created, 409 only
        // if a file sits where the parent should be.
        if let Some(parent) = target.parent() {
            if parent.exists() && !parent.is_dir() {
                return StatusCode::CONFLICT.into_response();
            }
        }
        if target.is_dir() {
            return StatusCode::CONFLICT.into_response();
        }
        let _ = fs::create_dir_all(target.parent().unwrap_or(Path::new(".")));
        // If-Match: conflict check BEFORE writing — the client sends the etag of
        // the existing file (propagateupload.cpp:823). Mismatch -> 412.
        let existed_before = target.exists();
        if existed_before {
            // Overwrite: save the previous content as a version.
            crate::versions::save(&state, &user, &target);
        }
        if let Some(v) = headers.get("If-Match").and_then(|v| v.to_str().ok()) {
            match fs::metadata(&target) {
                Ok(_) if etag_of(&target) == v => {}
                _ => return StatusCode::PRECONDITION_FAILED.into_response(),
            }
        }
        match crate::streaming::store_body(request_body.take().unwrap(), &target).await {
            Ok(_) => {
                // Update the index synchronously: right after PUT the client
                // requests a preview by fileId, and it must not 404 due to watcher lag.
                update_file(&state, &target);
                crate::web::warm_preview(&state, &target);
                let md_existed = existed_before;
                // X-OC-MTime: the client asks to keep the modification time.
                let mut mtime_accepted = false;
                if let Some(v) = headers.get("X-OC-MTime").and_then(|v| v.to_str().ok()) {
                    if let Ok(secs) = v.parse::<u64>() {
                        if set_mtime(&target, secs).is_ok() {
                            mtime_accepted = true;
                        }
                    }
                }
                // File created -> 201, overwrite of an existing one -> 204 (like NC).
                let mut resp = if md_existed {
                    StatusCode::NO_CONTENT.into_response()
                } else {
                    StatusCode::CREATED.into_response()
                };
                let h = resp.headers_mut();
                let etag = etag_of(&target);
                h.insert("ETag", etag.parse().unwrap());
                h.insert("OC-ETag", etag.parse().unwrap());
                h.insert(
                    "OC-FileID",
                    crate::util::nc_remote_id(file_id_of(&state, &target))
                        .parse()
                        .unwrap(),
                );
                if mtime_accepted {
                    h.insert("X-OC-MTime", HeaderValue::from_static("accepted"));
                }
                // Activity: file created/changed.
                crate::activity::log(
                    &state, &user,
                    if md_existed { "file_changed" } else { "file_created" },
                    if md_existed { "You changed file" } else { "You created file" },
                    &target, file_id_of(&state, &target),
                );
                resp
            }
            Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
        }
    } else if m == "MKCOL" {
        if !lock_check_allowed(&state, &auth_user, &target, &headers) {
        return StatusCode::LOCKED.into_response();
    }
            if target.exists() {
            return StatusCode::METHOD_NOT_ALLOWED.into_response();
        }
            // The parent must exist (RFC 4918); the Python version creates recursively —
        // keep the reference behavior.
        match fs::create_dir_all(&target) {
            Ok(_) => {
                // Register the folder in the dirs cache: without this the first
                // listing does a full recursive subtree walk (O(n) stats).
                {
                    let conn = state.db.lock().unwrap();
                    // maxmtime — current time, otherwise the new folder's etag matches
                    // the etags of all other empty folders (maxmtime=0).
                    let now = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_millis() as i64)
                        .unwrap_or(0);
                    let _ = conn.execute(
                        "INSERT OR REPLACE INTO dirs(path, size, nfiles, maxmtime) VALUES (?1, 0, 0, ?2)",
                        rusqlite::params![crate::index::path_str(&target), now],
                    );
                    // Important: extend the ancestors' etag chain (maxmtime), otherwise
                    // clients polling with depth 0 won't see the new folder and will drop
                    // it from the list ("created a folder — it disappeared").
                    // dirs.maxmtime is stored in milliseconds (see dir_stats).
                    crate::index::adjust_dirs(&conn, &state.root_of(&target), &target, 0, 0, now);
                }
                StatusCode::CREATED.into_response()
            }
            Err(_) => StatusCode::CONFLICT.into_response(),
        }
    } else if m == "MOVE" || m == "COPY" {
        if !target.exists() {
            return StatusCode::NOT_FOUND.into_response();
        }
        let dest_raw = headers
            .get("Destination")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        // Destination comes as an absolute URL — take the path part after scheme/host.
        let dest_path_part = parse_destination_path(dest_raw);
        let rel = match dest_path_part.strip_prefix(DAV_BASE) {
            Some(r) if r.starts_with('/') => &r[1..],
            _ => return StatusCode::BAD_REQUEST.into_response(),
        };
        let (dest_user, dest_sub) = rel.split_once('/').unwrap_or((rel, ""));
        let dest_sub_parts: Vec<&str> = dest_sub.split('/').filter(|s| !s.is_empty()).collect();
        // Destination is the user's own root or an incoming share mounted in it.
        if dest_user != user {
            return StatusCode::NOT_FOUND.into_response();
        }
        let own = resolve_safe(&state, &state.user_root(dest_user), &dest_sub_parts);
        let dest = if own.as_ref().map(|p| p.exists()).unwrap_or(false) {
            own.expect("own path exists")
        } else if let Some((_, _, p)) = resolve_shared(&state, &user, &format!("{DAV_BASE}/{user}/{dest_sub}")) {
            p
        } else {
            match own {
                Some(p) => p,
                None => return StatusCode::BAD_REQUEST.into_response(),
            }
        };
        let overwrite = headers.get("Overwrite").and_then(|v| v.to_str().ok()).unwrap_or("T");
        if dest.exists() && overwrite == "F" {
            return StatusCode::PRECONDITION_FAILED.into_response();
        }
        if !lock_check_allowed(&state, &auth_user, &target, &headers)
            || !lock_check_allowed(&state, &auth_user, &dest, &headers)
        {
            return StatusCode::LOCKED.into_response();
        }
        if m == "MOVE" {
            // With Overwrite: T (default) the existing target is replaced.
            if dest.exists() {
                crate::versions::save(&state, &dest_user, &dest);
                let _ = remove_recursive(&dest);
            }
            if let Some(parent) = dest.parent() {
                let _ = fs::create_dir_all(parent);
            }
            match fs::rename(&target, &dest) {
                Ok(_) => {
                    favorite_move(&state, &target, &dest);
                    fileid_move(&state, &target, &dest);
                    crate::index::dirs_move(&state, &target, &dest);
                    crate::versions::move_versions(&state, &dest_user, &target, &dest);
                    bump_dir_tree(&state, &dest);
                    crate::activity::log(&state, &dest_user, "file_renamed",
                        &format!("You renamed {} to {}",
                            target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
                            dest.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()),
                        &dest, file_id_of(&state, &dest));
                    move_created_response(&state, &dest_user, &dest)
                }
                // rename across drives/symlinks may fail — fallback to copy+delete.
                Err(_) => match fs_extra_copy(&target, &dest) {
                    Ok(_) => {
                        let _ = remove_recursive(&target);
                        favorite_move(&state, &target, &dest);
                        fileid_move(&state, &target, &dest);
                        crate::index::dirs_move(&state, &target, &dest);
                        crate::versions::move_versions(&state, &dest_user, &target, &dest);
                        bump_dir_tree(&state, &dest);
                        crate::activity::log(&state, &dest_user, "file_renamed",
                            &format!("You renamed {} to {}",
                                target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
                                dest.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()),
                            &dest, file_id_of(&state, &dest));
                        move_created_response(&state, &dest_user, &dest)
                    }
                    Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
                },
            }
        } else {
            match fs_extra_copy(&target, &dest) {
                Ok(_) => {
                    crate::activity::log(&state, &dest_user, "file_created", "You copied file", &dest, file_id_of(&state, &dest));
                    StatusCode::CREATED.into_response()
                }
                Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
            }
        }
    } else if m == "DELETE" {
        if !lock_check_allowed(&state, &auth_user, &target, &headers) {
        return StatusCode::LOCKED.into_response();
    }
            if !target.exists() {
            return StatusCode::NOT_FOUND.into_response();
        }
        // User files are moved to trash (files_trashbin-compatible):
        // moved into the hidden <root>/.trashbin with an original-location record.
        // System hidden folders (.rc-*) are deleted permanently.
        if crate::trash::is_hidden(&target) {
            match remove_recursive(&target) {
                Ok(_) => StatusCode::NO_CONTENT.into_response(),
                Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
            }
        } else {
            // The deleted file is also saved as a version (like NC) and an event is logged.
            crate::versions::save(&state, &user, &target);
            let fid = file_id_of(&state, &target);
            crate::activity::log(&state, &user, "file_deleted", "You deleted file", &target, fid);
            match crate::trash::move_to_trash(&state, &user, &target) {
                Ok(_) => {
                    bump_dir_tree(&state, &target);
                    StatusCode::NO_CONTENT.into_response()
                }
                Err(_) => match remove_recursive(&target) {
                    Ok(_) => StatusCode::NO_CONTENT.into_response(),
                    Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
                },
            }
        }
    } else if m == "PROPPATCH" {
        if !lock_check_allowed(&state, &auth_user, &target, &headers) {
        return StatusCode::LOCKED.into_response();
    }
            // Clients set favorites via <oc:favorite>1|0</oc:favorite>.
        // Other properties are ignored. The response echoes the set
        // <oc:favorite> with its value — like the real server (otherwise clients
        // treat the property as not set).
        let b = String::from_utf8_lossy(&body);
        if let Some(v) = parse_oc_favorite(&b) {
            favorite_set(&state, &target, v);
        }
        let fav = if favorite_get(&state, &target) { 1 } else { 0 };
        let href = dav_href(&state, &user, &target);
        let resp_body = format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\
             <d:multistatus xmlns:d=\"DAV:\" xmlns:oc=\"http://owncloud.org/ns\">\
             <d:response><d:href>{href}</d:href>\
             <d:propstat><d:prop><oc:favorite>{fav}</oc:favorite></d:prop>\
             <d:status>HTTP/1.1 200 OK</d:status></d:propstat>\
             </d:response></d:multistatus>"
        );
        let mut resp = (StatusCode::MULTI_STATUS, resp_body).into_response();
        resp.headers_mut().insert("Content-Type", HeaderValue::from_static("application/xml; charset=utf-8"));
        resp
    } else {
        // LOCK/UNLOCK/POST etc.: fake success.
        StatusCode::OK.into_response()
    }
}

/// Destination may be an absolute URL ("http://host/remote.php/...") or a path ("/remote.php/...").

/// The <oc:favorite>N</oc:favorite> value from the PROPPATCH body (None — no such property).

pub(crate) fn parse_oc_favorite(body: &str) -> Option<bool> {
    let lower = body.to_lowercase();
    let tag = "oc:favorite";
    let start = lower.find(tag)?;
    let open_end = lower[start..].find('>')? + start + 1;
    let val = body[open_end..lower[open_end..].find("</")? + open_end].trim();
    let n = val.split('.').next()?.parse::<i64>().ok()?;
    Some(n != 0)
}

/// 201 on MOVE (including finalizing a chunked upload) with ETag/OC-ETag/OC-FileId
/// headers — like real Nextcloud: the client uses them to fill in the file's
/// metadata locally. A bare 201 is considered incomplete by clients.
fn move_created_response(state: &AppState, user: &str, dest: &Path) -> Response {
    let _ = user;
    let mut resp = StatusCode::CREATED.into_response();
    let h = resp.headers_mut();
    let etag = etag_of(dest);
    h.insert("ETag", etag.parse().unwrap());
    h.insert("OC-ETag", etag.parse().unwrap());
    h.insert(
        "OC-FileID",
        crate::util::nc_remote_id(file_id_of(state, dest))
            .parse()
            .unwrap(),
    );
    resp
}

pub(crate) fn parse_destination_path(dest: &str) -> String {
    if let Some(idx) = dest.find("://") {
        let after_scheme = &dest[idx + 3..];
        match after_scheme.find('/') {
            Some(slash) => url_decode_path(&after_scheme[slash..]),
            None => "/".to_string(),
        }
    } else {
        url_decode_path(dest)
    }
}


#[cfg(test)]
mod tests {
    use super::parse_oc_favorite;
    #[test]
    fn favorite_parse() {
        assert_eq!(parse_oc_favorite("<oc:favorite>1</oc:favorite>"), Some(true));
        assert_eq!(parse_oc_favorite("<oc:favorite>0</oc:favorite>"), Some(false));
        assert_eq!(parse_oc_favorite(r#"<?xml version="1.0"?><d:propertyupdate xmlns:d="DAV:" xmlns:oc="http://owncloud.org/ns"><d:set><d:prop><oc:favorite>1</oc:favorite></d:prop></d:set></d:propertyupdate>"#), Some(true));
        assert_eq!(parse_oc_favorite("<d:prop><d:getlastmodified/></d:prop>"), None);
    }
}

/// Multistatus for a list of paths (PROPFIND and REPORT filter-files).
/// hrefs take share access into account: in the recipient's space, not the owner's.
fn entry_href(state: &AppState, user: &str, entry: &Path, shared: Option<&SharedCtx>) -> String {
    match shared {
        Some(sc) => {
            let rel = entry
                .strip_prefix(sc.base)
                .map(|p| p.to_string_lossy().replace('\\', "/"))
                .unwrap_or_default();
            let encoded = encode_href(&format!("{}/{}", sc.share_name, rel));
            let suffix = if entry.is_dir() { "/" } else { "" };
            let rel_trim = rel.trim_matches('/');
            if rel_trim.is_empty() {
                format!("{DAV_BASE}/{}/{}{suffix}", sc.recipient, sc.share_name)
            } else {
                format!("{DAV_BASE}/{}/{}{}", sc.recipient, encoded, suffix)
            }
        }
        None => dav_href(state, user, entry),
    }
}

/// Wraps <d:response> fragments into a full multistatus document.
fn multistatus_wrap(responses: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>         <d:multistatus xmlns:d=\"DAV:\" xmlns:oc=\"http://owncloud.org/ns\"          xmlns:nc=\"http://nextcloud.org/ns\" xmlns:s=\"http://sabre.io/ns\">         {responses}</d:multistatus>"
    )
}

pub(crate) fn entries_multistatus(state: &AppState, user: &str, entries: &[PathBuf]) -> Response {
    entries_multistatus_ctx(state, user, entries, None)
}

/// oc:permissions for an entry: through a share the bits are the effective
/// permissions for this exact path (union of all covering shares, so a
/// nested more permissive share grants extra rights and a read-only share
/// reports no W/C/K/D), otherwise full own-space permissions.
fn perms_xml(state: &AppState, shared: Option<&SharedCtx>, entry: &Path, is_dir: bool) -> String {
    match shared {
        None if is_dir => "GWDNCKR".to_string(),
        None => "GWDNVWR".to_string(),
        Some(sc) => {
            let rel = entry
                .strip_prefix(sc.base)
        .map(|p| p.to_string_lossy().replace('\\', "/"))
                .unwrap_or_default();
            let full = if rel.is_empty() {
                sc.item_source.to_string()
            } else {
                format!("{}/{}", sc.item_source.trim_end_matches('/'), rel)
            };
            let p = crate::shares::effective_perms(state, sc.recipient, &full);
            let mut s = String::from("G");
            if p & 2 != 0 {
                s.push('W');
                s.push('N');
            }
            if p & 4 != 0 {
                s.push('C');
                if is_dir {
                    s.push('K');
                }
            }
            if p & 8 != 0 {
                s.push('D');
            }
            if p & 16 != 0 {
                s.push('R');
            }
            s
        }
    }
}

pub(crate) fn entries_multistatus_ctx(
    state: &AppState,
    user: &str,
    entries: &[PathBuf],
    shared: Option<&SharedCtx>,
) -> Response {
    let body = multistatus_wrap(&entries_multistatus_xml(state, user, entries, shared));
    let mut resp = (StatusCode::MULTI_STATUS, body).into_response();
    resp.headers_mut().insert("Content-Type", HeaderValue::from_static("application/xml; charset=utf-8"));
    resp
}

/// Builds <d:response> fragments for a list of paths (without the multistatus wrapper).
fn entries_multistatus_xml(
    state: &AppState,
    user: &str,
    entries: &[PathBuf],
    shared: Option<&SharedCtx>,
) -> String {
    let t_start = std::time::Instant::now();
    let mut slow_quota = 0u128;
    let mut slow_stats = 0u128;
    let mut slow_fav = 0u128;
    let mut slow_fid = 0u128;
    let mut responses = String::new();
    // Quota is computed once for the whole response, not per folder.
    let mut quota_once: Option<(u64, u64)> = None;
    for entry in entries.iter() {
        let href = entry_href(state, user, entry, shared);
        let is_dir = entry.is_dir();
        // Folder stats (size/files/mtime from the dirs cache) — one query
        // instead of three (quota + folder_etag + folder_size), as it was before.
        let t0 = std::time::Instant::now();
        let dir_stats_val = if is_dir { Some(dir_stats_cached(state, entry)) } else { None };
        slow_stats += t0.elapsed().as_millis();
        let props = if is_dir {
            let tq = std::time::Instant::now();
            let (used, free) = quota_once.get_or_insert_with(|| quota(state, user));
            slow_quota += tq.elapsed().as_millis();
            let (dir_size_cached, dir_nfiles, dir_maxmtime) = dir_stats_val.unwrap();
            format!(
                "<d:getlastmodified>{}</d:getlastmodified>\
                 <d:resourcetype><d:collection/></d:resourcetype>\
                 <d:quota-used-bytes>{used}</d:quota-used-bytes>\
                 <d:quota-available-bytes>{free}</d:quota-available-bytes>\
                 <d:getetag>{}</d:getetag>\
                 <oc:permissions>{}</oc:permissions>",
                http_date(entry),
                etag_from_stats(dir_size_cached, dir_nfiles, dir_maxmtime),
                perms_xml(state, shared, entry, true)
            )
        } else {
            let size = fs::metadata(entry).map(|m| m.len()).unwrap_or(0);
            let name = entry.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            format!(
                "<d:getlastmodified>{}</d:getlastmodified>\
                 <d:resourcetype/>\
                 <d:getcontentlength>{size}</d:getcontentlength>\
                 <d:getetag>{}</d:getetag>\
                 <d:getcontenttype>{}</d:getcontenttype>\
                 <oc:permissions>{}</oc:permissions>",
                http_date(entry),
                etag_of(entry),
                guess_mime(&name),
                perms_xml(state, shared, entry, false),
            )
        };
        let props = format!(
            "{props}<oc:favorite>{}</oc:favorite>",
            { let tf = std::time::Instant::now(); let f = favorite_get(state, entry); slow_fav += tf.elapsed().as_millis(); if f { 1 } else { 0 } }
        );
        let t1 = std::time::Instant::now();
        let fid = file_id_of(state, entry);
        slow_fid += t1.elapsed().as_millis();
        // For folders — total content size (recursive), like the real
        // server: the Android client shows oc:size for folders.
        let size = if is_dir { dir_stats_val.unwrap().0 } else { fs::metadata(entry).map(|m| m.len()).unwrap_or(0) };
        // Previews are advertised only for images — /index.php/core/preview can serve those.
        let has_preview = !is_dir
            && matches!(
                entry
                    .extension()
                    .map(|e| e.to_ascii_lowercase().to_string_lossy().into_owned())
                    .as_deref(),
                Some("jpg" | "jpeg" | "png" | "gif" | "webp" | "bmp")
            );
        let mut props = format!(
            "{props}<oc:id>{}</oc:id><oc:fileid>{fid}</oc:fileid><oc:size>{size}</oc:size>\
             <nc:is-encrypted>0</nc:is-encrypted><nc:has-preview>{}</nc:has-preview>\
             <nc:sharees/><oc:owner-id>{user}</oc:owner-id>\
             <oc:owner-display-name>{user}</oc:owner-display-name>",
            crate::util::nc_remote_id(fid),
            if has_preview { "true" } else { "false" }
        );
        // data-fingerprint: only on sync roots (the first entry — target itself).
        if entries.len() > 1 && entry == &entries[0] {
            props.push_str("<oc:data-fingerprint></oc:data-fingerprint>");
        }
        responses.push_str(&format!(
            "<d:response><d:href>{href}</d:href>\
             <d:propstat><d:prop>{props}</d:prop>\
             <d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>"
        ));
    }

    let ms = t_start.elapsed().as_millis();
    if ms > 300 {
        eprintln!(
            "propfind: медленно: {}мс (n={}): stats={}мс quota={}мс fav={}мс fid={}мс",
            ms, entries.len(), slow_stats, slow_quota, slow_fav, slow_fid
        );
    }
    responses
}

/// Early guard: rejects writes into a read-only share before the request body
/// is read. Without it the client uploads the whole (possibly huge) file and
/// only then gets 403 from dav_handler, wasting the transfer time.
pub(crate) async fn share_write_guard(
    State(state): State<AppState>,
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    use axum::extract::Request;
    const WRITE: [&str; 6] = ["PUT", "DELETE", "MKCOL", "PROPPATCH", "MOVE", "COPY"];
    let (parts, body) = req.into_parts();
    let reject = |path: &str, is_dest: bool| {
        WRITE.contains(&parts.method.as_str())
            && check_basic_auth(&parts.headers, &state)
                .map(|u| {
                    resolve_shared(&state, &u, path)
                        .map(|(s, _, phys)| {
                            // Effective permissions for the exact path (a
                            // nested share may grant the write).
                            let rel = phys
                                .strip_prefix(state.user_root(&s.uid_initiator))
                                .map(|p| p.to_string_lossy().replace('\\', "/"))
                                .unwrap_or_default();
                            let mask = if is_dest {
                                4 // creating/moving into the share
                            } else {
                                crate::shares::required_mask(parts.method.as_str(), phys.exists())
                            };
                            crate::shares::effective_perms(&state, &u, &rel) & mask == 0
                        })
                        .unwrap_or(false)
                })
                .unwrap_or(false)
    };
    let mut denied = reject(&path_of(&parts.uri), false);
    if !denied && matches!(parts.method.as_str(), "MOVE" | "COPY") {
        if let Some(d) = parts.headers.get("Destination").and_then(|v| v.to_str().ok()) {
            denied = reject(&parse_destination_path(d), true);
        }
    }
    if denied {
        return StatusCode::FORBIDDEN.into_response();
    }
    let req = Request::from_parts(parts, body);
    next.run(req).await
}
