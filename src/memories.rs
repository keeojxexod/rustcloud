//! Минимальный REST API приложения Memories (для Android-клиентов вроде
//! "Memories for Nextcloud"). Спецификация — по исходникам pulsejet/memories:
//! describe (без авторизации), config, days/day, preview, stream, info.
//! Данные берём прямо из файлового индекса; дата снимка = mtime файла.
use std::fs;
use std::path::{Path, PathBuf};

use axum::extract::{Path as AxumPath, RawQuery, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};

use crate::state::AppState;
use crate::util::{guess_mime, url_decode};

const IMAGE_EXT: &[&str] = &["jpg", "jpeg", "png", "gif", "webp", "bmp", "heic", "heif", "avif", "tiff"];
const VIDEO_EXT: &[&str] = &["mp4", "mov", "m4v", "webm", "mkv", "avi"];

fn ext_of(p: &Path) -> String {
    p.extension()
        .map(|e| e.to_ascii_lowercase().to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Обратный lookup fileid -> путь (как в web::preview).
fn find_path_by_fileid(state: &AppState, file_id: u64) -> Option<PathBuf> {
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
}

/// Список медиафайлов пользователя из индекса: (path, size, mtime).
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
    // mtime в индексе хранится в миллисекундах.
    if mtime > 10_000_000_000 { (mtime / 1000) as u64 } else { mtime as u64 }
}

/// Размеры картинки через image crate (без полного декодирования).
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

/// GET /apps/memories/api/describe — без авторизации, CORS *.
pub(crate) async fn describe(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let base = crate::util::base_url(&headers);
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

/// GET /apps/memories/api/config — настройки клиента (заглушка как в OtherController).
pub(crate) async fn config(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if auth_user(&state, &headers).is_none() {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let base = crate::util::base_url(&headers);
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

/// PUT /api/config/{key} — принимаем и игнорируем.
pub(crate) async fn set_config(
    State(state): State<AppState>,
    headers: HeaderMap,
    AxumPath(_key): AxumPath<String>,
) -> Response {
    if auth_user(&state, &headers).is_none() {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    StatusCode::OK.into_response()
}

/// GET /api/days — список дней [{dayid, count}].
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

/// GET /api/days/{ids} — фото указанных дней (ids через запятую).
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

/// GET /api/image/preview/{id}?x=&y= — эскиз (переиспользуем генератор превью).
pub(crate) async fn preview(
    State(state): State<AppState>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    RawQuery(query): RawQuery,
) -> Response {
    if auth_user(&state, &headers).is_none() {
        return StatusCode::UNAUTHORIZED.into_response();
    }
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
    let Some(path) = find_path_by_fileid(&state, fid) else {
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
        Ok(None) => match fs::read(find_path_by_fileid(&state, fid).unwrap_or_default()) {
            Ok(bytes) => image_resp(bytes),
            Err(_) => StatusCode::NOT_FOUND.into_response(),
        },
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

/// GET /api/stream/{id} — оригинал файла (с простым Range для видео).
pub(crate) async fn stream(
    State(state): State<AppState>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
) -> Response {
    if auth_user(&state, &headers).is_none() {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let Ok(fid) = id.parse::<u64>() else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Some(path) = find_path_by_fileid(&state, fid) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let md = match fs::metadata(&path) {
        Ok(m) => m,
        Err(_) => return StatusCode::NOT_FOUND.into_response(),
    };
    let total = md.len();
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mime = guess_mime(&name);
    let (start, end) = match headers
        .get("range")
        .and_then(|v| v.to_str().ok())
        .and_then(|r| r.strip_prefix("bytes="))
    {
        Some(spec) => {
            let mut it = spec.split('-');
            let s: u64 = it.next().and_then(|v| v.parse().ok()).unwrap_or(0);
            let e: u64 = it.next().and_then(|v| v.parse().ok()).unwrap_or(total.saturating_sub(1));
            let e = e.min(total.saturating_sub(1));
            if s >= total {
                return (StatusCode::RANGE_NOT_SATISFIABLE, [("content-range", format!("bytes */{total}"))])
                    .into_response();
            }
            (s, e)
        }
        None => (0u64, total.saturating_sub(1)),
    };
    use std::io::{Read, Seek, SeekFrom};
    let mut file = match fs::File::open(&path) {
        Ok(f) => f,
        Err(_) => return StatusCode::NOT_FOUND.into_response(),
    };
    let _ = file.seek(SeekFrom::Start(start));
    let len = (end - start + 1) as usize;
    let mut buf = vec![0u8; len];
    let mut read = 0usize;
    while read < len {
        match file.read(&mut buf[read..]) {
            Ok(0) => break,
            Ok(n) => read += n,
            Err(_) => break,
        }
    }
    buf.truncate(read);
    let mut resp = (StatusCode::PARTIAL_CONTENT, buf).into_response();
    if start != 0 || end != total.saturating_sub(1) || headers.get("range").is_some() {
        resp.headers_mut().insert(
            "content-range",
            format!("bytes {start}-{end}/{total}").parse().unwrap(),
        );
        resp.headers_mut().insert("accept-ranges", "bytes".parse().unwrap());
    }
    resp.headers_mut().insert("content-type", mime.parse().unwrap());
    resp
}

/// GET /api/image/info/{id} — базовые EXIF-подобные сведения.
pub(crate) async fn info(State(state): State<AppState>, headers: HeaderMap, AxumPath(id): AxumPath<String>) -> Response {
    let Some(user) = auth_user(&state, &headers) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let Ok(fid) = id.parse::<u64>() else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Some(path) = find_path_by_fileid(&state, fid) else {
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
    let rel = path.strip_prefix(state.user_root(&user)).unwrap_or(&path);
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
        "filename": rel.to_string_lossy(),
        "owneruid": user,
        "ownername": user,
        "intimeline": 1
    });
    axum::Json(body).into_response()
}

/// GET /api/clusters/albums — альбомов нет, пустой список.
pub(crate) async fn clusters(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if auth_user(&state, &headers).is_none() {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    axum::Json(serde_json::json!([])).into_response()
}

/// GET /api/folders/sub — список подпапок корня (для вкладки Folders).
pub(crate) async fn folders_sub(State(state): State<AppState>, headers: HeaderMap, RawQuery(query): RawQuery) -> Response {
    let Some(user) = auth_user(&state, &headers) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let q = query.unwrap_or_default();
    // folder=<fileid> — файловый id папки; корень если нет/0.
    let fid: u64 = q
        .split('&')
        .find_map(|p| p.strip_prefix("folder="))
        .and_then(|v| url_decode(v).parse().ok())
        .unwrap_or(0);
    let dir = if fid == 0 {
        state.user_root(&user)
    } else {
        find_path_by_fileid(&state, fid).unwrap_or_else(|| state.user_root(&user))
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

/// Любой /api/<path> — клиенты с закэшированным baseUrl=<сервер> стучатся
/// в корень; маршрутизируем в те же обработчики.
pub(crate) async fn root_router(
    State(state): State<AppState>,
    headers: HeaderMap,
    AxumPath(rest): AxumPath<String>,
    method: axum::http::Method,
    query: RawQuery,
    body: axum::body::Bytes,
) -> Response {
    let rest = rest.trim_matches('/').to_string();
    let get = method == axum::http::Method::GET;
    if rest == "describe" && get {
        return describe(State(state), headers).await;
    }
    if rest == "config" && get {
        return config(State(state), headers).await;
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
