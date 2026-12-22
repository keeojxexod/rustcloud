//! Nextcloud Notes API: /index.php/apps/notes/api/{v0.2|v1}/...
//! Notes are plain .md/.txt files in the user's folder (Notes/ by default);
//! category = relative subfolder, title = file name without extension.
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use axum::body::Bytes;
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, Uri};
use axum::extract::State;
use axum::response::{IntoResponse, Response};

use crate::index::path_str;
use crate::state::AppState;
use crate::util::*;

const NOTES_DIR: &str = "Notes";
const SUFFIXES: [&str; 3] = ["md", "txt", "markdown"];

/// Notes API router: parses the path /index.php/apps/notes/api/<ver>/<...>.
/// Create per-user Notes folders before the initial index scan, so they are
/// indexed like any other folder and do not produce 403 on first PROPFIND.
pub(crate) fn init_folders(state: &AppState) {
    for root in state.user_roots.values() {
        let _ = fs::create_dir_all(root.join(NOTES_DIR));
    }
}

/// Startup schema. Request handlers never create tables or directories.
pub(crate) fn db_init(state: &AppState) {
    let conn = state.db.lock().unwrap();
    let _ = conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS notes(
             id   INTEGER PRIMARY KEY,
             path TEXT NOT NULL UNIQUE);",
    );
}

pub(crate) async fn router(
    State(state): State<AppState>,
    uri: Uri,
    method: Method,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if method == Method::OPTIONS {
        return StatusCode::OK.into_response();
    }
    let Some(user) = crate::auth::check_basic_auth(&headers, &state) else {
        return crate::auth::unauthorized();
    };
    let root = state.user_root(&user).join(NOTES_DIR);

    let path = url_decode_path(uri.path());
    let api_marker = "/apps/notes/api/";
    let rest = match path.find(api_marker) {
        Some(i) => path[i + api_marker.len()..].trim_matches('/').to_string(),
        None => return fail(StatusCode::BAD_REQUEST),
    };
    let parts: Vec<&str> = rest.split('/').filter(|s| !s.is_empty()).collect();
    let Some(version) = parts.first().copied() else {
        return fail(StatusCode::BAD_REQUEST);
    };
    let v02 = version == "v0.2";

    // Query parameters (exclude, pruneBefore, category).
    let mut query = HashMap::new();
    if let Some(q) = uri.query() {
        for pair in q.split('&') {
            if let Some((k, v)) = pair.split_once('=') {
                query.insert(k.to_string(), url_decode(v));
            }
        }
    }

    match (method.as_str(), parts.get(1).copied(), parts.get(2).copied()) {
        ("GET", Some("settings"), None) => settings_get(),
        ("PUT", Some("settings"), None) => settings_get(),
        (_, Some("notes"), None) => match method {
            Method::GET => list(&state, &user, &root, &headers, &query),
            Method::POST => create(&state, &user, &root, body, v02),
            _ => fail(StatusCode::METHOD_NOT_ALLOWED),
        },
        (_, Some("notes"), Some(id)) => match method {
            Method::GET => get_note(&state, &root, id),
            Method::PUT => update(&state, &root, id, body, v02),
            Method::DELETE => delete(&state, &root, id),
            _ => fail(StatusCode::METHOD_NOT_ALLOWED),
        },
        _ => fail(StatusCode::BAD_REQUEST),
    }
}

fn fail(code: StatusCode) -> Response {
    let body = serde_json::json!({"errorType": "Exception"}).to_string();
    (
        code,
        [
            ("Content-Type", "application/json; charset=utf-8"),
            ("X-Notes-API-Versions", "0.2, 1.3, 1.4"),
        ],
        body,
    )
        .into_response()
}

fn ok_json(v: serde_json::Value, extra: &[(&str, String)]) -> Response {
    let mut resp = (
        [("Content-Type", "application/json; charset=utf-8")],
        v.to_string(),
    )
        .into_response();
    resp.headers_mut().insert(
        "X-Notes-API-Versions",
        HeaderValue::from_static("0.2, 1.3, 1.4"),
    );
    for (k, val) in extra {
        if let (Ok(name), Ok(hv)) = (
            axum::http::HeaderName::from_bytes(k.as_bytes()),
            HeaderValue::from_str(val),
        ) {
            resp.headers_mut().insert(name, hv);
        }
    }
    resp
}

/// All note files of the user (recursive under Notes/).
fn collect_notes(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    collect_dir(root, root, &mut out);
    out.sort();
    out
}

fn collect_dir(base: &Path, dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for e in rd.filter_map(|e| e.ok()) {
        let p = e.path();
        if p.is_dir() {
            if p.file_name().map(|n| n.to_string_lossy().starts_with('.')).unwrap_or(true) {
                continue; // hidden folders (.attachments etc.)
            }
            collect_dir(base, &p, out);
        } else if p
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| SUFFIXES.contains(&e.to_ascii_lowercase().as_str()))
            .unwrap_or(false)
        {
            out.push(p);
        }
    }
}

/// Stable numeric note id: stored in the notes table (path <-> id),
/// survives renames and moves between categories.
/// A file not in the table gets a new id on first access.
fn id_for_path(conn: &rusqlite::Connection, path: &Path) -> u64 {
    let p = path_str(path);
    if let Ok(id) = conn.query_row("SELECT id FROM notes WHERE path = ?1", [&p], |r| r.get::<_, i64>(0)) {
        return id as u64;
    }
    let mut h = std::collections::hash_map::DefaultHasher::new();
    use std::hash::{Hash, Hasher};
    p.hash(&mut h);
    let candidate = h.finish() % 900_000_000_000 + 1;
    let id: i64 = conn
        .query_row(
            "INSERT INTO notes(id, path) VALUES (?1, ?2)
             ON CONFLICT(id) DO NOTHING
             RETURNING id",
            rusqlite::params![candidate as i64, p.as_str()],
            |r| r.get(0),
        )
        .or_else(|_| {
            // id collision — try sequential variants
            for d in 1..1000i64 {
                if let Ok(id) = conn.query_row(
                    "INSERT OR IGNORE INTO notes(id, path) VALUES (?1, ?2) RETURNING id",
                    rusqlite::params![candidate as i64 + d, p.as_str()],
                    |r| r.get(0),
                ) {
                    return Ok(id);
                }
            }
            Err(rusqlite::Error::QueryReturnedNoRows)
        })
        .unwrap_or(candidate as i64);
    id as u64
}

fn note_id(state: &AppState, path: &Path) -> u64 {
    let conn = state.db.lock().unwrap();
    id_for_path(&conn, path)
}

fn path_by_id(state: &AppState, id: &str) -> Option<PathBuf> {
    let id = id.parse::<i64>().ok()?;
    let conn = state.db.lock().unwrap();
    let path: String = conn
        .query_row("SELECT path FROM notes WHERE id = ?1", [id], |r| r.get(0))
        .ok()?;
    let p = PathBuf::from(&path);
    p.exists().then_some(p)
}

fn note_json(state: &AppState, root: &Path, path: &Path, with_content: bool) -> serde_json::Value {
    let (content, modified) = match fs::read_to_string(path) {
        Ok(c) => (c, mtime_secs(path)),
        Err(_) => (String::new(), 0),
    };
    let rel = path.strip_prefix(root).unwrap_or(path).to_string_lossy().replace('\\', "/");
    let (category, file_name) = match rel.rsplit_once('/') {
        Some((cat, f)) => (cat.to_string(), f.to_string()),
        None => (String::new(), rel.clone()),
    };
    let title = file_name
        .rsplit_once('.')
        .map(|(t, _)| t.to_string())
        .unwrap_or(file_name.clone());
    let fav = {
        let conn = state.db.lock().unwrap();
        conn.query_row(
            "SELECT fav FROM favorites WHERE path = ?1",
            [path_str(path)],
            |r| r.get::<_, i64>(0),
        )
        .map(|f| f != 0)
        .unwrap_or(false)
    };
    let etag = content_etag(&content, modified);
    let mut v = serde_json::json!({
        "id": note_id(state, path),
        "title": title,
        "modified": modified,
        "category": category,
        "favorite": fav,
        "readonly": false,
        "etag": etag,
    });
    if with_content {
        v["content"] = serde_json::Value::String(content.clone());
        v["excerpt"] = serde_json::Value::String(excerpt(&content));
    }
    v["error"] = serde_json::Value::Bool(false);
    v["errorType"] = serde_json::Value::String(String::new());
    v
}

fn mtime_secs(path: &Path) -> i64 {
    fs::metadata(path)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn content_etag(content: &str, modified: i64) -> String {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    content.hash(&mut h);
    modified.hash(&mut h);
    format!("{:016x}", h.finish())
}

fn excerpt(content: &str) -> String {
    let text: String = content
        .lines()
        .map(|l| l.trim().trim_start_matches('#').trim())
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let chars: Vec<char> = text.chars().take(100).collect();
    String::from_iter(chars)
}

/// List notes. If-None-Match → 304 if the list ETag is unchanged.
fn list(state: &AppState, user: &str, root: &Path, headers: &HeaderMap, query: &HashMap<String, String>) -> Response {
    let exclude: Vec<String> = query
        .get("exclude")
        .map(|e| e.split(',').map(|s| s.trim().to_string()).collect())
        .unwrap_or_default();
    let prune_before: i64 = query.get("pruneBefore").and_then(|v| v.parse().ok()).unwrap_or(0);
    let with_content = !exclude.iter().any(|e| e == "content");
    let paths = collect_notes(root);
    {
        // clean up note rows whose files have disappeared
        let live: Vec<String> = paths.iter().map(|p| path_str(p)).collect();
        let conn = state.db.lock().unwrap();
        let stale: Vec<String> = conn
            .prepare("SELECT path FROM notes")
            .ok()
            .and_then(|mut stmt| {
                stmt.query_map([], |r| r.get::<_, String>(0))
                    .ok()?
                    .filter_map(|r| r.ok())
                    .filter(|p| !live.contains(p))
                    .collect::<Vec<_>>()
                    .into()
            })
            .unwrap_or_default();
        for p in &stale {
            let _ = conn.execute("DELETE FROM notes WHERE path = ?1", [p.as_str()]);
        }
    }
    let mut notes: Vec<serde_json::Value> = paths
        .iter()
        .map(|p| note_json(state, root, p, with_content))
        .collect();
    // pruneBefore: for notes older than the given time, drop the content
    // (the client already has copies; the server only needs to return metadata).
    if prune_before > 0 {
        for n in &mut notes {
            if n["modified"].as_i64().unwrap_or(0) < prune_before {
                n["content"] = serde_json::Value::Null;
            }
        }
    }
    for n in &mut notes {
        for f in &exclude {
            if let Some(obj) = n.as_object_mut() {
                obj.remove(f);
            }
        }
    }
    // List ETag: hash of all note etags.
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    user.hash(&mut h);
    for n in &notes {
        n["etag"].as_str().unwrap_or("").hash(&mut h);
        n["id"].as_u64().unwrap_or(0).hash(&mut h);
    }
    let list_etag = format!("\"{:016x}\"", h.finish());
    if headers
        .get("If-None-Match")
        .and_then(|v| v.to_str().ok())
        .map(|v| v.split(',').any(|t| t.trim() == list_etag))
        .unwrap_or(false)
    {
        let mut resp = StatusCode::NOT_MODIFIED.into_response();
        resp.headers_mut().insert("ETag", HeaderValue::from_str(&list_etag).unwrap());
        return resp;
    }
    ok_json(
        serde_json::Value::Array(notes),
        &[("ETag", list_etag.clone())],
    )
}

fn get_note(state: &AppState, root: &Path, id: &str) -> Response {
    let Some(path) = path_by_id(state, id) else {
        return fail(StatusCode::NOT_FOUND);
    };
    let mut v = note_json(state, root, &path, true);
    let etag = v["etag"].as_str().unwrap_or("").to_string();
    ok_json(v, &[("ETag", etag)])
}


fn parse_body(body: &Bytes) -> serde_json::Value {
    serde_json::from_slice::<serde_json::Value>(&body)
        .unwrap_or(serde_json::Value::Null)
}

fn sanitize_component(s: &str) -> String {
    let s: String = s
        .chars()
        .filter(|c| !matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|'))
        .collect();
    let s = s.trim();
    if s.is_empty() {
        "Untitled".to_string()
    } else {
        s.to_string()
    }
}

/// Create a note (POST). v0.2 — title from the first line of content.
fn create(state: &AppState, user: &str, root: &Path, body: Bytes, v02: bool) -> Response {
    let b = parse_body(&body);
    let content = b["content"].as_str().unwrap_or("").to_string();
    let title = if v02 {
        content
            .lines()
            .find(|l| !l.trim().is_empty())
            .map(|l| l.trim().trim_start_matches('#').trim().to_string())
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| "New note".to_string())
    } else {
        b["title"].as_str().unwrap_or("New note").to_string()
    };
    let category = b["category"].as_str().unwrap_or("").trim().to_string();
    let favorite = b["favorite"].as_bool().unwrap_or(false);

    let mut dir = root.to_path_buf();
    for part in category.split('/').filter(|p| !p.is_empty()) {
        dir.push(sanitize_component(part));
    }
    let _ = fs::create_dir_all(&dir);

    // File: <title>.md; on collision — <title>-<id>.md
    let base = sanitize_component(&title);
    let mut path = dir.join(format!("{base}.md"));
    let mut i = 0u32;
    let tmp_id = std::process::id() as u64;
    while path.exists() {
        i += 1;
        path = dir.join(format!("{base}-{tmp_id}-{i}.md"));
    }
    if fs::write(&path, &content).is_err() {
        return fail(StatusCode::INTERNAL_SERVER_ERROR);
    }
    {
        let conn = state.db.lock().unwrap();
        id_for_path(&conn, &path);
    }
    if favorite {
        let conn = state.db.lock().unwrap();
        let _ = conn.execute(
            "INSERT OR REPLACE INTO favorites(path, fav) VALUES (?1, 1)",
            [path_str(&path)],
        );
    }
    let v = note_json(state, root, &path, true);
    let mut resp = ok_json(v, &[]);
    *resp.status_mut() = StatusCode::CREATED;
    resp
}

/// Update a note (PUT): content, title (rename), category (move), favorite.
fn update(state: &AppState, root: &Path, id: &str, body: Bytes, _v02: bool) -> Response {
    let Some(mut path) = path_by_id(state, id) else {
        return fail(StatusCode::NOT_FOUND);
    };
    let b = parse_body(&body);

    // content
    if let Some(c) = b["content"].as_str() {
        if fs::write(&path, c).is_err() {
            return fail(StatusCode::INTERNAL_SERVER_ERROR);
        }
    }
    // modified: set the file's mtime
    if let Some(m) = b["modified"].as_i64() {
        if m > 0 {
            let t = std::fs::FileTimes::new()
                .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(m as u64));
            if let Ok(f) = fs::OpenOptions::new().append(true).open(&path) {
                let _ = f.set_times(t);
            }
        }
    }
    // favorite
    if let Some(f) = b["favorite"].as_bool() {
        let conn = state.db.lock().unwrap();
        let _ = conn.execute(
            "INSERT OR REPLACE INTO favorites(path, fav) VALUES (?1, ?2)",
            rusqlite::params![path_str(&path), f as i64],
        );
    }
    // title / category: move the file
    let cur_rel = path.strip_prefix(root).unwrap_or(&path).to_string_lossy().replace('\\', "/");
    let (cur_cat, cur_name) = match cur_rel.rsplit_once('/') {
        Some((c, n)) => (c.to_string(), n.to_string()),
        None => (String::new(), cur_rel.clone()),
    };
    let new_cat = b["category"].as_str().map(|s| s.trim().to_string()).unwrap_or(cur_cat.clone());
    let new_title = b["title"].as_str().map(|s| s.trim().to_string());
    if new_title.is_some() || new_cat != cur_cat {
        let title = new_title.unwrap_or_else(|| {
            cur_name.rsplit_once('.').map(|(t, _)| t.to_string()).unwrap_or(cur_name.clone())
        });
        let ext = cur_name.rsplit_once('.').map(|(_, e)| e.to_string()).unwrap_or_else(|| "md".into());
        let mut dir = root.to_path_buf();
        for part in new_cat.split('/').filter(|p| !p.is_empty()) {
            dir.push(sanitize_component(part));
        }
        let _ = fs::create_dir_all(&dir);
        let target = dir.join(format!("{}.{}", sanitize_component(&title), ext));
        if target != path {
            if target.exists() {
                return fail(StatusCode::CONFLICT);
            }
            if fs::rename(&path, &target).is_err() {
                return fail(StatusCode::INTERNAL_SERVER_ERROR);
            }
            {
                let conn = state.db.lock().unwrap();
                let _ = conn.execute(
                    "UPDATE notes SET path = ?1 WHERE path = ?2",
                    rusqlite::params![path_str(&target), path_str(&path)],
                );
            }
            // remove now-empty category folders
            let mut d = path.parent().map(Path::to_path_buf);
            while let Some(dir) = d {
                if dir == root || fs::read_dir(&dir).map(|mut r| r.next().is_some()).unwrap_or(true) {
                    break;
                }
                let _ = fs::remove_dir(&dir);
                d = dir.parent().map(Path::to_path_buf);
            }
            // move the favorite along with the file
            let conn = state.db.lock().unwrap();
            let was_fav: i64 = conn
                .query_row("SELECT fav FROM favorites WHERE path = ?1", [path_str(&path)], |r| r.get(0))
                .unwrap_or(0);
            let _ = conn.execute("DELETE FROM favorites WHERE path = ?1", [path_str(&path)]);
            if was_fav != 0 {
                let _ = conn.execute(
                    "INSERT OR REPLACE INTO favorites(path, fav) VALUES (?1, 1)",
                    [path_str(&target)],
                );
            }
            path = target;
        }
    }
    let v = note_json(state, root, &path, true);
    ok_json(v, &[])
}

fn delete(state: &AppState, root: &Path, id: &str) -> Response {
    let Some(path) = path_by_id(state, id) else {
        return fail(StatusCode::NOT_FOUND);
    };
    if fs::remove_file(&path).is_err() {
        return fail(StatusCode::NOT_FOUND);
    }
    let conn = state.db.lock().unwrap();
    let _ = conn.execute("DELETE FROM favorites WHERE path = ?1", [path_str(&path)]);
    let _ = conn.execute("DELETE FROM notes WHERE path = ?1", [path_str(&path)]);
    ok_json(serde_json::json!([]), &[])
}

fn settings_get() -> Response {
    ok_json(
        serde_json::json!({
            "notesPath": NOTES_DIR,
            "fileSuffix": ".md",
            "noteMode": "0",
        }),
        &[],
    )
}
