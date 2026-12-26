//! Server state (AppState) and push notification types.
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use tokio::sync::broadcast;

/// A filesystem event in a user's namespace. `path` is always relative to the
/// user's DAV root; internal Trash/system events use `area` instead of exposing
/// their hidden filesystem location.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct FilePathEvent {
    pub user: String,
    pub path: String,
    pub area: String,
}

/// Push notification: full rescan, targeted IDs, path-aware events, or a share
/// change. Legacy clients can continue to use `Ids`/`notify_file`.
#[allow(dead_code)]
pub(crate) enum PushPayload {
    All,
    Ids(Vec<u64>),
    Paths(Vec<FilePathEvent>),
    Share {
        owner: String,
        path: String,
        recipient: Option<String>,
    },
    Notification {
        users: Vec<String>,
    },
}

#[derive(Clone)]

pub(crate) struct AppState {
    /// Application data directory (config.json, index.db, previews/, uploads/).
    /// Windows: %APPDATA%\rustcloud, Linux: $XDG_CONFIG_HOME/rustcloud (~/.config/rustcloud).
    pub(crate) data_dir: PathBuf,
    /// Optional configured public base URL (scheme, host, and port).
    pub(crate) public_base_url: Option<String>,
    /// Actual listening port, used as a fallback for absolute links.
    pub(crate) port: u16,
    /// Maximum versions kept per file (oldest evicted). 0 = keep all versions.
    pub(crate) max_versions: usize,
    /// Temporary chunked upload folders (/remote.php/dav/uploads/...).
    pub(crate) uploads_root: PathBuf,
    /// Users: login -> PBKDF2 password hash (see users.rs; source is index.db).
    pub(crate) users: HashMap<String, String>,
    /// User root folders: login -> the folder served to that user.
    /// Each user has their own arbitrary folder (required).
    pub(crate) user_roots: HashMap<String, PathBuf>,
    /// Login Flow v2: token -> Some((loginName, appPassword)) after confirmation in the browser.
    pub(crate) login_flow: Arc<Mutex<HashMap<String, Option<(String, String)>>>>,
    /// notify_push: notification channel for WS clients (notify_file / list of ids).
    pub(crate) push_tx: broadcast::Sender<Arc<PushPayload>>,
    /// SQLite storage index (files + recursive folder sizes).
    /// Memory is bounded by the page cache and does not depend on the file count.
    pub(crate) db: Arc<Mutex<rusqlite::Connection>>,
    /// Pool of read-only connections to the same index.db (WAL): readers
    /// (PROPFIND, favorite, fileid) do not wait for the writer mutex. See index::read_conn.
    pub(crate) db_read: Arc<Mutex<Vec<rusqlite::Connection>>>,
    /// Active WebDAV locks (LOCK): path -> lock description. In memory:
    /// locks are transient; after a server restart active locks are not preserved.
    pub(crate) locks: Arc<Mutex<HashMap<PathBuf, crate::dav::LockInfo>>>,
}

pub(crate) const SYSTEM_DIR: &str = ".rustcloud";

impl AppState {
    /// User's file root: their individual folder.
    /// The user's system folder (.rustcloud): versions, trash, previews.
    /// It lives inside the user's root and is hidden from all listings
    /// (any name with a leading dot is excluded from DAV and the index).
    pub(crate) fn system_dir(&self, user: &str) -> PathBuf {
        self.user_root(user).join(SYSTEM_DIR)
    }

    /// System folder for a file path (for the preview cache): take the root
    /// of the user who owns the file and append .rustcloud.
    pub(crate) fn system_dir_of(&self, path: &Path) -> Option<PathBuf> {
        let root = self.root_of(path);
        let rel = path.strip_prefix(&root).ok()?;
        if rel.as_os_str().is_empty() {
            return None;
        }
        Some(root.join(SYSTEM_DIR))
    }

    pub(crate) fn user_root(&self, user: &str) -> PathBuf {
        self.user_roots
            .get(user)
            .cloned()
            .unwrap_or_else(|| self.data_dir.join("data").join(user))
    }

    /// The longest user root containing the path (for the index and file ids).
    pub(crate) fn root_of(&self, path: &Path) -> PathBuf {
        self.user_roots
            .values()
            .filter(|r| path.starts_with(r))
            .max_by_key(|r| r.as_os_str().len())
            .cloned()
            .unwrap_or_else(|| path.to_path_buf())
    }

    /// All user roots (for the FS watcher and the initial scan).
    pub(crate) fn all_roots(&self) -> Vec<PathBuf> {
        self.user_roots.values().cloned().collect()
    }
}

/// Server base URL from the Host header (the client needs absolute URLs).

pub(crate) const VERSION_STRING: &str = "32.0.0";
