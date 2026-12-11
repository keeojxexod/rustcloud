//! Прочие HTTP-эндпоинты: status.php, heartbeat, аватар, статика, логирование.

use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};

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
    use crate::index::path_str;
    let Some(user) = check_basic_auth(&headers, &state) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let _ = user;
    let q = query.unwrap_or_default();
    let file_id: u64 = q
        .split('&')
        .find_map(|kv| kv.strip_prefix("fileId="))
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    if file_id == 0 {
        return StatusCode::NOT_FOUND.into_response();
    }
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
    for p in paths {
        if crate::util::file_id_of(std::path::Path::new(&p)) == file_id {
            if let Ok(bytes) = std::fs::read(&p) {
                let mime = guess_mime(
                    &std::path::Path::new(&p)
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                );
                let mime_header = HeaderValue::from_str(mime)
                    .unwrap_or(HeaderValue::from_static("application/octet-stream"));
                return (
                    [
                        ("content-type", mime_header),
                        ("cache-control", HeaderValue::from_static("max-age=3600")),
                    ],
                    bytes,
                )
                    .into_response();
            }
        }
    }
    StatusCode::NOT_FOUND.into_response()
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
    let resp = next.run(request).await;
    println!(
        "{} {method} {} -> {} [ip={addr} user={user} depth={depth} destination={dest} accept={accept} ua={ua}]",
        chrono_like_now(),
        uri.path(),
        resp.status().as_u16()
    );
    resp
}

// ------------------------------------------------- chunked upload (/dav/uploads)
