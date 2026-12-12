//! Прочие HTTP-эндпоинты: status.php, heartbeat, аватар, статика, логирование.

use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};

use std::fs;

use crate::state::VERSION_STRING;
use crate::util::*;
pub(crate) async fn status_php() -> Response {
    axum::Json(serde_json::json!({
        "installed": true,
        "maintenance": false,
        "needsDbUpgrade": false,
        "version": "32.0.0.0",
        "versionstring": VERSION_STRING,
        "edition": "",
        "productname": "Nextcloud",
        "extendedSupport": false,
    }))
    .into_response()
}

pub(crate) async fn app_icon_svg() -> Response {
    (
        StatusCode::OK,
        [("Content-Type", "image/svg+xml")],
        "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 16 16'><rect width='16' height='16' rx='2' fill='#0082c9'/><path d='M3 10.5V4a1 1 0 011-1h3.2l1.3 1.5H12a1 1 0 011 1v5a1 1 0 01-1 1H4a1 1 0 01-1-1z' fill='#fff'/></svg>",
    )
        .into_response()
}

/// GET /index.php/204 — heartbeat клиента: пустой 204, как у настоящего сервера.

pub(crate) async fn heartbeat() -> Response {
    StatusCode::NO_CONTENT.into_response()
}

/// Альбомы (приложение Photos): пустая коллекция. 404 здесь клиент
/// показывает как «ошибка загрузки альбомов/участников».
pub(crate) async fn photos_albums() -> Response {
    (
        StatusCode::OK,
        [
            ("content-type", HeaderValue::from_static("application/xml; charset=utf-8")),
            ("dav", HeaderValue::from_static("1, 3")),
        ],
        r#"<?xml version="1.0" encoding="utf-8"?>
<d:multistatus xmlns:d="DAV:" xmlns:oc="http://owncloud.org/ns" xmlns:nc="http://nextcloud.org/ns">
 <d:response>
  <d:href>/remote.php/dav/photos/demo/albums/</d:href>
  <d:propstat>
   <d:prop><d:resourcetype><d:collection/></d:resourcetype></d:prop>
   <d:status>HTTP/1.1 200 OK</d:status>
  </d:propstat>
 </d:response>
</d:multistatus>
"#,
    )
        .into_response()
}

/// Минимальный валидный PNG (1x1, прозрачный) — как аватар-заглушка.

/// Настоящий сервер без фото генерирует PNG с инициалами и отдаёт 200 image/png.

pub(crate) const AVATAR_PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x00, 0x01, 0x00, 0x00,
    0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE,
    0x42, 0x60, 0x82,
];

/// GET /remote.php/dav/avatars/<user>/<size>.png — заглушка аватара (200, PNG).

pub(crate) async fn avatar() -> Response {
    let mut resp = (StatusCode::OK, AVATAR_PNG).into_response();
    resp.headers_mut().insert("Content-Type", HeaderValue::from_static("image/png"));
    resp
}

/// GET /index.php/core/preview?fileId=... — превью: отдаём сам файл (без
/// масштабирования; для эскизов на мобильных это достаточно быстро).

pub(crate) async fn preview(
    axum::extract::State(state): axum::extract::State<crate::state::AppState>,
    axum::extract::RawQuery(query): axum::extract::RawQuery,
    headers: HeaderMap,
) -> Response {
    use crate::auth::check_basic_auth;
    let Some(_user) = check_basic_auth(&headers, &state) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let q = query.unwrap_or_default();
    let get_param = |name: &str| -> Option<u64> {
        let prefix = format!("{name}=");
        q.split('&')
            .find_map(|kv| kv.strip_prefix(&prefix)?.parse().ok())
    };
    let file_id = get_param("fileId").unwrap_or(0);
    if file_id == 0 {
        return StatusCode::NOT_FOUND.into_response();
    }
    // Размер эскиза округляем к стандартной сетке — меньше вариантов в кэше.
    let req_x = get_param("x").unwrap_or(256);
    let bucket = if req_x <= 64 {
        64
    } else if req_x <= 256 {
        256
    } else {
        1024
    };

    // Обратный lookup fileId -> путь: наш file_id — хеш полного пути.
    let paths: Vec<String> = {
        let conn = state.db.lock().unwrap();
        let mut stmt = match conn.prepare("SELECT path FROM files") {
            Ok(s) => s,
            Err(_) => return StatusCode::NOT_FOUND.into_response(),
        };
        stmt.query_map([], |r| r.get::<_, String>(0))
            .ok()
            .map(|rows| rows.filter_map(|r| r.ok()).collect())
            .unwrap_or_default()
    };
    let path = match paths
        .into_iter()
        .find(|p| crate::util::file_id_of(&state, std::path::Path::new(p)) == file_id)
    {
        Some(p) => std::path::PathBuf::from(p),
        None => {
            eprintln!("preview: fileId {file_id} не найден в индексе");
            return StatusCode::NOT_FOUND.into_response();
        }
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

    // Кэш эскизов: рядом с index.db, в папке previews/.
    let cache_dir = state
        .storage_root
        .parent()
        .unwrap_or(std::path::Path::new("."))
        .join("previews");
    let _ = fs::create_dir_all(&cache_dir);
    let cache_path = cache_dir.join(format!("{file_id}-{mtime}-{bucket}.jpg"));
    if let Ok(bytes) = fs::read(&cache_path) {
        return image_response(bytes);
    }

    // Генерация: декодируем оригинал и уменьшаем. Блокирующая работа — в отдельном потоке.
    let src = path.clone();
    let thumb = tokio::task::spawn_blocking(move || generate_thumbnail(&src, bucket)).await;
    match thumb {
        Ok(Some(bytes)) => {
            let _ = fs::write(&cache_path, &bytes);
            image_response(bytes)
        }
        // Не смогли декодировать — отдаём оригинал (лучше, чем битая плитка).
        Ok(None) => match fs::read(&path) {
            Ok(bytes) => image_response(bytes),
            Err(_) => StatusCode::NOT_FOUND.into_response(),
        },
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

fn image_response(bytes: Vec<u8>) -> Response {
    (
        [
            ("content-type", HeaderValue::from_static("image/jpeg")),
            ("cache-control", HeaderValue::from_static("max-age=3600")),
        ],
        bytes,
    )
        .into_response()
}

/// Уменьшенная копия картинки (JPEG). None — формат не поддержан.

/// Прогрев превью после загрузки файла: генерирует эскиз 256px в фоне,
/// чтобы первый запрос клиента получал его мгновенно.
pub(crate) fn warm_preview(state: &crate::state::AppState, path: &std::path::Path) {
    let is_image = path
        .extension()
        .map(|e| e.to_ascii_lowercase().to_string_lossy().into_owned())
        .is_some_and(|e| matches!(e.as_str(), "jpg" | "jpeg" | "png" | "gif" | "webp" | "bmp"));
    if !is_image {
        return;
    }
    let file_id = crate::util::file_id_of(state, path);
    let mtime = fs::metadata(path)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let cache_dir = state
        .storage_root
        .parent()
        .unwrap_or(std::path::Path::new("."))
        .join("previews");
    let cache_path = cache_dir.join(format!("{file_id}-{mtime}-256.jpg"));
    if cache_path.exists() {
        return;
    }
    let src = path.to_path_buf();
    std::thread::spawn(move || {
        let _ = fs::create_dir_all(&cache_dir);
        if let Some(bytes) = generate_thumbnail(&src, 256) {
            let _ = fs::write(&cache_path, &bytes);
        }
    });
}

fn generate_thumbnail(path: &std::path::Path, bucket: u64) -> Option<Vec<u8>> {
    use image::ImageDecoder;
    let mut decoder = image::ImageReader::open(path).ok()?.into_decoder().ok()?;
    // EXIF-ориентация: фото с телефона хранятся с повернутыми пикселями,
    // без этого эскизы «ложатся на бок».
    let orientation = decoder.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut img = image::DynamicImage::from_decoder(decoder).ok()?;
    img.apply_orientation(orientation);
    let thumb = img.thumbnail(bucket as u32, bucket as u32);
    let mut out = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgb8(thumb.into_rgb8())
        .write_to(&mut out, image::ImageFormat::Jpeg)
        .ok()?;
    Some(out.into_inner())
}

pub(crate) async fn index() -> Response {
    axum::Json(serde_json::json!({
        "productname": "Nextcloud (fake)",
        "note": "This is a minimal fake server for the desktop client."
    }))
    .into_response()
}

/// Логирование всех запросов: метод, путь, ключевые заголовки и статус ответа.

pub(crate) async fn log_requests(
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    axum::extract::ConnectInfo(addr): axum::extract::ConnectInfo<std::net::SocketAddr>,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let depth = headers.get("Depth").and_then(|v| v.to_str().ok()).unwrap_or("");
    let dest = headers.get("Destination").and_then(|v| v.to_str().ok()).unwrap_or("");
    let auth = headers.get("Authorization").and_then(|v| v.to_str().ok()).unwrap_or("");
    let user = auth
        .strip_prefix("Basic ")
        .and_then(base64_decode)
        .and_then(|s| s.split(':').next().map(String::from))
        .unwrap_or_default();
    let ua = headers
        .get("User-Agent")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let accept = headers.get("Accept").and_then(|v| v.to_str().ok()).unwrap_or("");

    // Отладочный режим: логируем тело запроса (и мелкий ответ целиком).
    // Тела больше DEBUG_BODY_LIMIT и потоковые (chunked) — не трогаем,
    // чтобы не ломать загрузку файлов.
    const DEBUG_BODY_LIMIT: usize = 64 * 1024;
    let has_len = headers.contains_key(axum::http::header::CONTENT_LENGTH);
    let len_small = headers
        .get(axum::http::header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<usize>().ok())
        .map(|n| n <= DEBUG_BODY_LIMIT)
        .unwrap_or(false);
    let request = if has_len && len_small {
        let (parts, body) = request.into_parts();
        match axum::body::to_bytes(body, DEBUG_BODY_LIMIT).await {
            Ok(bytes) => {
                let text = String::from_utf8_lossy(&bytes);
                let text = text.trim();
                if !text.is_empty() {
                    let shown: String = text.chars().take(2048).collect();
                    println!(
                        "{} {method} {} BODY >>> {}{}",
                        chrono_like_now(),
                        uri.path_and_query().map(|x| x.as_str()).unwrap_or(uri.path()),
                        shown,
                        if text.chars().count() > 2048 { "…(обрезано)" } else { "" }
                    );
                }
                axum::extract::Request::from_parts(parts, axum::body::Body::from(bytes))
            }
            Err(_) => {
                eprintln!("{} {method} {}: не удалось прочитать тело", chrono_like_now(), uri.path());
                axum::extract::Request::from_parts(parts, axum::body::Body::empty())
            }
        }
    } else {
        request
    };

    let t0 = std::time::Instant::now();
    let resp = next.run(request).await;
    let ms = t0.elapsed().as_millis();
    let size = resp
        .headers()
        .get(axum::http::header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("?")
        .to_string();
    println!(
        "{} {method} {} -> {} [{ms}ms size={size} ip={addr} user={user} depth={depth} destination={dest} accept={accept} ua={ua}]",
        chrono_like_now(),
        uri.path_and_query().map(|x| x.as_str()).unwrap_or(uri.path()),
        resp.status().as_u16()
    );

    // Отладка: тело мелких XML/JSON-ответов (ошибки, OCS) — чтобы видеть,
    // что именно мы возвращаем клиенту.
    let is_err = resp.status().as_u16() >= 400;
    let ctype = resp
        .headers()
        .get(axum::http::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let (resp, rbody) = if is_err
        || (ctype.contains("xml") || ctype.contains("json"))
            && resp
                .headers()
                .get(axum::http::header::CONTENT_LENGTH)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.parse::<usize>().ok())
                .map(|n| n <= DEBUG_BODY_LIMIT)
                .unwrap_or(false)
    {
        let (parts, body) = resp.into_parts();
        match axum::body::to_bytes(body, DEBUG_BODY_LIMIT).await {
            Ok(bytes) => {
                let text = String::from_utf8_lossy(&bytes);
                let shown: String = text.trim().chars().take(2048).collect();
                if !shown.is_empty() {
                    println!(
                        "{} {method} {} RESP <<< {}{}",
                        chrono_like_now(),
                        uri.path(),
                        shown,
                        if text.chars().count() > 2048 { "…(обрезано)" } else { "" }
                    );
                }
                (axum::response::Response::from_parts(parts, axum::body::Body::from(bytes)), true)
            }
            Err(_) => (axum::response::Response::from_parts(parts, axum::body::Body::empty()), true),
        }
    } else {
        (resp, false)
    };
    let _ = rbody;
    resp
}

// ------------------------------------------------- chunked upload (/dav/uploads)
