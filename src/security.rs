//! Centralized path and file-access checks for client-facing APIs.
use std::path::{Component, Path, PathBuf};

use crate::index::path_str;
use crate::state::AppState;

/// Join a client-supplied relative path to a user/share root without allowing
/// traversal, absolute paths, drive prefixes, or symlink escapes.
pub(crate) fn safe_join(root: &Path, rel: &str) -> Option<PathBuf> {
    if rel.is_empty() || rel.contains('\0') || rel.contains('\\') || rel.contains(':') {
        return None;
    }
    let input = Path::new(rel);
    if input.is_absolute() {
        return None;
    }

    let mut out = root.to_path_buf();
    for component in input.components() {
        match component {
            Component::Normal(value) => {
                let value = value.to_string_lossy();
                if value.is_empty() || value == "." || value == ".." {
                    return None;
                }
                out.push(value.as_ref());
            }
            _ => return None,
        }
    }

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

#[cfg(test)]
mod tests {
    use super::safe_join;
    use std::path::Path;

    #[test]
    fn safe_join_rejects_unsafe_paths() {
        let root = Path::new("/tmp/rustcloud-security-root");
        for path in ["../secret", "a/../../secret", "/etc/passwd", "C:/secret", "a\\b", ""] {
            assert!(safe_join(root, path).is_none(), "accepted {path}");
        }
        assert_eq!(
            safe_join(root, "docs/note.txt"),
            Some(root.join("docs").join("note.txt"))
        );
    }
}
