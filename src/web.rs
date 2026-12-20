//! Other HTTP endpoints: status.php, heartbeat, avatar, static pages, logging.

use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, Uri};
use std::path::{Path, PathBuf};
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

/// GET /index.php/204 — client heartbeat: empty 204, like the real server.

pub(crate) async fn heartbeat() -> Response {
    StatusCode::NO_CONTENT.into_response()
}

/// Albums (Photos app): empty collection. A 404 here makes the client show
/// an "albums/members loading error".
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

/// Minimal valid PNG (1x1, transparent) — avatar stub.

/// The real server without a photo generates a PNG with initials and returns 200 image/png.

pub(crate) const AVATAR_PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x00, 0x01, 0x00, 0x00,
    0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE,
    0x42, 0x60, 0x82,
];

/// GET /remote.php/dav/avatars/<user>/<size>.png — avatar stub (200, PNG).

pub(crate) async fn avatar() -> Response {
    let mut resp = (StatusCode::OK, AVATAR_PNG).into_response();
    resp.headers_mut().insert("Content-Type", HeaderValue::from_static("image/png"));
    resp
}

pub(crate) fn preview_allowed(state: &crate::state::AppState, user: &str, path: &Path) -> bool {
    let root = state.user_root(user);
    if state.root_of(path) == root {
        return crate::security::authorize_read_path(state, user, path);
    }

    // A file ID can also refer to an incoming share. Check the physical path
    // against every active share instead of trusting the global file ID index.
    crate::shares::shares_for_user(state, user).iter().any(|share| {
        let Some(base) = crate::shares::share_fs_path(state, share, None) else {
            return false;
        };
        let Ok(relative) = path.strip_prefix(&base) else {
            return false;
        };
        let relative = relative.to_string_lossy().replace('\\', "/");
        let full = if relative.is_empty() {
            crate::shares::share_fs_path(state, share, None)
        } else {
            crate::shares::share_fs_path(state, share, Some(&relative))
        };
        full.as_deref() == Some(path)
            && crate::shares::effective_perms(state, user, &share.item_source) & 1 != 0
    })
}

/// GET /index.php/core/preview?fileId=... — preview: serve the file itself (no
/// scaling; fast enough for mobile thumbnails).

pub(crate) async fn preview(
    axum::extract::State(state): axum::extract::State<crate::state::AppState>,
    axum::extract::RawQuery(query): axum::extract::RawQuery,
    headers: HeaderMap,
) -> Response {
    use crate::auth::check_basic_auth;
    let Some(user) = check_basic_auth(&headers, &state) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let q = query.unwrap_or_default();
    let get_param = |name: &str| -> Option<u64> {
        let prefix = format!("{name}=");
        q.split('&')
            .find_map(|kv| kv.strip_prefix(&prefix)?.parse().ok())
    };
    let mut file_id = get_param("fileId").unwrap_or(0);
    // Path variant: file=files/<user>/<path> (Yaga/Neon, preview by name).
    let mut file_path: Option<String> = None;
    if file_id == 0 {
        if let Some(fparam) = q.split('&').find_map(|kv| kv.strip_prefix("file=")) {
            let decoded = url_decode(fparam);
            let rel = decoded
                .strip_prefix("files/")
                .unwrap_or(&decoded)
                .trim_start_matches('/');
            let rel = rel.splitn(2, '/').nth(1).unwrap_or(rel); // strip the <user>
            if !rel.is_empty() {
                file_path = Some(rel.to_string());
            }
        }
    }
    let _user_ctx = "";
    if file_id == 0 && file_path.is_none() {
        return StatusCode::NOT_FOUND.into_response();
    }
    // Round the thumbnail size to the standard grid — fewer variants in the cache.
    let req_x = get_param("x").unwrap_or(256);
    let bucket = if req_x <= 64 {
        64
    } else if req_x <= 256 {
        256
    } else {
        1024
    };

    let path = if let Some(rel) = file_path {
        // Lookup by name inside the authenticated user's root.
        let root = state.user_root(&user);
        let Some(cand) = crate::security::safe_join(&root, &rel) else {
            return StatusCode::BAD_REQUEST.into_response();
        };
        if cand.exists() {
            file_id = crate::util::file_id_of(&state, &cand);
            cand
        } else {
            eprintln!("preview: file={} не найден", rel);
            return StatusCode::NOT_FOUND.into_response();
        }
    } else {
        // Reverse lookup fileId -> path: our file_id is a hash of the full path.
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
        match paths
            .into_iter()
            .find(|p| crate::util::file_id_of(&state, std::path::Path::new(p)) == file_id)
        {
            Some(p) => std::path::PathBuf::from(p),
            None => {
                eprintln!("preview: fileId {file_id} не найден в индексе");
                return StatusCode::NOT_FOUND.into_response();
            }
        }
    };
    if !preview_allowed(&state, &user, &path) {
        eprintln!("security: denied preview user={} file_id={}", user, file_id);
        return StatusCode::FORBIDDEN.into_response();
    }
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

    // Thumbnail cache: user's system folder .rustcloud/previews.
    let Some(cache_root) = state.system_dir_of(&path) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let cache_dir = cache_root.join("previews");
    let _ = fs::create_dir_all(&cache_dir);
    let cache_path = cache_dir.join(format!("{file_id}-{mtime}-{bucket}.jpg"));
    if let Ok(bytes) = fs::read(&cache_path) {
        return image_response(bytes);
    }

    // Generation: decode the original and scale it down. Blocking work — on a separate thread.
    let src = path.clone();
    let thumb = tokio::task::spawn_blocking(move || generate_thumbnail(&src, bucket)).await;
    match thumb {
        Ok(Some(bytes)) => {
            let _ = fs::write(&cache_path, &bytes);
            image_response(bytes)
        }
        // Could not decode — stream the original instead of buffering it.
        Ok(None) => {
            let file = match tokio::fs::File::open(&path).await {
                Ok(file) => file,
                Err(_) => return StatusCode::NOT_FOUND.into_response(),
            };
            let mut response = Response::new(crate::streaming::file_body(file, md.len()));
            response.headers_mut().insert(
                "content-type",
                guess_mime(&path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default())
                    .parse()
                    .unwrap(),
            );
            response.headers_mut().insert(
                "cache-control",
                "max-age=3600".parse().unwrap(),
            );
            response.headers_mut().insert(
                "content-length",
                md.len().to_string().parse().unwrap(),
            );
            response
        }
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

/// Scaled-down image copy (JPEG). None — format not supported.

/// Preview warm-up after a file upload: generates a 256px thumbnail in the background
/// so the client's first request gets it instantly.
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
    let Some(cache_root) = state.system_dir_of(path) else { return };
    let cache_dir = cache_root.join("previews");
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

pub(crate) fn generate_thumbnail(path: &std::path::Path, bucket: u64) -> Option<Vec<u8>> {
    use image::ImageDecoder;
    let mut decoder = image::ImageReader::open(path).ok()?.into_decoder().ok()?;
    // EXIF orientation: phone photos store pixels rotated;
    // without this, thumbnails "end up sideways".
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
    (
        [("Content-Type", "text/html; charset=utf-8")],
        include_str!("../web/dist/index.html"),
    )
        .into_response()
}

pub(crate) async fn web_asset(axum::extract::Path(file): axum::extract::Path<String>) -> Response {
    let clean = file.trim_start_matches('/').replace("..", "");
    let path = PathBuf::from("web/dist/assets").join(&clean);
    match fs::read(&path) {
        Ok(bytes) => {
            let ct = if clean.ends_with(".js") {
                "application/javascript; charset=utf-8"
            } else if clean.ends_with(".css") {
                "text/css; charset=utf-8"
            } else if clean.ends_with(".svg") {
                "image/svg+xml"
            } else {
                "application/octet-stream"
            };
            ([(axum::http::header::CONTENT_TYPE, ct)], bytes).into_response()
        }
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

pub(crate) async fn index_legacy_unused() -> Response {
    (
        [("Content-Type", "text/html; charset=utf-8")],
        r##"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Rustcloud</title>
<style>
  * { box-sizing: border-box; margin: 0; padding: 0; }
  body {
    font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, Arial, sans-serif;
    background: linear-gradient(180deg, #17a3dd 0%, #0e79b8 100%);
    min-height: 100vh; display: flex; align-items: center; justify-content: center;
    padding: 24px 16px;
  }
  .card {
    width: 100%; max-width: 480px;
    background: #d7e7f4; border-radius: 14px;
    padding: 32px 28px; text-align: center;
  }
  .logo { width: 110px; height: 72px; margin: 0 auto 20px; display: block; }
  h1 { font-size: 24px; color: #222; margin-bottom: 12px; }
  p { color: #3a4750; font-size: 15px; line-height: 1.55; margin-bottom: 12px; }
  a.btn {
    display: inline-flex; align-items: center; gap: 10px;
    margin-top: 10px; padding: 12px 22px;
    background: #0e6199; color: #fff; border-radius: 8px;
    font-weight: 600; font-size: 15px; text-decoration: none;
  }
  a.btn:hover { background: #0b5280; }
  code { background: #eef5fb; border-radius: 6px; padding: 2px 6px; font-size: 13px; color: #0e6199; }
  @media (max-width: 420px) {
    .card { padding: 24px 18px; }
    .logo { width: 90px; height: 58px; }
    h1 { font-size: 20px; }
  }
</style>
</head>
<body>
<div class="card">
  <svg class="logo" viewBox="0 0 240 156" fill="none" xmlns="http://www.w3.org/2000/svg">
    <circle cx="52" cy="104" r="30" stroke="#fff" stroke-width="20"/>
    <circle cx="188" cy="104" r="30" stroke="#fff" stroke-width="20"/>
    <circle cx="120" cy="78" r="42" fill="#0e79b8"/>
    <circle cx="120" cy="78" r="42" stroke="#fff" stroke-width="20"/>
    <g fill="#fff">
      <circle cx="120" cy="78" r="26"/>
      <path d="M120 46 l4 10 h-8 z M120 110 l4 -10 h-8 z M88 78 l10 4 v-8 z M152 78 l-10 4 v-8 z
               M98 56 l10 6 l-6 6 z M142 100 l-10 -6 l6 -6 z M142 56 l-10 6 l6 6 z M98 100 l10 -6 l-6 -6 z"/>
    </g>
    <path d="M112 92 V64 h12 a8 8 0 0 1 0 16 h-12 m12 0 l8 12" stroke="#0e6199" stroke-width="5"
          fill="none" stroke-linecap="round" stroke-linejoin="round"/>
  </svg>
  <h1>Rustcloud</h1>
  <p>A lightweight, single-binary file server compatible with the official
     <strong>Nextcloud</strong> desktop and mobile apps.</p>
  <p>Your files stay in plain folders on disk — add, change or delete them directly,
     and connected clients sync instantly. No database servers, no heavy setup:
     run <code>rustcloud</code>, connect a client, done.</p>
  <a class="btn" href="https://github.com/keeojxexod/rustcloud">
    <svg width="18" height="18" viewBox="0 0 16 16" fill="currentColor">
      <path d="M8 0C3.58 0 0 3.58 0 8c0 3.54 2.29 6.53 5.47 7.59.4.07.55-.17.55-.38
               0-.19-.01-.82-.01-1.49-2.01.37-2.53-.49-2.69-.94-.09-.23-.48-.94-.82-1.13
               -.28-.15-.68-.52-.01-.53.63-.01 1.08.58 1.23.82.72 1.21 1.87.87 2.33.66
               .07-.52.28-.87.51-1.07-1.78-.2-3.64-.89-3.64-3.95 0-.87.31-1.59.82-2.15
               -.08-.2-.36-1.02.08-2.12 0 0 .67-.21 2.2.82.64-.18 1.32-.27 2-.27s1.36.09
               2 .27c1.53-1.04 2.2-.82 2.2-.82.44 1.1.16 1.92.08 2.12.51.56.82 1.27.82
               2.15 0 3.07-1.87 3.75-3.65 3.95.29.25.54.73.54 1.48 0 1.07-.01 1.93-.01
               2.2 0 .21.15.46.55.38A8.01 8.01 0 0 0 16 8c0-4.42-3.58-8-8-8z"/>
    </svg>
    GitHub
  </a>
</div>
</body>
</html>"##,
    )
        .into_response()
}

/// Logging of all requests: method, path, key headers and response status.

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

    // Debug mode: log the request body (and small responses in full).
    // Bodies larger than DEBUG_BODY_LIMIT and streamed (chunked) ones are left alone
    // so as not to break file uploads.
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

    // Debug: body of small XML/JSON responses (errors, OCS) — to see
    // exactly what we return to the client.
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

/// Login from the Authorization header (for preview by file= path).
fn _user_ctx_user(state: &crate::state::AppState, headers: &HeaderMap) -> String {
    use crate::auth::check_basic_auth;
    check_basic_auth(headers, state).unwrap_or_default()
}
