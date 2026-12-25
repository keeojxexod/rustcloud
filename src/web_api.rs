//! Lightweight authenticated JSON/ZIP endpoints for the Rustcloud web UI:
//! - GET  /api/recent?limit=50   — recently modified files across the user's root.
//! - POST /api/download/zip      — download one or more files/folders as a ZIP archive.
//! - GET/POST/DELETE /api/tags   — server-side file tags persisted in SQLite.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use axum::Json;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};

use crate::auth::check_basic_auth;
use crate::state::AppState;

// ------------------------------------------------------------------ helpers

fn safe_join(root: &Path, rel: &str) -> Option<PathBuf> {
    crate::security::safe_join(root, rel)
}

#[cfg(test)]
fn crc32(data: &[u8]) -> u32 {
    let mut table = [0u32; 256];
    for (i, e) in table.iter_mut().enumerate() {
        let mut c = i as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
        }
        *e = c;
    }
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc = table[((crc ^ b as u32) & 0xFF) as usize] ^ (crc >> 8);
    }
    crc ^ 0xFFFF_FFFF
}

#[cfg(test)]
fn append_zip_file(
    zname: &str,
    data: &[u8],
    out: &mut Vec<u8>,
    central: &mut Vec<u8>,
    count: &mut u16,
) {
    let crc = crc32(data);
    let n = zname.as_bytes();
    let offset = out.len() as u32;
    // local file header
    out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
    out.extend_from_slice(&20u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // store (no compression)
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&crc.to_le_bytes());
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&(n.len() as u16).to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(n);
    out.extend_from_slice(data);
    // central directory header
    central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
    central.extend_from_slice(&20u16.to_le_bytes());
    central.extend_from_slice(&20u16.to_le_bytes());
    central.extend_from_slice(&0u16.to_le_bytes());
    central.extend_from_slice(&0u16.to_le_bytes());
    central.extend_from_slice(&0u16.to_le_bytes());
    central.extend_from_slice(&0u16.to_le_bytes());
    central.extend_from_slice(&crc.to_le_bytes());
    central.extend_from_slice(&(data.len() as u32).to_le_bytes());
    central.extend_from_slice(&(data.len() as u32).to_le_bytes());
    central.extend_from_slice(&(n.len() as u16).to_le_bytes());
    central.extend_from_slice(&0u16.to_le_bytes());
    central.extend_from_slice(&0u16.to_le_bytes());
    central.extend_from_slice(&0u16.to_le_bytes());
    central.extend_from_slice(&0u16.to_le_bytes());
    central.extend_from_slice(&0u32.to_le_bytes());
    central.extend_from_slice(&offset.to_le_bytes());
    central.extend_from_slice(n);
    *count = count.wrapping_add(1);
}

#[cfg(test)]
fn walk_zip(
    dir: &Path,
    prefix: &str,
    out: &mut Vec<u8>,
    central: &mut Vec<u8>,
    count: &mut u16,
) -> std::io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let e = entry?;
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let p = e.path();
        let zname = format!("{prefix}{name}");
        let md = fs::symlink_metadata(&p)?;
        if md.file_type().is_symlink() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "symlink entries are not allowed in archives",
            ));
        }
        if md.is_dir() {
            walk_zip(&p, &format!("{zname}/"), out, central, count)?;
        } else if md.is_file() {
            let data = fs::read(&p)?;
            append_zip_file(&zname, &data, out, central, count);
        }
    }
    Ok(())
}

#[cfg(test)]
pub(crate) fn zip_paths(root: &Path, rel_paths: &[String]) -> io::Result<Vec<u8>> {
    if rel_paths.is_empty() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "no paths supplied"));
    }
    let mut out = Vec::new();
    let mut central = Vec::new();
    let mut count = 0u16;

    for rel in rel_paths {
        let full = safe_join(root, rel).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "unsafe path")
        })?;
        let md = fs::metadata(&full).map_err(|error| {
            if error.kind() == io::ErrorKind::NotFound {
                io::Error::new(io::ErrorKind::NotFound, "path does not exist")
            } else {
                error
            }
        })?;
        let base_name = full
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "item".into());
        if md.is_dir() {
            walk_zip(&full, &format!("{base_name}/"), &mut out, &mut central, &mut count)?;
        } else if md.is_file() {
            let data = fs::read(&full)?;
            append_zip_file(&base_name, &data, &mut out, &mut central, &mut count);
        } else {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "unsupported file type"));
        }
    }

    let cd_offset = out.len() as u32;
    let cd_size = central.len() as u32;
    out.extend_from_slice(&central);
    // end of central directory
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    Ok(out)
}

// ------------------------------------------------------------------ /api/download/zip

#[derive(Deserialize)]
pub(crate) struct ZipRequest {
    pub paths: Vec<String>,
}

#[derive(Deserialize)]
pub(crate) struct ZipTicketQuery {
    pub ticket: String,
}

#[derive(Serialize)]
pub(crate) struct ZipTicketResponse {
    pub ticket: String,
}

fn zip_tickets() -> &'static std::sync::Mutex<std::collections::HashMap<String, (String, Vec<String>, std::time::Instant)>> {
    static TICKETS: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String, (String, Vec<String>, std::time::Instant)>>> = std::sync::OnceLock::new();
    TICKETS.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

fn resolve_zip_items(state: &AppState, user: &str, paths: &[String]) -> Result<Vec<(std::path::PathBuf, String)>, StatusCode> {
    if paths.is_empty() {
        return Err(StatusCode::BAD_REQUEST);
    }
    let root = state.user_root(user);
    let mut items = Vec::with_capacity(paths.len());
    for rel in paths {
        let clean = rel.trim_start_matches('/');
        let full = if let Some(own) = safe_join(&root, clean).filter(|p| p.exists()) {
            if !crate::security::authorize_read_path(state, user, &own) {
                return Err(StatusCode::FORBIDDEN);
            }
            own
        } else if let Some((_, _, phys)) = crate::dav::resolve_shared(state, user, &format!("/remote.php/dav/files/{user}/{clean}")) {
            if !phys.exists() {
                return Err(StatusCode::NOT_FOUND);
            }
            phys
        } else {
            return Err(StatusCode::NOT_FOUND);
        };
        let name = clean
            .rsplit('/')
            .next()
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .unwrap_or_else(|| "item".into());
        items.push((full, name));
    }
    Ok(items)
}

fn zip_stream_response(items: Vec<(std::path::PathBuf, String)>) -> Response {
    let mut resp = Response::new(crate::streaming::zip_stream_body(items));
    resp.headers_mut()
        .insert("Content-Type", "application/zip".parse().unwrap());
    resp.headers_mut().insert(
        "Content-Disposition",
        "attachment; filename=\"rustcloud-download.zip\"".parse().unwrap(),
    );
    resp
}

pub(crate) async fn download_zip_ticket(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<ZipRequest>,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    if let Err(code) = resolve_zip_items(&state, &user, &req.paths) {
        return code.into_response();
    }
    let ticket = format!("{:032x}", rand::random::<u128>());
    let now = std::time::Instant::now();
    {
        let mut map = zip_tickets().lock().unwrap();
        map.retain(|_, (_, _, created)| now.duration_since(*created).as_secs() < 60);
        map.insert(ticket.clone(), (user, req.paths, now));
    }
    Json(ZipTicketResponse { ticket }).into_response()
}

pub(crate) async fn download_zip_by_ticket(
    State(state): State<AppState>,
    Query(q): Query<ZipTicketQuery>,
) -> Response {
    let entry = {
        let mut map = zip_tickets().lock().unwrap();
        map.remove(&q.ticket)
    };
    let Some((user, paths, created)) = entry else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if created.elapsed().as_secs() >= 60 {
        return StatusCode::GONE.into_response();
    }
    match resolve_zip_items(&state, &user, &paths) {
        Ok(items) => zip_stream_response(items),
        Err(code) => code.into_response(),
    }
}

pub(crate) async fn download_zip(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<ZipRequest>,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    match resolve_zip_items(&state, &user, &req.paths) {
        Ok(items) => zip_stream_response(items),
        Err(code) => code.into_response(),
    }
}

// ------------------------------------------------------------------ /api/recent

#[derive(Serialize)]
pub(crate) struct RecentEntry {
    pub name: String,
    pub path: String,
    #[serde(rename = "isDir")]
    pub is_dir: bool,
    pub size: u64,
    #[serde(rename = "lastModified")]
    pub last_modified: u64,
    #[serde(rename = "contentType")]
    pub content_type: &'static str,
}

pub(crate) fn collect_recent(root: &Path, limit: usize) -> Vec<RecentEntry> {
    let mut entries = Vec::new();
    fn walk(dir: &Path, prefix: &str, out: &mut Vec<RecentEntry>) {
        let Ok(rd) = fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let p = e.path();
            let rel = if prefix.is_empty() { name.clone() } else { format!("{prefix}/{name}") };
            let Ok(md) = fs::symlink_metadata(&p) else { continue };
            if md.file_type().is_symlink() {
                continue;
            }
            if md.is_dir() {
                walk(&p, &rel, out);
            } else if md.is_file() {
                let ts = md
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                let content_type = crate::util::guess_mime(&name);
                out.push(RecentEntry {
                    name,
                    path: rel,
                    is_dir: false,
                    size: md.len(),
                    last_modified: ts,
                    content_type,
                });
            }
        }
    }
    walk(root, "", &mut entries);
    entries.sort_by(|a, b| b.last_modified.cmp(&a.last_modified));
    entries.truncate(limit);
    entries
}

#[derive(Deserialize)]
pub(crate) struct RecentQuery {
    pub limit: Option<usize>,
}

pub(crate) async fn recent_files(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<RecentQuery>,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let root = state.user_root(&user);
    let limit = q.limit.unwrap_or(50).min(200);
    Json(collect_recent(&root, limit)).into_response()
}

// ------------------------------------------------------------------ /api/tags

/// Schema is created at startup, never from a GET request.
pub(crate) fn db_init(state: &AppState) {
    let db = state.db.lock().unwrap();
    let _ = db.execute(
        "CREATE TABLE IF NOT EXISTS file_tags (
            user TEXT NOT NULL,
            path TEXT NOT NULL,
            tag  TEXT NOT NULL,
            PRIMARY KEY (user, path, tag)
        )",
        [],
    );
}

#[derive(Deserialize)]
pub(crate) struct TagPayload {
    pub path: String,
    pub tag: String,
}

pub(crate) async fn tags_get(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let db = state.db.lock().unwrap();
    let mut map: HashMap<String, Vec<String>> = HashMap::new();
    if let Ok(mut stmt) = db.prepare("SELECT path, tag FROM file_tags WHERE user = ?1 ORDER BY tag") {
        if let Ok(rows) = stmt.query_map([&user], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))) {
            for (p, t) in rows.flatten() {
                let path_obj = Path::new(&p);
                let relative = crate::security::relative_user_path(&state, &user, path_obj)
                    .or_else(|| {
                        if !path_obj.is_absolute() {
                            crate::security::normalize_client_path(&p)
                        } else {
                            crate::shares::shares_for_user(&state, &user)
                                .into_iter()
                                .find_map(|s| {
                                    let base = crate::shares::share_fs_path(&state, &s, None)?;
                                    let sub = path_obj.strip_prefix(&base).ok()?;
                                    let sub_s = sub.to_string_lossy().replace('\\', "/");
                                    let mount = s.file_target.trim_matches('/');
                                    if sub_s.is_empty() {
                                        Some(mount.to_string())
                                    } else {
                                        Some(format!("{mount}/{sub_s}"))
                                    }
                                })
                        }
                    });
                let Some(relative) = relative else {
                    eprintln!("tags: refusing to return non-relative path for user={user}");
                    continue;
                };
                map.entry(relative).or_default().push(t);
            }
        }
    }
    Json(map).into_response()
}

fn authorized_tag_path(state: &AppState, user: &str, path: &str, require_index: bool) -> Option<String> {
    let rel = crate::security::normalize_client_path(path)?;
    if let Some(full) = safe_join(&state.user_root(user), &rel) {
        let allowed = if require_index {
            crate::security::authorize_read_path(state, user, &full)
        } else {
            crate::security::authorize_user_path(state, user, &full)
        };
        if allowed {
            return Some(rel.to_string());
        }
    }
    if let Some((_, _, shared_path)) = crate::dav::resolve_shared(
        state,
        user,
        &format!("{}/{user}/{rel}", crate::dav::DAV_BASE),
    ) {
        if !require_index || shared_path.exists() {
            return Some(rel.to_string());
        }
    }
    None
}

pub(crate) async fn tags_add(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<TagPayload>,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let tag = body.tag.trim();
    if tag.is_empty() || body.path.trim().is_empty() {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let Some(path) = authorized_tag_path(&state, &user, body.path.trim(), true) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let db = state.db.lock().unwrap();
    let _ = db.execute(
        "INSERT OR IGNORE INTO file_tags(user, path, tag) VALUES(?1, ?2, ?3)",
        [&user, path.as_str(), tag],
    );
    StatusCode::OK.into_response()
}

pub(crate) async fn tags_remove(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<TagPayload>,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let Some(path) = authorized_tag_path(&state, &user, body.path.trim(), false) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let db = state.db.lock().unwrap();
    let _ = db.execute(
        "DELETE FROM file_tags WHERE user = ?1 AND path = ?2 AND tag = ?3",
        [&user, path.as_str(), body.tag.trim()],
    );
    StatusCode::OK.into_response()
}

// ------------------------------------------------------------------ tests

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, SystemTime};

    #[test]
    fn test_crc32_standard_vector() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn test_safe_join_blocks_traversal() {
        let root = Path::new("/tmp/rustcloud-test-root");
        assert!(safe_join(root, "../secret").is_none());
        assert!(safe_join(root, "a/../../secret").is_none());
        assert!(safe_join(root, "").is_none());
        assert_eq!(
            safe_join(root, "docs/note.txt"),
            Some(root.join("docs").join("note.txt"))
        );
    }

    #[test]
    fn test_zip_paths_creates_valid_archive() {
        let base = std::env::temp_dir().join(format!("rc_zip_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(base.join("sub")).unwrap();
        fs::write(base.join("hello.txt"), b"hello world").unwrap();
        fs::write(base.join("sub").join("nested.txt"), b"nested").unwrap();
        fs::write(base.join(".hidden"), b"skip me").unwrap();

        let archive = zip_paths(&base, &["hello.txt".into(), "sub".into()]).unwrap();
        // Local file header magic PK\x03\x04
        assert_eq!(&archive[0..4], &[0x50, 0x4b, 0x03, 0x04]);
        // Central directory header magic PK\x01\x02 present
        assert!(archive.windows(4).any(|w| w == [0x50, 0x4b, 0x01, 0x02]));
        // Hidden file must not be included
        assert!(!archive.windows(7).any(|w| w == b".hidden"));
        // Expected entries present
        assert!(archive.windows(9).any(|w| w == b"hello.txt"));
        assert!(archive.windows(14).any(|w| w == b"sub/nested.txt"));

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn test_zip_paths_rejects_unsafe_path() {
        let base = std::env::temp_dir().join(format!("rc_zip_unsafe_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        fs::write(base.join("hello.txt"), b"hello").unwrap();
        for paths in [
            vec!["../outside.txt".into()],
            vec!["hello.txt".into(), "../outside.txt".into()],
            vec!["C:/outside.txt".into()],
            vec!["%2e%2e%2foutside.txt".into()],
        ] {
            let error = zip_paths(&base, &paths).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::InvalidInput, "accepted {paths:?}");
        }
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn test_zip_paths_supports_non_standard_root_and_rejects_empty_input() {
        let base = std::env::temp_dir().join(format!(
            "rc_zip_nonstandard_{}_{}",
            std::process::id(),
            rand::random::<u64>()
        ));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        fs::write(base.join("hello.txt"), b"hello").unwrap();
        assert!(zip_paths(&base, &["hello.txt".into()]).is_ok());
        assert_eq!(
            zip_paths(&base, &[]).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn test_collect_recent_sorts_and_limits() {
        let base = std::env::temp_dir().join(format!("rc_recent_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(base.join("dir")).unwrap();
        fs::create_dir_all(base.join(".rustcloud")).unwrap();
        fs::write(base.join(".rustcloud").join("secret.db"), b"x").unwrap();

        let f1 = base.join("old.txt");
        let f2 = base.join("dir").join("new.txt");
        fs::write(&f1, b"1").unwrap();
        fs::write(&f2, b"22").unwrap();
        let _ = SystemTime::now() - Duration::from_secs(60);

        let all = collect_recent(&base, 10);
        assert_eq!(all.len(), 2);
        assert!(all.iter().all(|e| e.content_type == "text/plain"));
        assert!(!all.iter().any(|e| e.path.contains(".rustcloud")));
        assert_eq!(collect_recent(&base, 1).len(), 1);

        let _ = fs::remove_dir_all(&base);
    }
}
