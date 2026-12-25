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
    let _ = server_start_time();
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
    let _ = db.execute(
        "CREATE TABLE IF NOT EXISTS user_tags (
            id    INTEGER PRIMARY KEY AUTOINCREMENT,
            user  TEXT NOT NULL,
            name  TEXT NOT NULL,
            color TEXT NOT NULL DEFAULT '',
            UNIQUE(user, name)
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
        "INSERT OR IGNORE INTO user_tags(user, name) VALUES(?1, ?2)",
        [&user, tag],
    );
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

// ------------------------------------------------------------------ /api/app-passwords & /api/qr-login

#[derive(Deserialize)]
pub(crate) struct AppPasswordCreateReq {
    #[serde(default)]
    pub name: String,
}

#[derive(Serialize)]
pub(crate) struct AppPasswordCreateResp {
    pub id: String,
    pub name: String,
    pub token: String,
    #[serde(rename = "ncLoginUri")]
    pub nc_login_uri: String,
}

pub(crate) async fn app_passwords_list(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    Json(crate::auth::list_app_passwords(&state, &user)).into_response()
}

pub(crate) async fn app_passwords_create(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: axum::http::Uri,
    Json(req): Json<AppPasswordCreateReq>,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let name = if req.name.trim().is_empty() {
        "Mobile app".to_string()
    } else {
        req.name.trim().chars().take(64).collect()
    };
    let (id, token) = crate::auth::create_app_password(&state, &user, &name);
    let base = crate::util::public_base_url(&state, &headers, &uri);
    let nc_login_uri = format!("nc://login/server:{base}&user:{user}&password:{token}");
    Json(AppPasswordCreateResp {
        id,
        name,
        token,
        nc_login_uri,
    })
    .into_response()
}

pub(crate) async fn app_passwords_delete(
    State(state): State<AppState>,
    headers: HeaderMap,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    if crate::auth::revoke_app_password(&state, &user, &id) {
        StatusCode::NO_CONTENT.into_response()
    } else {
        StatusCode::NOT_FOUND.into_response()
    }
}

enum QrSessionState {
    Pending,
    Approved { user: String, token: String },
}

struct QrSession {
    secret: String,
    created: std::time::Instant,
    state: QrSessionState,
}

const QR_LOGIN_TTL_SECS: u64 = 180;
const QR_LOGIN_MAX_SESSIONS: usize = 512;

fn qr_sessions() -> &'static std::sync::Mutex<std::collections::HashMap<String, QrSession>> {
    static SESSIONS: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String, QrSession>>> =
        std::sync::OnceLock::new();
    SESSIONS.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

#[derive(Serialize)]
pub(crate) struct QrStartResp {
    pub token: String,
    pub secret: String,
    #[serde(rename = "confirmUrl")]
    pub confirm_url: String,
    #[serde(rename = "expiresIn")]
    pub expires_in: u64,
}

#[derive(Deserialize)]
pub(crate) struct QrPollReq {
    pub token: String,
    pub secret: String,
}

#[derive(Deserialize)]
pub(crate) struct QrConfirmReq {
    pub token: String,
}

pub(crate) async fn qr_login_start(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: axum::http::Uri,
) -> Response {
    let token = format!("{:032x}", rand::random::<u128>());
    let secret = format!("{:032x}", rand::random::<u128>());
    let now = std::time::Instant::now();
    {
        let mut map = qr_sessions().lock().unwrap();
        map.retain(|_, s| now.duration_since(s.created).as_secs() < QR_LOGIN_TTL_SECS);
        if map.len() >= QR_LOGIN_MAX_SESSIONS {
            return StatusCode::TOO_MANY_REQUESTS.into_response();
        }
        map.insert(
            token.clone(),
            QrSession {
                secret: secret.clone(),
                created: now,
                state: QrSessionState::Pending,
            },
        );
    }
    let base = crate::util::public_base_url(&state, &headers, &uri);
    let confirm_url = format!("{base}/#/qr-confirm?token={token}");
    Json(QrStartResp {
        token,
        secret,
        confirm_url,
        expires_in: QR_LOGIN_TTL_SECS,
    })
    .into_response()
}

pub(crate) async fn qr_login_poll(Json(req): Json<QrPollReq>) -> Response {
    let mut map = qr_sessions().lock().unwrap();
    let now = std::time::Instant::now();
    map.retain(|_, s| now.duration_since(s.created).as_secs() < QR_LOGIN_TTL_SECS);
    let Some(entry) = map.get(&req.token) else {
        return (StatusCode::NOT_FOUND, Json(serde_json::json!({ "status": "expired" }))).into_response();
    };
    if !crate::auth::constant_time_eq(entry.secret.as_bytes(), req.secret.as_bytes()) {
        return StatusCode::FORBIDDEN.into_response();
    }
    match &entry.state {
        QrSessionState::Pending => Json(serde_json::json!({ "status": "pending" })).into_response(),
        QrSessionState::Approved { .. } => {
            let Some(consumed) = map.remove(&req.token) else {
                return StatusCode::NOT_FOUND.into_response();
            };
            if let QrSessionState::Approved { user, token } = consumed.state {
                Json(serde_json::json!({
                    "status": "approved",
                    "user": user,
                    "token": token,
                }))
                .into_response()
            } else {
                StatusCode::INTERNAL_SERVER_ERROR.into_response()
            }
        }
    }
}

pub(crate) async fn qr_login_confirm(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<QrConfirmReq>,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let mut map = qr_sessions().lock().unwrap();
    let now = std::time::Instant::now();
    map.retain(|_, s| now.duration_since(s.created).as_secs() < QR_LOGIN_TTL_SECS);
    let Some(entry) = map.get_mut(&req.token) else {
        return (StatusCode::NOT_FOUND, Json(serde_json::json!({ "error": "QR session expired or not found" }))).into_response();
    };
    if !matches!(entry.state, QrSessionState::Pending) {
        return (StatusCode::CONFLICT, Json(serde_json::json!({ "error": "QR session already used" }))).into_response();
    }
    let (_, app_token) = crate::auth::create_app_password(&state, &user, "Web QR login");
    entry.state = QrSessionState::Approved {
        user: user.clone(),
        token: app_token,
    };
    Json(serde_json::json!({ "ok": true, "user": user })).into_response()
}

// ------------------------------------------------------------------ /api/server-info

fn server_start_time() -> std::time::Instant {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    *START.get_or_init(std::time::Instant::now)
}

#[cfg(target_os = "linux")]
fn process_rss_bytes() -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            let kb: u64 = rest.split_whitespace().next()?.parse().ok()?;
            return Some(kb * 1024);
        }
    }
    None
}

#[cfg(windows)]
fn process_rss_bytes() -> Option<u64> {
    #[repr(C)]
    #[allow(non_snake_case)]
    struct ProcessMemoryCounters {
        cb: u32,
        PageFaultCount: u32,
        PeakWorkingSetSize: usize,
        WorkingSetSize: usize,
        QuotaPeakPagedPoolUsage: usize,
        QuotaPagedPoolUsage: usize,
        QuotaPeakNonPagedPoolUsage: usize,
        QuotaNonPagedPoolUsage: usize,
        PagefileUsage: usize,
        PeakPagefileUsage: usize,
    }
    extern "system" {
        fn GetCurrentProcess() -> isize;
        fn K32GetProcessMemoryInfo(
            process: isize,
            ppsmemCounters: *mut ProcessMemoryCounters,
            cb: u32,
        ) -> i32;
    }
    let mut pmc: ProcessMemoryCounters = unsafe { std::mem::zeroed() };
    pmc.cb = std::mem::size_of::<ProcessMemoryCounters>() as u32;
    let ok = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut pmc, pmc.cb) };
    if ok != 0 {
        Some(pmc.WorkingSetSize as u64)
    } else {
        None
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
fn process_rss_bytes() -> Option<u64> {
    None
}

pub(crate) async fn server_info(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if check_basic_auth(&headers, &state).is_none() {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let uptime_seconds = server_start_time().elapsed().as_secs();
    let memory_rss_bytes = process_rss_bytes();
    let disk_free_bytes = fs2::available_space(&state.data_dir).ok();
    let disk_total_bytes = fs2::total_space(&state.data_dir).ok();
    let (files_count, folders_count): (i64, i64) = {
        let db = state.db.lock().unwrap();
        let f = db
            .query_row("SELECT COUNT(*) FROM files", [], |r| r.get(0))
            .unwrap_or(0);
        let d = db
            .query_row("SELECT COUNT(*) FROM dirs", [], |r| r.get(0))
            .unwrap_or(0);
        (f, d)
    };
    Json(serde_json::json!({
        "appVersion": env!("CARGO_PKG_VERSION"),
        "nextcloudCompat": crate::state::VERSION_STRING,
        "repoUrl": "https://github.com/keeojxexod/rustcloud",
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "uptimeSeconds": uptime_seconds,
        "memoryRssBytes": memory_rss_bytes,
        "diskFreeBytes": disk_free_bytes,
        "diskTotalBytes": disk_total_bytes,
        "filesCount": files_count,
        "foldersCount": folders_count,
        "usersCount": crate::auth::all_usernames(&state).len(),
    }))
    .into_response()
}

// ------------------------------------------------------------------ /api/auth-config, /api/register, /api/change-password

pub(crate) async fn auth_config() -> Response {
    Json(serde_json::json!({
        "registrationEnabled": crate::config::registration_enabled(),
    }))
    .into_response()
}

#[derive(Deserialize)]
pub(crate) struct RegisterReq {
    pub username: String,
    pub password: String,
    #[serde(default, rename = "inviteToken")]
    pub invite_token: Option<String>,
}

pub(crate) async fn register_user(
    State(state): State<AppState>,
    Json(req): Json<RegisterReq>,
) -> Response {
    let username = req.username.trim().to_string();
    if let Err(msg) = crate::users::validate_username(&username) {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": msg }))).into_response();
    }
    if let Err(msg) = crate::users::validate_password_strength(&req.password, Some(&username)) {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": msg }))).into_response();
    }

    let invite_token = req.invite_token.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let quota_kb: i64 = {
        let db = state.db.lock().unwrap();
        crate::users::ensure_users_schema(&db);
        if let Some(tok) = invite_token {
            let row: Option<(i64, Option<String>)> = db
                .query_row(
                    "SELECT quota_kb, used_by FROM invites WHERE token = ?1",
                    [tok],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .ok();
            match row {
                Some((q, None)) => q,
                Some((_, Some(_))) => {
                    return (
                        StatusCode::CONFLICT,
                        Json(serde_json::json!({ "error": "Invite link has already been used" })),
                    )
                        .into_response();
                }
                None => {
                    return (
                        StatusCode::NOT_FOUND,
                        Json(serde_json::json!({ "error": "Invalid invite link" })),
                    )
                        .into_response();
                }
            }
        } else if !crate::config::registration_enabled() {
            return (
                StatusCode::FORBIDDEN,
                Json(serde_json::json!({ "error": "Registration is disabled on this server" })),
            )
                .into_response();
        } else {
            crate::config::default_quota_kb()
        }
    };

    if crate::auth::user_exists(&state, &username) {
        return (
            StatusCode::CONFLICT,
            Json(serde_json::json!({ "error": "Username is already taken" })),
        )
            .into_response();
    }

    let folder = state.user_root(&username);
    if fs::create_dir_all(&folder).is_err() {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": "Failed to create user directory" })),
        )
            .into_response();
    }

    let pass_hash = crate::users::hash_password(&req.password);
    {
        let db = state.db.lock().unwrap();
        crate::users::ensure_users_schema(&db);
        if db
            .execute(
                "INSERT INTO users(username, pass_hash, folder, quota_kb) VALUES (?1, ?2, ?3, ?4)",
                rusqlite::params![
                    &username,
                    &pass_hash,
                    folder.display().to_string(),
                    quota_kb
                ],
            )
            .is_err()
        {
            return (
                StatusCode::CONFLICT,
                Json(serde_json::json!({ "error": "Username is already taken" })),
            )
                .into_response();
        }
        if let Some(tok) = invite_token {
            let _ = db.execute(
                "UPDATE invites SET used_by = ?1 WHERE token = ?2",
                rusqlite::params![&username, tok],
            );
        }
    }

    (
        StatusCode::CREATED,
        Json(serde_json::json!({ "ok": true, "username": username })),
    )
        .into_response()
}

#[derive(Deserialize)]
pub(crate) struct ChangePasswordReq {
    #[serde(rename = "oldPassword")]
    pub old_password: String,
    #[serde(rename = "newPassword")]
    pub new_password: String,
}

pub(crate) async fn change_password(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<ChangePasswordReq>,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let Some(current_hash) = crate::auth::user_pass_hash(&state, &user) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    if !crate::users::verify_password(&req.old_password, &current_hash) {
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({ "error": "Current password is incorrect" })),
        )
            .into_response();
    }
    if let Err(msg) = crate::users::validate_password_strength(&req.new_password, Some(&user)) {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": msg }))).into_response();
    }
    let new_hash = crate::users::hash_password(&req.new_password);
    {
        let db = state.db.lock().unwrap();
        crate::users::ensure_users_schema(&db);
        let updated = db
            .execute(
                "UPDATE users SET pass_hash = ?1 WHERE username = ?2",
                rusqlite::params![&new_hash, &user],
            )
            .unwrap_or(0);
        if updated == 0 {
            let folder = state.user_root(&user);
            let _ = db.execute(
                "INSERT OR REPLACE INTO users(username, pass_hash, folder, quota_kb) VALUES (?1, ?2, ?3, ?4)",
                rusqlite::params![
                    &user,
                    &new_hash,
                    folder.display().to_string(),
                    crate::config::default_quota_kb()
                ],
            );
        }
    }
    crate::auth::invalidate_auth_cache_for_user(&user);
    Json(serde_json::json!({ "ok": true })).into_response()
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

    fn test_state_with_users(users: &[(&str, &str)]) -> (std::path::PathBuf, AppState) {
        let base = std::env::temp_dir().join(format!("rc_qr_auth_test_{}_{}", std::process::id(), rand::random::<u64>()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        let db = rusqlite::Connection::open_in_memory().unwrap();
        let mut user_map = std::collections::HashMap::new();
        let mut roots = std::collections::HashMap::new();
        for (u, p) in users {
            user_map.insert((*u).to_string(), crate::users::hash_password(p));
            let r = base.join(u);
            fs::create_dir_all(&r).unwrap();
            roots.insert((*u).to_string(), r);
        }
        let state = AppState {
            data_dir: base.clone(),
            public_base_url: None,
            port: 8080,
            max_versions: 20,
            uploads_root: base.join("uploads"),
            users: user_map,
            user_roots: roots,
            login_flow: std::sync::Arc::new(std::sync::Mutex::new(std::collections::HashMap::new())),
            push_tx: tokio::sync::broadcast::channel(16).0,
            db: std::sync::Arc::new(std::sync::Mutex::new(db)),
            db_read: std::sync::Arc::new(std::sync::Mutex::new(Vec::new())),
            locks: std::sync::Arc::new(std::sync::Mutex::new(std::collections::HashMap::new())),
        };
        (base, state)
    }

    fn b64_encode(input: &[u8]) -> String {
        const TBL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::new();
        for chunk in input.chunks(3) {
            let b0 = chunk[0] as usize;
            let b1 = *chunk.get(1).unwrap_or(&0) as usize;
            let b2 = *chunk.get(2).unwrap_or(&0) as usize;
            out.push(TBL[b0 >> 2] as char);
            out.push(TBL[((b0 & 3) << 4) | (b1 >> 4)] as char);
            out.push(if chunk.len() > 1 { TBL[((b1 & 15) << 2) | (b2 >> 6)] as char } else { '=' });
            out.push(if chunk.len() > 2 { TBL[b2 & 63] as char } else { '=' });
        }
        out
    }

    #[test]
    fn app_password_auth_and_immediate_revocation() {
        let (base, state) = test_state_with_users(&[("alice", "pw1"), ("bob", "pw2")]);
        let (id, token) = crate::auth::create_app_password(&state, "alice", "Phone");
        let raw_header = format!(
            "Basic {}",
            b64_encode(format!("alice:{token}").as_bytes())
        );
        let mut headers = HeaderMap::new();
        headers.insert("Authorization", raw_header.parse().unwrap());

        assert_eq!(check_basic_auth(&headers, &state).as_deref(), Some("alice"));
        assert!(crate::auth::verify_user_secret(&state, "alice", &token));
        // Cross-user revocation must fail
        assert!(!crate::auth::revoke_app_password(&state, "bob", &id));
        assert_eq!(check_basic_auth(&headers, &state).as_deref(), Some("alice"));

        // Owner revocation must invalidate auth_cache immediately
        assert!(crate::auth::revoke_app_password(&state, "alice", &id));
        assert_eq!(check_basic_auth(&headers, &state), None);
        assert!(!crate::auth::verify_user_secret(&state, "alice", &token));
        let _ = fs::remove_dir_all(&base);
    }

    #[tokio::test]
    async fn qr_login_flow_security_and_single_use() {
        let (base, state) = test_state_with_users(&[("alice", "secret_main_pw")]);
        let start_resp = qr_login_start(
            State(state.clone()),
            HeaderMap::new(),
            "/api/qr-login/start".parse().unwrap(),
        )
        .await;
        assert_eq!(start_resp.status(), StatusCode::OK);
        let start_bytes = axum::body::to_bytes(start_resp.into_body(), 1024 * 64).await.unwrap();
        let start_json: serde_json::Value = serde_json::from_slice(&start_bytes).unwrap();
        let token = start_json["token"].as_str().unwrap().to_string();
        let secret = start_json["secret"].as_str().unwrap().to_string();

        // Wrong secret must be forbidden
        let bad_poll = qr_login_poll(Json(QrPollReq {
            token: token.clone(),
            secret: "wrong_secret".into(),
        }))
        .await;
        assert_eq!(bad_poll.status(), StatusCode::FORBIDDEN);

        // Unauthenticated confirm must fail with 401
        let unauth_confirm = qr_login_confirm(
            State(state.clone()),
            HeaderMap::new(),
            Json(QrConfirmReq { token: token.clone() }),
        )
        .await;
        assert_eq!(unauth_confirm.status(), StatusCode::UNAUTHORIZED);

        // Authenticated confirm succeeds
        let mut auth_headers = HeaderMap::new();
        let basic = format!(
            "Basic {}",
            b64_encode(b"alice:secret_main_pw")
        );
        auth_headers.insert("Authorization", basic.parse().unwrap());
        let ok_confirm = qr_login_confirm(
            State(state.clone()),
            auth_headers,
            Json(QrConfirmReq { token: token.clone() }),
        )
        .await;
        assert_eq!(ok_confirm.status(), StatusCode::OK);

        // Poll returns approved + per-session app token (NOT main password!)
        let poll_resp = qr_login_poll(Json(QrPollReq {
            token: token.clone(),
            secret: secret.clone(),
        }))
        .await;
        assert_eq!(poll_resp.status(), StatusCode::OK);
        let poll_bytes = axum::body::to_bytes(poll_resp.into_body(), 1024 * 64).await.unwrap();
        let poll_json: serde_json::Value = serde_json::from_slice(&poll_bytes).unwrap();
        assert_eq!(poll_json["status"], "approved");
        assert_eq!(poll_json["user"], "alice");
        let issued_token = poll_json["token"].as_str().unwrap();
        assert_ne!(issued_token, "secret_main_pw");

        // Second poll must fail (single-use)
        let replay_poll = qr_login_poll(Json(QrPollReq { token, secret })).await;
        assert_eq!(replay_poll.status(), StatusCode::NOT_FOUND);
        let _ = fs::remove_dir_all(&base);
    }

    #[tokio::test]
    async fn change_password_validates_and_updates_live() {
        let (base, state) = test_state_with_users(&[("alice", "OldPass123")]);
        let old_hdr = format!("Basic {}", b64_encode(b"alice:OldPass123"));
        let mut h = HeaderMap::new();
        h.insert("Authorization", old_hdr.parse().unwrap());

        // Weak password rejected
        let weak = change_password(
            State(state.clone()),
            h.clone(),
            Json(ChangePasswordReq {
                old_password: "OldPass123".into(),
                new_password: "short".into(),
            }),
        )
        .await;
        assert_eq!(weak.status(), StatusCode::BAD_REQUEST);

        // Wrong old password rejected
        let wrong_old = change_password(
            State(state.clone()),
            h.clone(),
            Json(ChangePasswordReq {
                old_password: "WrongPass123".into(),
                new_password: "NewPass456!".into(),
            }),
        )
        .await;
        assert_eq!(wrong_old.status(), StatusCode::FORBIDDEN);

        // Valid change succeeds and invalidates old auth cache immediately
        let ok = change_password(
            State(state.clone()),
            h.clone(),
            Json(ChangePasswordReq {
                old_password: "OldPass123".into(),
                new_password: "NewPass456!".into(),
            }),
        )
        .await;
        assert_eq!(ok.status(), StatusCode::OK);
        assert_eq!(check_basic_auth(&h, &state), None);

        let new_hdr = format!("Basic {}", b64_encode(b"alice:NewPass456!"));
        let mut h_new = HeaderMap::new();
        h_new.insert("Authorization", new_hdr.parse().unwrap());
        assert_eq!(check_basic_auth(&h_new, &state).as_deref(), Some("alice"));
        let _ = fs::remove_dir_all(&base);
    }

    #[tokio::test]
    async fn register_and_invite_flow() {
        let (base, state) = test_state_with_users(&[("admin", "AdminPass1")]);
        crate::config::set_runtime_config(false, 2048);

        // Registration disabled -> 403
        let disabled = register_user(
            State(state.clone()),
            Json(RegisterReq {
                username: "newuser".into(),
                password: "UserPass123".into(),
                invite_token: None,
            }),
        )
        .await;
        assert_eq!(disabled.status(), StatusCode::FORBIDDEN);

        // Invite works even when registration is disabled
        {
            let db = state.db.lock().unwrap();
            crate::users::ensure_users_schema(&db);
            db.execute(
                "INSERT INTO invites(token, quota_kb, created_at, used_by) VALUES ('inv123', 4096, 1, NULL)",
                [],
            )
            .unwrap();
        }
        let via_inv = register_user(
            State(state.clone()),
            Json(RegisterReq {
                username: "invited_u".into(),
                password: "UserPass123".into(),
                invite_token: Some("inv123".into()),
            }),
        )
        .await;
        assert_eq!(via_inv.status(), StatusCode::CREATED);
        assert!(crate::auth::verify_user_secret(&state, "invited_u", "UserPass123"));
        assert_eq!(crate::index::user_quota_bytes(&state, "invited_u"), Some(4096 * 1024));

        // Reusing invite fails -> 409
        let replay = register_user(
            State(state.clone()),
            Json(RegisterReq {
                username: "other_u".into(),
                password: "UserPass123".into(),
                invite_token: Some("inv123".into()),
            }),
        )
        .await;
        assert_eq!(replay.status(), StatusCode::CONFLICT);
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn user_quota_enforced_in_kb() {
        let (base, state) = test_state_with_users(&[("q_user", "Pass12345")]);
        {
            let db = state.db.lock().unwrap();
            crate::users::ensure_users_schema(&db);
            db.execute(
                "INSERT OR REPLACE INTO users(username, pass_hash, folder, quota_kb) VALUES ('q_user', 'h', ?1, 2)",
                [state.user_root("q_user").display().to_string()],
            )
            .unwrap();
        }
        assert_eq!(crate::index::user_quota_bytes(&state, "q_user"), Some(2048));
        assert!(crate::index::quota_check_write(&state, "q_user", 2048, 0).is_ok());
        assert!(crate::index::quota_check_write(&state, "q_user", 2049, 0).is_err());
        let _ = fs::remove_dir_all(&base);
    }
}
