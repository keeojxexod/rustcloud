//! Nextcloud-compatible user avatars.
//!
//! Files are private to the user's storage and live below `.rustcloud/avatars`:
//! - `default.png` — deterministic geometric avatar, generated once;
//! - `custom.png` — the user's uploaded avatar, normalized to a 512px PNG;
//! - `default-*` / `custom-*` — cached representations in requested sizes.

use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use axum::extract::{Multipart, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use image::{ImageDecoder, ImageFormat, Rgba, RgbaImage};
use sha2::{Digest, Sha256};

use crate::auth::{check_basic_auth, unauthorized};
use crate::state::AppState;
use crate::util::{etag_of, url_decode_path};

const AVATAR_SIZE: u32 = 512;
const MAX_AVATAR_UPLOAD: usize = 20 * 1024 * 1024;
const MIN_AVATAR_SIZE: u32 = 1;
const MAX_AVATAR_SIZE: u32 = 1024;

static AVATAR_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

fn lock() -> std::sync::MutexGuard<'static, ()> {
    AVATAR_LOCK.get_or_init(|| Mutex::new(())).lock().unwrap()
}

fn avatar_dir(state: &AppState, user: &str) -> PathBuf {
    state.system_dir(user).join("avatars")
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum AvatarFormat {
    Png,
    Jpeg,
}

impl AvatarFormat {
    fn content_type(self) -> &'static str {
        match self {
            Self::Png => "image/png",
            Self::Jpeg => "image/jpeg",
        }
    }

    fn image_format(self) -> ImageFormat {
        match self {
            Self::Png => ImageFormat::Png,
            Self::Jpeg => ImageFormat::Jpeg,
        }
    }

    fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
        }
    }
}

#[derive(Debug)]
struct AvatarRequest {
    user: String,
    size: u32,
    format: AvatarFormat,
    dark: bool,
}

fn parse_size(value: &str) -> Option<u32> {
    let size = value.parse::<u32>().ok()?;
    (MIN_AVATAR_SIZE..=MAX_AVATAR_SIZE)
        .contains(&size)
        .then_some(size)
}

fn parse_avatar_request(uri: &Uri) -> Option<AvatarRequest> {
    let path = url_decode_path(uri.path());
    let (rest, dav) = if let Some(rest) = path.strip_prefix("/remote.php/dav/avatars/") {
        (rest, true)
    } else if let Some(rest) = path.strip_prefix("/index.php/avatar/") {
        (rest, false)
    } else {
        return None;
    };
    let parts: Vec<&str> = rest.split('/').filter(|part| !part.is_empty()).collect();
    let (user, size, format, dark) = match (dav, parts.as_slice()) {
        (true, [user, file]) => {
            let (size, extension) = file.rsplit_once('.')?;
            let format = match extension.to_ascii_lowercase().as_str() {
                "png" => AvatarFormat::Png,
                "jpeg" | "jpg" => AvatarFormat::Jpeg,
                _ => return None,
            };
            (*user, parse_size(size)?, format, false)
        }
        (false, [user, size]) => (*user, parse_size(size)?, AvatarFormat::Png, false),
        (false, [user, size, "dark"]) => (*user, parse_size(size)?, AvatarFormat::Png, true),
        _ => return None,
    };
    if user.is_empty() || user == "." || user == ".." || user.contains(['/', '\\', ':']) {
        return None;
    }
    Some(AvatarRequest {
        user: user.to_string(),
        size,
        format,
        dark,
    })
}

fn rounded_rect_contains(
    x: u32,
    y: u32,
    left: u32,
    top: u32,
    right: u32,
    bottom: u32,
    radius: u32,
) -> bool {
    if x < left || x >= right || y < top || y >= bottom {
        return false;
    }
    let cx = if x < left + radius {
        left + radius
    } else if x >= right - radius {
        right - radius - 1
    } else {
        return true;
    };
    let cy = if y < top + radius {
        top + radius
    } else if y >= bottom - radius {
        bottom - radius - 1
    } else {
        return true;
    };
    let dx = x as i64 - cx as i64;
    let dy = y as i64 - cy as i64;
    dx * dx + dy * dy <= radius as i64 * radius as i64
}

fn fill_rounded_rect(
    image: &mut RgbaImage,
    left: u32,
    top: u32,
    right: u32,
    bottom: u32,
    radius: u32,
    color: Rgba<u8>,
) {
    for y in top..bottom {
        for x in left..right {
            if rounded_rect_contains(x, y, left, top, right, bottom, radius) {
                image.put_pixel(x, y, color);
            }
        }
    }
}

/// A restrained identicon: one muted background color and a light, horizontally
/// symmetric geometric pattern. Transparency outside the rounded square keeps
/// it readable on both light and dark interfaces; there are no letters.
fn generate_default(user: &str) -> RgbaImage {
    const BACKGROUNDS: [[u8; 3]; 6] = [
        [71, 85, 105],
        [70, 93, 120],
        [76, 93, 110],
        [85, 95, 115],
        [65, 100, 110],
        [92, 82, 110],
    ];
    let hash = Sha256::digest(user.as_bytes());
    let background = BACKGROUNDS[hash[0] as usize % BACKGROUNDS.len()];
    let mut image = RgbaImage::from_pixel(AVATAR_SIZE, AVATAR_SIZE, Rgba([0, 0, 0, 0]));
    fill_rounded_rect(
        &mut image,
        0,
        0,
        AVATAR_SIZE,
        AVATAR_SIZE,
        112,
        Rgba([background[0], background[1], background[2], 255]),
    );

    let mut pattern = [[false; 5]; 5];
    let mut bit = 1usize;
    for row in 0..5 {
        for col in 0..3 {
            pattern[row][col] = (hash[bit % hash.len()] >> (bit % 8)) & 1 == 1;
            pattern[row][4 - col] = pattern[row][col];
            bit += 1;
        }
    }
    if !pattern.iter().flatten().any(|filled| *filled) {
        pattern[2][2] = true;
    }
    if pattern.iter().flatten().all(|filled| *filled) {
        for (row, col) in [(0, 0), (0, 4), (4, 0), (4, 4)] {
            pattern[row][col] = false;
        }
    }

    const CELL: u32 = 56;
    const GAP: u32 = 16;
    let start = (AVATAR_SIZE - (5 * CELL + 4 * GAP)) / 2;
    for row in 0..5 {
        for col in 0..5 {
            if !pattern[row][col] {
                continue;
            }
            let left = start + col as u32 * (CELL + GAP);
            let top = start + row as u32 * (CELL + GAP);
            fill_rounded_rect(
                &mut image,
                left,
                top,
                left + CELL,
                top + CELL,
                12,
                Rgba([226, 232, 240, 255]),
            );
        }
    }
    image
}

fn encode_image(image: &image::DynamicImage, format: AvatarFormat) -> std::io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut bytes), format.image_format())
        .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))?;
    Ok(bytes)
}

fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("avatar");
    let temporary = path.with_file_name(format!(".{name}.{}.tmp", rand::random::<u64>()));
    fs::write(&temporary, bytes)?;
    if path.exists() {
        let _ = fs::remove_file(path);
    }
    if let Err(error) = fs::rename(&temporary, path) {
        let _ = fs::remove_file(&temporary);
        return Err(error);
    }
    Ok(())
}

fn ensure_default(dir: &Path, user: &str) -> std::io::Result<PathBuf> {
    fs::create_dir_all(dir)?;
    let path = dir.join("default.png");
    if !path.exists() {
        let image = image::DynamicImage::ImageRgba8(generate_default(user));
        let bytes = encode_image(&image, AvatarFormat::Png)?;
        write_atomic(&path, &bytes)?;
    }
    Ok(path)
}

fn remove_cached(dir: &Path, kind: &str) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with(&format!("{kind}-")) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

fn store_custom(dir: &Path, user: &str, bytes: &[u8]) -> Result<(), UploadError> {
    let _guard = lock();
    ensure_default(dir, user)?;
    let image = normalize_upload(bytes)?;
    let png = encode_image(&image, AvatarFormat::Png)?;
    write_atomic(&dir.join("custom.png"), &png)?;
    remove_cached(dir, "custom");
    Ok(())
}

fn delete_custom(dir: &Path, user: &str) -> std::io::Result<()> {
    let _guard = lock();
    ensure_default(dir, user)?;
    match fs::remove_file(dir.join("custom.png")) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    remove_cached(dir, "custom");
    Ok(())
}

struct RenderedAvatar {
    bytes: Vec<u8>,
    etag: String,
    custom: bool,
    format: AvatarFormat,
}

fn render_avatar(
    dir: &Path,
    user: &str,
    size: u32,
    format: AvatarFormat,
    dark: bool,
) -> std::io::Result<RenderedAvatar> {
    let _guard = lock();
    let default = ensure_default(dir, user)?;
    let custom_path = dir.join("custom.png");
    let custom = custom_path.exists();
    let master = if custom { &custom_path } else { &default };
    let kind = if custom { "custom" } else { "default" };
    let suffix = if dark { "-dark" } else { "" };
    let cached = dir.join(format!("{kind}-{size}{suffix}.{}", format.extension()));
    if !cached.exists() {
        let source = image::open(master)
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))?
            .to_rgba8();
        let mut resized =
            image::imageops::resize(&source, size, size, image::imageops::FilterType::Lanczos3);
        let bytes = if format == AvatarFormat::Jpeg {
            // JPEG has no alpha channel. Composite transparent corners instead
            // of turning them black; PNG retains transparency in both themes.
            let background = if dark {
                [17, 24, 39, 255]
            } else {
                [255, 255, 255, 255]
            };
            for pixel in resized.pixels_mut() {
                let alpha = pixel.0[3] as u16;
                for channel in 0..3 {
                    pixel.0[channel] = ((pixel.0[channel] as u16 * alpha
                        + background[channel] as u16 * (255 - alpha)
                        + 127)
                        / 255) as u8;
                }
                pixel.0[3] = 255;
            }
            let rgb = image::DynamicImage::ImageRgba8(resized).to_rgb8();
            encode_image(&image::DynamicImage::ImageRgb8(rgb), format)?
        } else {
            encode_image(&image::DynamicImage::ImageRgba8(resized), format)?
        };
        write_atomic(&cached, &bytes)?;
    }
    let bytes = fs::read(&cached)?;
    let etag = etag_of(&cached);
    Ok(RenderedAvatar {
        bytes,
        etag,
        custom,
        format,
    })
}

#[derive(Debug, Eq, PartialEq)]
enum UploadError {
    Io,
    InvalidImage,
    NotSquare,
    TooLarge,
}

impl From<std::io::Error> for UploadError {
    fn from(_: std::io::Error) -> Self {
        Self::Io
    }
}

fn normalize_upload(bytes: &[u8]) -> Result<image::DynamicImage, UploadError> {
    if bytes.len() > MAX_AVATAR_UPLOAD {
        return Err(UploadError::TooLarge);
    }
    let format = image::guess_format(bytes).map_err(|_| UploadError::InvalidImage)?;
    if !matches!(format, ImageFormat::Png | ImageFormat::Jpeg) {
        return Err(UploadError::InvalidImage);
    }
    let reader = image::ImageReader::with_format(Cursor::new(bytes), format);
    let mut decoder = reader
        .into_decoder()
        .map_err(|_| UploadError::InvalidImage)?;
    let orientation = decoder
        .orientation()
        .unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut image =
        image::DynamicImage::from_decoder(decoder).map_err(|_| UploadError::InvalidImage)?;
    image.apply_orientation(orientation);
    if image.width() != image.height() {
        return Err(UploadError::NotSquare);
    }
    Ok(image.resize_exact(
        AVATAR_SIZE,
        AVATAR_SIZE,
        image::imageops::FilterType::Lanczos3,
    ))
}

fn upload_error(error: UploadError) -> Response {
    let (status, message) = match error {
        UploadError::TooLarge => (
            StatusCode::PAYLOAD_TOO_LARGE,
            "Avatar file is too big (maximum 20 MB)",
        ),
        UploadError::InvalidImage => (
            StatusCode::BAD_REQUEST,
            "Avatar must be a valid PNG or JPEG image",
        ),
        UploadError::NotSquare => (StatusCode::BAD_REQUEST, "Avatar image must be square"),
        UploadError::Io => {
            eprintln!("avatar: failed to store uploaded image");
            (StatusCode::INTERNAL_SERVER_ERROR, "Could not store avatar")
        }
    };
    (
        status,
        axum::Json(serde_json::json!({"data": {"message": message}})),
    )
        .into_response()
}

/// GET avatar by Nextcloud web or DAV URL. Reads remain public, like Nextcloud.
pub(crate) async fn get(State(state): State<AppState>, uri: Uri, headers: HeaderMap) -> Response {
    let Some(request) = parse_avatar_request(&uri) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if !state.users.contains_key(&request.user) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let dir = avatar_dir(&state, &request.user);
    let user = request.user.clone();
    let task_user = user.clone();
    let rendered = tokio::task::spawn_blocking(move || {
        render_avatar(&dir, &task_user, request.size, request.format, request.dark)
    })
    .await;
    let rendered = match rendered {
        Ok(Ok(rendered)) => rendered,
        Ok(Err(error)) => {
            eprintln!("avatar: failed to render {user}: {error}");
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        }
        Err(error) => {
            eprintln!("avatar: rendering task failed: {error}");
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        }
    };
    if headers
        .get(axum::http::header::IF_NONE_MATCH)
        .and_then(|value| value.to_str().ok())
        == Some(rendered.etag.as_str())
    {
        let mut response = StatusCode::NOT_MODIFIED.into_response();
        response.headers_mut().insert(
            axum::http::header::ETAG,
            HeaderValue::from_str(&rendered.etag).unwrap(),
        );
        return response;
    }
    let mut response = (StatusCode::OK, rendered.bytes).into_response();
    let headers = response.headers_mut();
    headers.insert(
        axum::http::header::CONTENT_TYPE,
        HeaderValue::from_static(rendered.format.content_type()),
    );
    headers.insert(
        axum::http::header::CACHE_CONTROL,
        HeaderValue::from_static("no-cache"),
    );
    headers.insert(
        axum::http::header::ETAG,
        HeaderValue::from_str(&rendered.etag).unwrap(),
    );
    headers.insert(
        "x-nc-is-custom-avatar",
        HeaderValue::from_static(if rendered.custom { "1" } else { "0" }),
    );
    response
}

/// POST /index.php/avatar/ with multipart field `files[]` (Nextcloud also uses
/// `files`). The authenticated user, not a URL parameter, selects the storage.
pub(crate) async fn upload(
    State(state): State<AppState>,
    headers: HeaderMap,
    mut multipart: Multipart,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    let mut uploaded = None;
    loop {
        let mut field = match multipart.next_field().await {
            Ok(Some(field)) => field,
            Ok(None) => break,
            Err(error) => {
                eprintln!("avatar: invalid multipart body: {error}");
                return StatusCode::BAD_REQUEST.into_response();
            }
        };
        if !matches!(field.name(), Some("files" | "files[]")) {
            continue;
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = match field.chunk().await {
            Ok(chunk) => chunk,
            Err(error) => {
                eprintln!("avatar: failed to read multipart field: {error}");
                return StatusCode::BAD_REQUEST.into_response();
            }
        } {
            if bytes.len() + chunk.len() > MAX_AVATAR_UPLOAD {
                return upload_error(UploadError::TooLarge);
            }
            bytes.extend_from_slice(&chunk);
        }
        uploaded = Some(bytes);
        break;
    }
    let Some(bytes) = uploaded else {
        return upload_error(UploadError::InvalidImage);
    };
    let dir = avatar_dir(&state, &user);
    let result = tokio::task::spawn_blocking(move || store_custom(&dir, &user, &bytes)).await;
    match result {
        Ok(Ok(())) => axum::Json(serde_json::json!({"status": "success"})).into_response(),
        Ok(Err(error)) => upload_error(error),
        Err(error) => {
            eprintln!("avatar: upload task failed: {error}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// DELETE /index.php/avatar/ removes only the custom image. As in Nextcloud,
/// the deterministic default avatar immediately becomes active again.
pub(crate) async fn delete(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    let dir = avatar_dir(&state, &user);
    let task_user = user.clone();
    let result = tokio::task::spawn_blocking(move || delete_custom(&dir, &task_user)).await;
    match result {
        Ok(Ok(())) => axum::Json(serde_json::json!({})).into_response(),
        Ok(Err(error)) => {
            eprintln!("avatar: failed to delete avatar for {user}: {error}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
        Err(error) => {
            eprintln!("avatar: delete task failed: {error}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "rustcloud-avatar-test-{tag}-{}-{}",
            std::process::id(),
            rand::random::<u64>()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn square_png(color: Rgba<u8>) -> Vec<u8> {
        let image = image::DynamicImage::ImageRgba8(RgbaImage::from_pixel(32, 32, color));
        encode_image(&image, AvatarFormat::Png).unwrap()
    }

    #[test]
    fn default_is_deterministic_private_and_saved() {
        let dir = test_dir("default");
        let first = generate_default("demo");
        let second = generate_default("demo");
        assert_eq!(first, second);
        assert_eq!(first.dimensions(), (512, 512));
        assert_eq!(first.get_pixel(0, 0).0[3], 0);
        assert_eq!(first.get_pixel(256, 256).0[3], 255);

        let path = ensure_default(&dir, "demo").unwrap();
        assert_eq!(path, dir.join("default.png"));
        assert!(path.exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn upload_and_delete_restore_the_default_avatar() {
        let dir = test_dir("lifecycle");
        let original = render_avatar(&dir, "demo", 64, AvatarFormat::Png, false).unwrap();
        assert!(!original.custom);
        let jpeg = render_avatar(&dir, "demo", 64, AvatarFormat::Jpeg, false).unwrap();
        assert_eq!(image::load_from_memory(&jpeg.bytes).unwrap().width(), 64);
        let dark = render_avatar(&dir, "demo", 64, AvatarFormat::Png, true).unwrap();
        assert!(!dark.custom);
        assert_eq!(image::load_from_memory(&dark.bytes).unwrap().height(), 64);

        store_custom(&dir, "demo", &square_png(Rgba([200, 30, 30, 255]))).unwrap();
        let custom = render_avatar(&dir, "demo", 64, AvatarFormat::Png, false).unwrap();
        assert!(custom.custom);
        assert_ne!(custom.bytes, original.bytes);
        assert!(dir.join("custom.png").exists());

        delete_custom(&dir, "demo").unwrap();
        let restored = render_avatar(&dir, "demo", 64, AvatarFormat::Png, false).unwrap();
        assert!(!restored.custom);
        assert_eq!(restored.bytes, original.bytes);
        assert!(!dir.join("custom.png").exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn upload_validation_accepts_only_square_png_or_jpeg() {
        assert!(matches!(
            normalize_upload(b"not an image"),
            Err(UploadError::InvalidImage)
        ));
        let rectangular =
            image::DynamicImage::ImageRgba8(RgbaImage::from_pixel(20, 10, Rgba([0, 0, 0, 255])));
        let bytes = encode_image(&rectangular, AvatarFormat::Png).unwrap();
        assert!(matches!(
            normalize_upload(&bytes),
            Err(UploadError::NotSquare)
        ));
        assert!(normalize_upload(&square_png(Rgba([1, 2, 3, 255]))).is_ok());
    }

    #[test]
    fn parses_web_and_dav_avatar_urls() {
        let web = parse_avatar_request(&Uri::from_static("/index.php/avatar/demo/512")).unwrap();
        assert_eq!(web.user, "demo");
        assert_eq!(web.size, 512);
        assert_eq!(web.format, AvatarFormat::Png);
        assert!(!web.dark);

        let dav = parse_avatar_request(&Uri::from_static("/remote.php/dav/avatars/demo/128.jpeg"))
            .unwrap();
        assert_eq!(dav.size, 128);
        assert_eq!(dav.format, AvatarFormat::Jpeg);

        let dark =
            parse_avatar_request(&Uri::from_static("/index.php/avatar/demo/64/dark")).unwrap();
        assert!(dark.dark);
        assert!(parse_avatar_request(&Uri::from_static("/index.php/avatar/../512")).is_none());
        assert!(
            parse_avatar_request(&Uri::from_static("/remote.php/dav/avatars/demo/2048.png"))
                .is_none()
        );
    }
}
