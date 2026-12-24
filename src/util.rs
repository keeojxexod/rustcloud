//! Helper functions: dates, etag, encoding, mime, file operations.
use std::collections::hash_map::DefaultHasher;
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use axum::http::{HeaderMap, Uri};

/// Public origin used in share and other absolute client links. Configured
/// public URL has priority; otherwise use forwarded/request authority and
/// protocol instead of a hard-coded development address.
pub(crate) fn public_base_url(
    state: &crate::state::AppState,
    headers: &HeaderMap,
    uri: &Uri,
) -> String {
    if let Some(configured) = &state.public_base_url {
        return configured.trim_end_matches('/').to_string();
    }

    let forwarded = headers.contains_key("x-forwarded-proto")
        || headers.contains_key("x-forwarded-host");
    let scheme = headers
        .get("x-forwarded-proto")
        .and_then(|value| value.to_str().ok())
        .map(|value| value.split(',').next().unwrap_or(value).trim())
        .filter(|value| !value.is_empty())
        .or_else(|| uri.scheme_str())
        .unwrap_or("http");
    let host = headers
        .get("x-forwarded-host")
        .or_else(|| headers.get(axum::http::header::HOST))
        .and_then(|value| value.to_str().ok())
        .map(|value| value.split(',').next().unwrap_or(value).trim())
        .filter(|value| !value.is_empty())
        .or_else(|| uri.authority().map(|authority| authority.as_str()));

    let Some(host) = host else {
        return format!("{scheme}://127.0.0.1:{}", state.port);
    };
    let has_port = host.starts_with('[') && host.contains("]:")
        || host.rsplit_once(':').is_some_and(|(_, port)| port.parse::<u16>().is_ok());
    let default_port = (scheme == "http" && state.port == 80)
        || (scheme == "https" && state.port == 443);
    let forwarded_default = forwarded && (scheme == "http" || scheme == "https");
    if has_port || default_port || forwarded_default {
        format!("{scheme}://{host}")
    } else if host.starts_with('[') {
        format!("{scheme}://{host}:{}", state.port)
    } else if host.contains(':') {
        format!("{scheme}://[{host}]:{}", state.port)
    } else {
        format!("{scheme}://{host}:{}", state.port)
    }
}

/// ETag from an already fetched metadata snapshot. Keeping this separate
/// avoids repeating filesystem metadata calls while building DAV responses.
pub(crate) fn etag_from_modified(modified: Option<SystemTime>, len: u64) -> String {
    let mut h = DefaultHasher::new();
    modified
        .map(|t| t.duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0))
        .hash(&mut h);
    len.hash(&mut h);
    format!("\"{:016x}\"", h.finish())
}

pub(crate) fn etag_of(path: &Path) -> String {
    let md = fs::metadata(path).expect("etag: metadata");
    etag_from_modified(md.modified().ok(), md.len())
}

/// Numeric id stable across runs: hash of the path relative to the storage
/// root (all slashes '/'). A full absolute path won't do — canonicalization
/// and \\?\ prefixes change the string, and all fileIds "drift" between restarts.
pub(crate) fn file_id_fallback(path: &Path, root: &Path) -> u64 {
    let rel = path.strip_prefix(root).unwrap_or(path);
    let norm = rel.to_string_lossy().replace('\\', "/");
    let mut h = DefaultHasher::new();
    norm.hash(&mut h);
    h.finish() % 10_000_000_000
}

pub(crate) fn file_id_of(state: &crate::state::AppState, path: &Path) -> u64 {
    let fallback = file_id_fallback(path, &state.root_of(path));
    // Read-only: a missing id is a stable path hash. Write paths persist ids
    // in the index so renames can preserve them later.
    crate::index::fileid_get(state, path).unwrap_or(fallback)
}

pub(crate) fn http_date_from_modified(modified: Option<SystemTime>) -> String {
    let secs = modified
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    httpdate::fmt_http_date(UNIX_EPOCH + std::time::Duration::from_secs(secs))
}

pub(crate) fn http_date(path: &Path) -> String {
    let modified = fs::metadata(path).ok().and_then(|m| m.modified().ok());
    http_date_from_modified(modified)
}

pub(crate) fn guess_mime(name: &str) -> &'static str {
    let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        // Text, PDF, office documents, spreadsheets and presentations.
        "txt" | "md" | "log" => "text/plain",
        "csv" => "text/csv",
        "pdf" => "application/pdf",
        "doc" | "dot" => "application/msword",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "docm" => "application/vnd.ms-word.document.macroEnabled.12",
        "dotx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.template",
        "dotm" => "application/vnd.ms-word.template.macroEnabled.12",
        "xls" | "xlt" | "xla" => "application/vnd.ms-excel",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "xlam" => "application/vnd.ms-excel.addin.macroEnabled.12",
        "xlsm" => "application/vnd.ms-excel.sheet.macroEnabled.12",
        "xlsb" => "application/vnd.ms-excel.sheet.binary.macroEnabled.12",
        "xltx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.template",
        "xltm" => "application/vnd.ms-excel.template.macroEnabled.12",
        "ppt" | "pps" | "pot" => "application/vnd.ms-powerpoint",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "pptm" => "application/vnd.ms-powerpoint.presentation.macroEnabled.12",
        "ppsx" => "application/vnd.openxmlformats-officedocument.presentationml.slideShow",
        "ppsm" => "application/vnd.ms-powerpoint.slideShow.macroEnabled.12",
        "potx" => "application/vnd.openxmlformats-officedocument.presentationml.template",
        "potm" => "application/vnd.ms-powerpoint.template.macroEnabled.12",
        "rtf" => "application/rtf",
        "odt" => "application/vnd.oasis.opendocument.text",
        "ods" => "application/vnd.oasis.opendocument.spreadsheet",
        "odp" => "application/vnd.oasis.opendocument.presentation",
        "ott" => "application/vnd.oasis.opendocument.text-template",
        "ots" => "application/vnd.oasis.opendocument.spreadsheet-template",
        "otp" => "application/vnd.oasis.opendocument.presentation-template",
        "epub" => "application/epub+zip",
        // Images.
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "svg" => "image/svg+xml",
        "ico" => "image/vnd.microsoft.icon",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "tif" | "tiff" => "image/tiff",
        "avif" => "image/avif",
        "heic" => "image/heic",
        "heif" => "image/heif",
        // Audio.
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "ogg" | "oga" | "opus" => "audio/ogg",
        "flac" => "audio/flac",
        "aac" => "audio/aac",
        "m4a" | "m4b" => "audio/mp4",
        "wma" => "audio/x-ms-wma",
        "aif" | "aiff" => "audio/aiff",
        "mid" | "midi" => "audio/midi",
        "weba" => "audio/webm",
        // Video.
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "mkv" => "video/x-matroska",
        "avi" => "video/x-msvideo",
        "mov" => "video/quicktime",
        "mpeg" | "mpg" => "video/mpeg",
        "ogv" => "video/ogg",
        "wmv" => "video/x-ms-wmv",
        "m4v" => "video/x-m4v",
        "flv" => "video/x-flv",
        "mts" | "m2ts" => "video/mp2t",
        // Archives.
        "zip" => "application/zip",
        "rar" => "application/x-rar",
        "7z" => "application/x-7z-compressed",
        "tar" => "application/x-tar",
        "gz" | "tgz" => "application/gzip",
        "bz2" => "application/x-bzip2",
        "xz" => "application/x-xz",
        "bz" => "application/x-bzip",
        "z" => "application/x-compress",
        "lzma" => "application/x-lzma",
        "lz4" => "application/lz4",
        "zst" => "application/zstd",
        "cab" => "application/vnd.ms-cab-compressed",
        // Other text and structured formats.
        "html" | "htm" => "text/html",
        "css" => "text/css",
        "js" => "text/javascript",
        "json" => "application/json",
        "xml" => "application/xml",
        _ => "application/octet-stream",
    }
}

pub(crate) fn base64_decode(s: &str) -> Option<String> {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut acc: u32 = 0;
    let mut bits = 0u32;
    let mut out = Vec::new();
    for c in s.bytes() {
        if c == b'=' || c == b'\r' || c == b'\n' {
            continue;
        }
        let v = TABLE.iter().position(|&t| t == c)? as u32;
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((acc >> bits) & 0xFF) as u8);
        }
    }
    String::from_utf8(out).ok()
}

/// URL-encode a path component / file name.
pub(crate) fn url_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// URL-decode without external crates (sufficient for paths).

pub(crate) fn url_decode(s: &str) -> String {
    url_decode_ex(s, true)
}

/// Decoder for URL paths: '+' stays '+' (in a path it is a literal plus,
/// not a space — otherwise names like "Threes+v3.1_(arm7+++arm64).apk" break).
pub(crate) fn url_decode_path(s: &str) -> String {
    url_decode_ex(s, false)
}

fn url_decode_ex(s: &str, plus_as_space: bool) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' if i + 2 < bytes.len() => {
                let hex = &s[i + 1..i + 3];
                if let Ok(v) = u8::from_str_radix(hex, 16) {
                    out.push(v);
                    i += 3;
                } else {
                    out.push(b'%');
                    i += 1;
                }
            }
            b'+' if plus_as_space => {
                out.push(b' ');
                i += 1;
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Strips the query and decodes.

pub(crate) fn parse_range(v: &str, total: u64) -> Option<(u64, u64)> {
    if total == 0 {
        return None;
    }
    let spec = v.strip_prefix("bytes=")?;
    let (a, b) = spec.split_once('-')?;
    if a.is_empty() {
        // last N bytes
        let n: u64 = b.parse().ok()?;
        if n == 0 {
            return None; // invalid, ignore (respond with a full 200)
        }
        let start = total.saturating_sub(n);
        return Some((start, total - 1));
    }
    let start: u64 = a.parse().ok()?;
    if start >= total {
        return None;
    }
    let end: u64 = if b.is_empty() {
        total - 1
    } else {
        match b.parse::<u64>() {
            Ok(e) => e.min(total - 1),
            Err(_) => return None,
        }
    };
    if start > end {
        return None;
    }
    Some((start, end))
}

pub(crate) fn encode_href(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for b in path.as_bytes() {
        match b {
            b'/' => out.push('/'),
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*b as char)
            }
            other => out.push_str(&format!("%{:02X}", other)),
        }
    }
    out
}

/// Real quota: used by the user's files, free on disk.

/// Sets the file's modification time (unix seconds).
pub(crate) fn set_mtime(path: &Path, secs: u64) -> std::io::Result<()> {
    let time = UNIX_EPOCH + std::time::Duration::from_secs(secs);
    let file = fs::OpenOptions::new().write(true).open(path)?;
    file.set_modified(time)
}

pub(crate) fn remove_recursive(path: &Path) -> std::io::Result<()> {    if path.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    }
}

/// Copy a file or folder recursively (analogous to shutil.copy2/copytree).

pub(crate) fn fs_extra_copy(src: &Path, dst: &Path) -> std::io::Result<()> {
    if src.is_dir() {
        fs::create_dir_all(dst)?;
        for entry in fs::read_dir(src)? {
            let entry = entry?;
            let to = dst.join(entry.file_name());
            fs_extra_copy(&entry.path(), &to)?;
        }
        Ok(())
    } else {
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::copy(src, dst)?;
        Ok(())
    }
}

// ---------------------------------------------------------------- public endpoints

pub(crate) fn chrono_like_now() -> String {
    let d = std::time::SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let secs = d.as_secs();
    // UTC: good enough for debugging; month/day are computed simply via civil date.
    let days = secs / 86400;
    let (y, m, dd) = civil_from_days(days as i64);
    let rest = secs % 86400;
    format!("{y:04}-{m:02}-{dd:02} {:02}:{:02}:{:02}", rest / 3600, rest % 3600 / 60, rest % 60)
}

/// Howard Hinnant's algorithm (civil date from a day number).

pub(crate) fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Recursive collection of files (path, size, mtime_ms) — used only at startup.

pub(crate) static ETAG_SALT: std::sync::OnceLock<u64> = std::sync::OnceLock::new();

/// Load/create a persistent etag salt from a file next to index.db.
///
/// The salt must survive restarts: otherwise the etag of every folder changes
/// on each server start and clients consider all files modified (on Android
/// this causes mass false conflicts).
pub(crate) fn init_etag_salt(state: &crate::state::AppState) {
    let salt_path = state.data_dir.join(".etag-salt");
    let salt = std::fs::read_to_string(&salt_path)
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .unwrap_or_else(|| {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            std::time::SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
                .hash(&mut h);
            let s = h.finish();
            let _ = std::fs::write(&salt_path, format!("{s}\n"));
            s
        });
    let _ = ETAG_SALT.set(salt);
}

pub(crate) fn etag_salt() -> u64 {
    *ETAG_SALT.get_or_init(|| {
        // Fallback if init_etag_salt was not called (e.g. in tests).
        0
    })
}

/// Stable etag: changes on every content change (mtime_ns + size).
pub(crate) fn etag_from_stats(size: u64, nfiles: u64, maxmtime: i64) -> String {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    etag_salt().hash(&mut h);
    size.hash(&mut h);
    nfiles.hash(&mut h);
    maxmtime.hash(&mut h);
    format!("\"{:016x}\"", h.finish())
}

pub(crate) fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

// ---------------------------------------------------------------- PROPFIND

/// remoteId in the Nextcloud format: {fileId:0>8}oc{instance}. Clients (Android,
/// iOS) compute fileId by cutting off everything from the first "oc" — without
/// the separator they get fileId = -1 and mark the upload as failed.
pub(crate) fn nc_remote_id(fid: u64) -> String {
    format!("{fid:08}ocrustcloud")
}

#[cfg(test)]
mod metadata_tests {
    use super::{etag_from_modified, etag_of, http_date, http_date_from_modified};

    #[test]
    fn metadata_helpers_match_path_helpers() {
        let path = std::env::temp_dir().join(format!(
            "rustcloud-metadata-test-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::write(&path, b"content").unwrap();
        let metadata = std::fs::metadata(&path).unwrap();
        let modified = metadata.modified().ok();
        assert_eq!(
            etag_from_modified(modified, metadata.len()),
            etag_of(&path)
        );
        assert_eq!(http_date_from_modified(modified), http_date(&path));
        let _ = std::fs::remove_file(&path);
    }
}

#[cfg(test)]
mod remote_id_tests {
    use super::nc_remote_id;

    #[test]
    fn nc_remote_id_format_matches_nextcloud() {
        assert_eq!(nc_remote_id(42), "00000042ocrustcloud");
        // fileId is computed by the client as the part before the first "oc"
        let id = nc_remote_id(1234567);
        let pos = id.find("oc").unwrap();
        assert_eq!(&id[..pos], "01234567");
        assert_eq!(id[..pos].parse::<u64>().unwrap(), 1234567);
    }
}

#[cfg(test)]
mod mime_tests {
    use super::guess_mime;

    #[test]
    fn mime_types_cover_search_filter_categories() {
        assert_eq!(guess_mime("photo.webp"), "image/webp");
        assert_eq!(guess_mime("song.flac"), "audio/flac");
        assert_eq!(guess_mime("movie.mkv"), "video/x-matroska");
        assert_eq!(guess_mime("archive.7z"), "application/x-7z-compressed");
        assert_eq!(guess_mime("report.pdf"), "application/pdf");
        assert_eq!(
            guess_mime("report.docx"),
            "application/vnd.openxmlformats-officedocument.wordprocessingml.document"
        );
        assert_eq!(
            guess_mime("table.xlsx"),
            "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"
        );
        assert_eq!(
            guess_mime("slides.pptx"),
            "application/vnd.openxmlformats-officedocument.presentationml.presentation"
        );
        assert_eq!(guess_mime("data.csv"), "text/csv");
        assert_eq!(
            guess_mime("template.potx"),
            "application/vnd.openxmlformats-officedocument.presentationml.template"
        );
        assert_eq!(guess_mime("sound.aiff"), "audio/aiff");
        assert_eq!(guess_mime("movie.flv"), "video/x-flv");
        assert_eq!(guess_mime("archive.zst"), "application/zstd");
        assert_eq!(guess_mime("unknown.extension"), "application/octet-stream");
    }
}
