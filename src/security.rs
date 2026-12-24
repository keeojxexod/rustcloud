//! Centralized path and file-access checks for client-facing APIs.
use std::path::{Component, Path, PathBuf};

use crate::index::path_str;
use crate::state::AppState;

/// Reject percent-encoded path separators, drive prefixes, NUL and dot
/// components before they can be interpreted differently by another layer.
/// Ordinary percent-encoded characters in valid file names remain allowed.
fn has_encoded_unsafe_path(input: &str) -> bool {
    let bytes = input.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut encoded_separator = false;
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(value) = u8::from_str_radix(&input[i + 1..i + 3], 16) {
                if value == b'/' || value == b'\\' {
                    encoded_separator = true;
                }
                decoded.push(value);
                i += 3;
                continue;
            }
        }
        decoded.push(bytes[i]);
        i += 1;
    }
    if encoded_separator {
        return true;
    }
    let Ok(decoded) = std::str::from_utf8(&decoded) else {
        return true;
    };
    if decoded.contains('\0') || decoded.contains('\\') || decoded.contains(':') {
        return true;
    }
    decoded.split('/').any(|part| part == "." || part == "..")
}

/// Normalize a relative path without allowing absolute paths, traversal,
/// drive prefixes, backslashes or encoded equivalents. The returned path uses
/// '/' separators and is suitable for both Unix and Windows filesystems.
fn normalize_relative_input(input: &str) -> Option<String> {
    if input.is_empty()
        || input.contains('\0')
        || input.contains('\\')
        || input.contains(':')
        || has_encoded_unsafe_path(input)
    {
        return None;
    }
    let path = Path::new(input);
    if path.is_absolute() {
        return None;
    }
    let mut parts = Vec::new();
    for component in path.components() {
        match component {
            Component::Normal(value) => {
                let value = value.to_string_lossy();
                if value.is_empty() || value == "." || value == ".." {
                    return None;
                }
                parts.push(value.into_owned());
            }
            _ => return None,
        }
    }
    if parts.is_empty() {
        return None;
    }
    Some(parts.join("/"))
}

/// Normalize a path supplied by a client API. A single leading slash is the
/// existing Nextcloud-style DAV convention; it never denotes a server path.
pub(crate) fn normalize_client_path(input: &str) -> Option<String> {
    let input = input.strip_prefix('/').unwrap_or(input);
    normalize_relative_input(input)
}

/// Join a client-supplied relative path to a user/share root without allowing
/// traversal, absolute paths, drive prefixes, encoded traversal, or symlink
/// escapes.
pub(crate) fn safe_join(root: &Path, rel: &str) -> Option<PathBuf> {
    let rel = normalize_relative_input(rel)?;
    let out = root.join(rel);

    // Check the nearest existing ancestor so a symlink cannot redirect a
    // supposedly safe path outside the root. The non-existent tail is appended
    // lexically, which is required for create/write operations.
    if root.exists() {
        let root_canon = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
        let mut existing = out.clone();
        while !existing.exists() {
            let parent = match existing.parent() {
                Some(parent) => parent.to_path_buf(),
                None => return None,
            };
            existing = parent;
        }
        let canon = existing.canonicalize().ok()?;
        if !canon.starts_with(&root_canon) {
            return None;
        }
    }
    Some(out)
}

fn normalize_relative(path: &Path) -> Option<String> {
    let mut parts = Vec::new();
    for component in path.components() {
        match component {
            Component::Normal(value) => {
                let value = value.to_string_lossy();
                if value.is_empty() || value == "." || value == ".." || value.contains(':') {
                    return None;
                }
                parts.push(value.into_owned());
            }
            _ => return None,
        }
    }
    Some(parts.join("/"))
}

/// Convert an internal filesystem path to a path relative to the user's DAV
/// root. Already-relative paths are accepted as well. No absolute path is ever
/// returned to a client.
pub(crate) fn relative_user_path(state: &AppState, user: &str, path: &Path) -> Option<String> {
    let root = state.user_root(user);
    if path.is_absolute() {
        if state.root_of(path) != root {
            return None;
        }
        let relative = path.strip_prefix(&root).ok()?;
        if relative.as_os_str().is_empty() {
            return Some(String::new());
        }
        normalize_relative(relative)
    } else {
        normalize_relative(path)
    }
}

fn log_denied(user: &str, path: &Path, reason: &str) {
    eprintln!(
        "security: denied file access user={} path={} reason={}",
        user,
        path.display(),
        reason
    );
}

/// Check that an absolute path remains inside the authenticated user's root.
pub(crate) fn authorize_user_path(state: &AppState, user: &str, path: &Path) -> bool {
    let root = state.user_root(user);
    if state.root_of(path) != root {
        log_denied(user, path, "path belongs to a different user root");
        return false;
    }
    let Ok(relative) = path.strip_prefix(&root) else {
        log_denied(user, path, "outside user root");
        return false;
    };
    if relative.as_os_str().is_empty() {
        return true;
    }
    let relative_string = relative.to_string_lossy().replace('\\', "/");
    if safe_join(&root, &relative_string).is_none() {
        log_denied(user, path, "unsafe path");
        return false;
    }
    true
}

fn is_indexed(state: &AppState, path: &Path) -> bool {
    let path = path_str(path);
    let conn = state.db.lock().unwrap();
    conn.query_row(
        "SELECT 1 FROM files WHERE path = ?1
         UNION SELECT 1 FROM dirs WHERE path = ?1 LIMIT 1",
        [&path],
        |_| Ok(()),
    )
    .is_ok()
}

/// Authorize a read of an existing user-owned file. Existing files must be in
/// the SQLite index; new files are still allowed to be created through writes,
/// which use `authorize_user_path` rather than this read check.
pub(crate) fn authorize_read_path(state: &AppState, user: &str, path: &Path) -> bool {
    if !authorize_user_path(state, user, path) {
        return false;
    }
    if path == state.user_root(user) || is_indexed(state, path) {
        return true;
    }
    log_denied(user, path, "file is not present in the index");
    false
}

/// Kernel-level invariant: a shared folder's root (`share_base`) must NEVER be
/// mutated/deleted/moved by a recipient or public link. Only strict children
/// inside `share_base` may be targeted by destructive operations.
pub(crate) fn is_strict_share_child(share_base: &Path, target: &Path) -> bool {
    target != share_base && target.starts_with(share_base)
}

/// Kernel-level invariant for `MOVE`:
/// - A non-owner (`actor != owner`) may only move items strictly within the
///   same share (`src` and `dest` both strict children of `share_base`).
/// - An owner (`actor == owner`) may only move strict children within their own
///   root (never the user root itself, and never directly into another user's share).
pub(crate) fn allow_dav_move(
    state: &AppState,
    actor: &str,
    owner: &str,
    share_base: Option<&Path>,
    src: &Path,
    dest: &Path,
) -> bool {
    if actor != owner {
        let Some(base) = share_base else {
            return false;
        };
        return is_strict_share_child(base, src) && is_strict_share_child(base, dest);
    }
    let uroot = state.user_root(owner);
    is_strict_share_child(&uroot, src) && is_strict_share_child(&uroot, dest)
}

#[cfg(test)]
mod tests {
    use super::{normalize_client_path, safe_join};
    use std::path::Path;

    #[test]
    fn safe_join_rejects_unsafe_paths() {
        let root = Path::new("/tmp/rustcloud-security-root");
        for path in [
            "../secret",
            "a/../../secret",
            "/etc/passwd",
            "C:/secret",
            "C:\\secret",
            "\\\\server\\share\\secret",
            "a\\b",
            "%2e%2e%2fsecret",
            "%2E%2E%5Csecret",
            "docs/%2e%2e/secret",
            "docs%2f..%2fsecret",
            "C%3a%2fsecret",
            "docs/%00secret",
            "",
        ] {
            assert!(safe_join(root, path).is_none(), "accepted {path}");
        }
        assert_eq!(
            safe_join(root, "docs/note.txt"),
            Some(root.join("docs").join("note.txt"))
        );
        assert_eq!(
            safe_join(root, "reports/100%25.txt"),
            Some(root.join("reports").join("100%25.txt"))
        );
    }

    #[test]
    fn safe_join_allows_existing_file_in_non_standard_root() {
        let root = std::env::temp_dir().join(format!(
            "rustcloud-security-existing-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("security.txt"), b"content").unwrap();
        assert_eq!(
            safe_join(&root, "security.txt"),
            Some(root.join("security.txt"))
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn client_paths_keep_dav_convention_without_allowing_escape() {
        assert_eq!(normalize_client_path("/docs/note.txt"), Some("docs/note.txt".into()));
        assert_eq!(normalize_client_path("docs//note.txt"), Some("docs/note.txt".into()));
        for path in ["/../secret", "/a/../../secret", "C:/secret", "%2e%2e%2fsecret"] {
            assert!(normalize_client_path(path).is_none(), "accepted {path}");
        }
    }
}
