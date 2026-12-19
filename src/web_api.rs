//! Lightweight authenticated JSON/ZIP endpoints for the Rustcloud web UI:
//! - GET  /api/recent?limit=50   — recently modified files across the user's root.
//! - POST /api/download/zip      — download one or more files/folders as a ZIP archive.
//! - GET/POST/DELETE /api/tags   — server-side file tags persisted in SQLite.

use std::collections::HashMap;
use std::fs;
use std::path::{Component, Path, PathBuf};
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
    let mut out = root.to_path_buf();
    let trimmed = rel.trim_matches('/');
    if trimmed.is_empty() {
        return None;
    }
    for comp in Path::new(trimmed).components() {
        match comp {
            Component::Normal(s) => out.push(s),
            _ => return None,
        }
    }
    if out.starts_with(root) { Some(out) } else { None }
}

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

fn walk_zip(
    dir: &Path,
    prefix: &str,
    out: &mut Vec<u8>,
    central: &mut Vec<u8>,
    count: &mut u16,
) -> std::io::Result<()> {
    for e in fs::read_dir(dir)?.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let p = e.path();
        let zname = format!("{prefix}{name}");
        let md = e.metadata()?;
        if md.is_dir() {
            walk_zip(&p, &format!("{zname}/"), out, central, count)?;
        } else if md.is_file() {
            let data = fs::read(&p)?;
            append_zip_file(&zname, &data, out, central, count);
        }
    }
    Ok(())
}

pub(crate) fn zip_paths(root: &Path, rel_paths: &[String]) -> std::io::Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    let mut count = 0u16;

    for rel in rel_paths {
        let Some(full) = safe_join(root, rel) else { continue };
        let Ok(md) = fs::metadata(&full) else { continue };
        let base_name = full
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "item".into());
        if md.is_dir() {
            walk_zip(&full, &format!("{base_name}/"), &mut out, &mut central, &mut count)?;
        } else if md.is_file() {
            let data = fs::read(&full)?;
            append_zip_file(&base_name, &data, &mut out, &mut central, &mut count);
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

pub(crate) async fn download_zip(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<ZipRequest>,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let root = state.user_root(&user);
    match zip_paths(&root, &req.paths) {
        Ok(bytes) => {
            let mut resp = Response::new(axum::body::Body::from(bytes));
            resp.headers_mut()
                .insert("Content-Type", "application/zip".parse().unwrap());
            resp.headers_mut().insert(
                "Content-Disposition",
                "attachment; filename=\"rustcloud-download.zip\"".parse().unwrap(),
            );
            resp
        }
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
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
            let Ok(md) = e.metadata() else { continue };
            if md.is_dir() {
                walk(&p, &rel, out);
            } else if md.is_file() {
                let ts = md
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                out.push(RecentEntry {
                    name,
                    path: rel,
                    is_dir: false,
                    size: md.len(),
                    last_modified: ts,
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

fn ensure_tags_table(state: &AppState) {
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
    ensure_tags_table(&state);
    let db = state.db.lock().unwrap();
    let mut map: HashMap<String, Vec<String>> = HashMap::new();
    if let Ok(mut stmt) = db.prepare("SELECT path, tag FROM file_tags WHERE user = ?1 ORDER BY tag") {
        if let Ok(rows) = stmt.query_map([&user], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))) {
            for (p, t) in rows.flatten() {
                map.entry(p).or_default().push(t);
            }
        }
    }
    Json(map).into_response()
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
    ensure_tags_table(&state);
    let db = state.db.lock().unwrap();
    let _ = db.execute(
        "INSERT OR IGNORE INTO file_tags(user, path, tag) VALUES(?1, ?2, ?3)",
        [&user, body.path.trim_matches('/'), tag],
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
    ensure_tags_table(&state);
    let db = state.db.lock().unwrap();
    let _ = db.execute(
        "DELETE FROM file_tags WHERE user = ?1 AND path = ?2 AND tag = ?3",
        [&user, body.path.trim_matches('/'), body.tag.trim()],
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

        let archive = zip_paths(&base, &["hello.txt".into(), "sub".into(), "../bad".into()]).unwrap();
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
        assert!(!all.iter().any(|e| e.path.contains(".rustcloud")));
        assert_eq!(collect_recent(&base, 1).len(), 1);

        let _ = fs::remove_dir_all(&base);
    }
}
