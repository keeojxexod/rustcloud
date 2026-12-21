//! Minimal REST API for the Memories app (for Android clients such as
//! "Memories for Nextcloud"). Spec derived from the pulsejet/memories sources:
//! describe (no auth), config, days/day, preview, stream, info.
//! Data is taken straight from the file index; photo date = file mtime.
use std::fs;
use std::path::{Path, PathBuf};

use axum::extract::{Path as AxumPath, RawQuery, State};
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::response::{IntoResponse, Response};

use crate::state::AppState;
use crate::util::{guess_mime, parse_range, public_base_url, url_decode};

const IMAGE_EXT: &[&str] = &["jpg", "jpeg", "png", "gif", "webp", "bmp", "heic", "heif", "avif", "tiff"];
const VIDEO_EXT: &[&str] = &["mp4", "mov", "m4v", "webm", "mkv", "avi"];

fn ext_of(p: &Path) -> String {
    p.extension()
        .map(|e| e.to_ascii_lowercase().to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Reverse lookup fileid -> path (as in web::preview).
fn find_path_by_fileid(state: &AppState, user: &str, file_id: u64) -> Option<PathBuf> {
    let paths: Vec<String> = {
        let conn = state.db.lock().unwrap();
        let mut stmt = match conn.prepare("SELECT path FROM files") {
            Ok(s) => s,
            Err(_) => return None,
        };
        stmt.query_map([], |r| r.get::<_, String>(0))
            .ok()
            .map(|rows| rows.filter_map(|r| r.ok()).collect())
            .unwrap_or_default()
    };
    paths
        .into_iter()
        .find(|p| crate::util::file_id_of(state, Path::new(p)) == file_id)
        .map(PathBuf::from)
        .filter(|path| crate::web::preview_allowed(state, user, path))
}

/// List of the user's media files from the index: (path, size, mtime).
fn user_media(state: &AppState, user: &str, videos: bool) -> Vec<(PathBuf, u64, i64)> {
    let root = state.user_root(user);
    let conn = state.db.lock().unwrap();
    let mut out = Vec::new();
    if let Ok(mut stmt) = conn.prepare("SELECT path, size, mtime FROM files") {
        if let Ok(rows) = stmt.query_map([], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, u64>(1)?, r.get::<_, i64>(2)?))
        }) {
            for row in rows.flatten() {
                let p = PathBuf::from(&row.0);
                if !p.starts_with(&root) {
                    continue;
                }
                let ext = ext_of(&p);
                let is_img = IMAGE_EXT.contains(&ext.as_str());
                let is_vid = VIDEO_EXT.contains(&ext.as_str());
                if (videos && is_vid) || (!videos && is_img) {
                    out.push((p, row.1, row.2));
                }
            }
        }
    }
    out.sort_by(|a, b| b.2.cmp(&a.2));
    out
}

fn mtime_secs(mtime: i64) -> u64 {
    // mtime is stored in the index in milliseconds.
    if mtime > 10_000_000_000 { (mtime / 1000) as u64 } else { mtime as u64 }
}

/// Image dimensions via the image crate (without full decoding).
fn dimensions(path: &Path) -> (u64, u64) {
    use image::ImageDecoder;
    (|| -> Option<(u64, u64)> {
        let mut d = image::ImageReader::open(path).ok()?.into_decoder().ok()?;
        let (w, h) = d.dimensions();
        Some((w as u64, h as u64))
    })()
    .unwrap_or((0, 0))
}

fn photo_json(state: &AppState, p: &Path, size: u64, mtime: i64) -> serde_json::Value {
    let epoch = mtime_secs(mtime);
    let dayid = epoch / 86400;
    let (w, h) = dimensions(p);
    let fid = crate::util::file_id_of(state, p);
    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = ext_of(p);
    let isvideo = VIDEO_EXT.contains(&ext.as_str());
    let mime = guess_mime(&name);
    serde_json::json!({
        "fileid": fid,
        "etag": format!("{fid:x}-{epoch}"),
        "epoch": epoch,
        "dayid": dayid,
        "w": w, "h": h,
        "basename": name,
        "mimetype": mime,
        "size": size,
        "indexed_at": epoch,
        "isvideo": if isvideo { 1 } else { 0 },
        "video_duration": if isvideo { serde_json::json!(0) } else { serde_json::Value::Null },
    })
}

/// GET /apps/memories/api/describe — no auth, CORS *.
pub(crate) async fn describe(State(state): State<AppState>, headers: HeaderMap, uri: Uri) -> Response {
    let base = public_base_url(&state, &headers, &uri);
    let uid = crate::auth::check_basic_auth(&headers, &state)
        .or_else(|| bearer_user(&state, &headers));
    let body = serde_json::json!({
        "version": "7.4.1",
        "baseUrl": format!("{base}/index.php/apps/memories/"),
        "loginFlowUrl": format!("{base}/index.php/login/v2"),
        "appsPath": "/apps/memories",
        "uid": uid,
        "jsManifest": serde_json::Value::Null,
        "cssManifest": []
    });
    let mut resp = axum::Json(body).into_response();
    resp.headers_mut().insert("Access-Control-Allow-Origin", axum::http::HeaderValue::from_static("*"));
    resp
}

fn bearer_user(state: &AppState, headers: &HeaderMap) -> Option<String> {
    let raw = headers.get("Authorization")?.to_str().ok()?;
    let token = raw.strip_prefix("Bearer ")?.trim();
    for (user, hash) in state.users.iter() {
        if crate::users::verify_password(token, hash) {
            return Some(user.clone());
        }
    }
    None
}

fn auth_user(state: &AppState, headers: &HeaderMap) -> Option<String> {
    crate::auth::check_basic_auth(headers, state).or_else(|| bearer_user(state, headers))
}

/// GET /apps/memories/api/config — client settings (stub, like OtherController).
pub(crate) async fn config(State(state): State<AppState>, headers: HeaderMap, uri: Uri) -> Response {
    let Some(user) = auth_user(&state, &headers) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let base = public_base_url(&state, &headers, &uri);
    let body = serde_json::json!({
        "version": "7.4.1",
        "base_url": format!("{base}/index.php/apps/memories/"),
        "vod_disable": true,
        "video_default_quality": "original",
        "map_tile_servers": [],
        "systemtags_enabled": false,
        "albums_enabled": false,
        "recognize_enabled": false,
        "facerecognition_enabled": false,
        "map_enabled": false,
        "timeline_path": "/",
        "folders_path": "/",
        "livephotos_autoplay": false,
        "exif_disabled_for_all": true
    });
    axum::Json(body).into_response()
}

/// PUT /api/config/{key} — accepted and ignored.
pub(crate) async fn set_config(
    State(state): State<AppState>,
    headers: HeaderMap,
    AxumPath(_key): AxumPath<String>,
) -> Response {
    let Some(user) = auth_user(&state, &headers) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    StatusCode::OK.into_response()
}

/// GET /api/days — list of days [{dayid, count}].
pub(crate) async fn days(
    State(state): State<AppState>,
    headers: HeaderMap,
    RawQuery(query): RawQuery,
) -> Response {
    let Some(user) = auth_user(&state, &headers) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let q = query.unwrap_or_default();
    let vids_only = q.split('&').any(|p| p == "vid=1");
    let media = user_media(&state, &user, vids_only);
    let mut days: std::collections::BTreeMap<u64, u64> = std::collections::BTreeMap::new();
    for (_, _, mtime) in &media {
        *days.entry(mtime_secs(*mtime) / 86400).or_default() += 1;
    }
    let list: Vec<serde_json::Value> = days
        .into_iter()
        .rev()
        .map(|(dayid, count)| serde_json::json!({"dayid": dayid, "count": count}))
        .collect();
    axum::Json(list).into_response()
}

/// GET /api/days/{ids} — photos of the given days (comma-separated ids).
pub(crate) async fn day(
    State(state): State<AppState>,
    headers: HeaderMap,
    AxumPath(ids): AxumPath<String>,
) -> Response {
    let Some(user) = auth_user(&state, &headers) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let wanted: std::collections::HashSet<u64> = ids
        .split(',')
        .filter_map(|s| s.trim().parse().ok())
        .collect();
    let media = user_media(&state, &user, false);
    let out: Vec<serde_json::Value> = media
        .iter()
        .filter(|(_, _, m)| wanted.contains(&(mtime_secs(*m) / 86400)))
        .map(|(p, size, m)| photo_json(&state, p, *size, *m))
        .collect();
    axum::Json(out).into_response()
}

/// GET /api/image/preview/{id}?x=&y= — thumbnail (reuses the preview generator).
pub(crate) async fn preview(
    State(state): State<AppState>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    RawQuery(query): RawQuery,
) -> Response {
    let Some(user) = auth_user(&state, &headers) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let Ok(fid) = id.parse::<u64>() else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let q = query.unwrap_or_default();
    let req_x: u64 = q
        .split('&')
        .find_map(|p| p.strip_prefix("x="))
        .and_then(|v| v.parse().ok())
        .unwrap_or(256);
    let bucket = if req_x <= 64 { 64 } else if req_x <= 256 { 256 } else { 1024 };
    let Some(path) = find_path_by_fileid(&state, &user, fid) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let mtime = fs::metadata(&path)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let Some(cache_root) = state.system_dir_of(&path) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let cache_dir = cache_root.join("previews");
    let _ = fs::create_dir_all(&cache_dir);
    let cache_path = cache_dir.join(format!("{fid}-{mtime}-{bucket}.jpg"));
    if let Ok(bytes) = fs::read(&cache_path) {
        return image_resp(bytes);
    }
    let thumb = tokio::task::spawn_blocking(move || crate::web::generate_thumbnail(&path, bucket)).await;
    match thumb {
        Ok(Some(bytes)) => {
            let _ = fs::write(&cache_path, &bytes);
            image_resp(bytes)
        }
        Ok(None) => {
            let path = find_path_by_fileid(&state, &user, fid).unwrap_or_default();
            let file = match tokio::fs::File::open(&path).await {
                Ok(file) => file,
                Err(_) => return StatusCode::NOT_FOUND.into_response(),
            };
            let length = fs::metadata(&path).map(|metadata| metadata.len()).unwrap_or(0);
            let name = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            let mut response = Response::new(crate::streaming::file_body(file, length));
            response.headers_mut().insert(
                "content-type",
                guess_mime(&name).parse().unwrap(),
            );
            response.headers_mut().insert(
                "cache-control",
                "private, max-age=86400".parse().unwrap(),
            );
            response.headers_mut().insert(
                "content-length",
                length.to_string().parse().unwrap(),
            );
            response
        }
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

fn image_resp(bytes: Vec<u8>) -> Response {
    (
        [("content-type", "image/jpeg"), ("cache-control", "private, max-age=86400")],
        bytes,
    )
        .into_response()
}

/// GET /api/stream/{id} — original file (with simple Range support for video).
pub(crate) async fn stream(
    State(state): State<AppState>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
) -> Response {
    let Some(user) = auth_user(&state, &headers) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let Ok(fid) = id.parse::<u64>() else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Some(path) = find_path_by_fileid(&state, &user, fid) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let md = match fs::metadata(&path) {
        Ok(m) => m,
        Err(_) => return StatusCode::NOT_FOUND.into_response(),
    };
    let total = md.len();
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mime = guess_mime(&name);
    let range_header = headers
        .get("range")
        .and_then(|value| value.to_str().ok());
    let range = range_header.and_then(|value| parse_range(value, total));
    if range_header.is_some() && range.is_none() {
        return (
            StatusCode::RANGE_NOT_SATISFIABLE,
            [("content-range", format!("bytes */{total}"))],
        )
            .into_response();
    }
    let (start, end, length) = if total == 0 {
        (0, 0, 0)
    } else {
        let (start, end) = range.unwrap_or((0, total - 1));
        (start, end, end - start + 1)
    };
    let mut file = match tokio::fs::File::open(&path).await {
        Ok(file) => file,
        Err(_) => return StatusCode::NOT_FOUND.into_response(),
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
    let mut resp = (
        status,
        crate::streaming::file_body(file, length),
    )
        .into_response();
    resp.headers_mut().insert(
        "content-length",
        length.to_string().parse().unwrap(),
    );
    resp.headers_mut().insert("accept-ranges", "bytes".parse().unwrap());
    if range.is_some() {
        resp.headers_mut().insert(
            "content-range",
            format!("bytes {start}-{end}/{total}").parse().unwrap(),
        );
    }
    resp.headers_mut().insert("content-type", mime.parse().unwrap());
    resp
}

/// GET /api/image/info/{id} — basic EXIF-like info.
pub(crate) async fn info(State(state): State<AppState>, headers: HeaderMap, AxumPath(id): AxumPath<String>) -> Response {
    let Some(user) = auth_user(&state, &headers) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let Ok(fid) = id.parse::<u64>() else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Some(path) = find_path_by_fileid(&state, &user, fid) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let md = match fs::metadata(&path) {
        Ok(m) => m,
        Err(_) => return StatusCode::NOT_FOUND.into_response(),
    };
    let mtime = md
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let filename = path
        .strip_prefix(state.user_root(&user))
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_else(|_| {
            path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
        });
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let body = serde_json::json!({
        "fileid": fid,
        "etag": format!("{fid:x}"),
        "permissions": "RGDNVW",
        "mimetype": guess_mime(&name),
        "size": md.len(),
        "basename": name,
        "mtime": mtime,
        "epoch": mtime,
        "filename": filename,
        "owneruid": user,
        "ownername": user,
        "intimeline": 1
    });
    axum::Json(body).into_response()
}

/// GET /api/clusters/albums — no albums, empty list.
pub(crate) async fn clusters(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let Some(user) = auth_user(&state, &headers) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    axum::Json(serde_json::json!([])).into_response()
}

/// GET /api/folders/sub — list of subfolders of the root (for the Folders tab).
pub(crate) async fn folders_sub(State(state): State<AppState>, headers: HeaderMap, RawQuery(query): RawQuery) -> Response {
    let Some(user) = auth_user(&state, &headers) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let q = query.unwrap_or_default();
    // folder=<fileid> — file id of the folder; root if missing/0.
    let fid: u64 = q
        .split('&')
        .find_map(|p| p.strip_prefix("folder="))
        .and_then(|v| url_decode(v).parse().ok())
        .unwrap_or(0);
    let dir = if fid == 0 {
        state.user_root(&user)
    } else {
        let Some(dir) = find_path_by_fileid(&state, &user, fid) else {
            return StatusCode::NOT_FOUND.into_response();
        };
        dir
    };
    let mut out = Vec::new();
    if let Ok(rd) = fs::read_dir(&dir) {
        for e in rd.flatten() {
            if e.path().is_dir() {
                let name = e.file_name().to_string_lossy().into_owned();
                if name.starts_with('.') {
                    continue;
                }
                let p = e.path();
                let fid = crate::util::file_id_of(&state, &p);
                out.push(serde_json::json!({
                    "fileid": fid,
                    "basename": name,
                    "mtime": e.metadata().ok()
                        .and_then(|m| m.modified().ok())
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|d| d.as_secs())
                        .unwrap_or(0),
                }));
            }
        }
    }
    axum::Json(out).into_response()
}

/// Any /api/<path> — clients with a cached baseUrl=<server> hit the root;
/// route to the same handlers.
pub(crate) async fn root_router(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
    AxumPath(rest): AxumPath<String>,
    method: axum::http::Method,
    query: RawQuery,
    _body: axum::body::Body,
) -> Response {
    let rest = rest.trim_matches('/').to_string();
    let get = method == axum::http::Method::GET;
    if rest == "describe" && get {
        return describe(State(state), headers, uri).await;
    }
    if rest == "config" && get {
        return config(State(state), headers, uri).await;
    }
    if rest.starts_with("config/") {
        let key = rest["config/".len()..].to_string();
        return set_config(State(state), headers, AxumPath(key)).await;
    }
    if rest == "days" && get {
        return days(State(state), headers, query).await;
    }
    if let Some(ids) = rest.strip_prefix("days/") {
        if get {
            return day(State(state), headers, AxumPath(ids.to_string())).await;
        }
    }
    if let Some(id) = rest.strip_prefix("image/preview/") {
        if get {
            return preview(State(state), headers, AxumPath(id.to_string()), query).await;
        }
    }
    if let Some(id) = rest.strip_prefix("image/info/") {
        if get {
            return info(State(state), headers, AxumPath(id.to_string())).await;
        }
    }
    if let Some(id) = rest.strip_prefix("stream/") {
        if get {
            return stream(State(state), headers, AxumPath(id.to_string())).await;
        }
    }
    if rest.starts_with("clusters") && get {
        return clusters(State(state), headers).await;
    }
    if rest == "folders/sub" && get {
        return folders_sub(State(state), headers, query).await;
    }
    StatusCode::NOT_FOUND.into_response()
}
