//! Состояние сервера (AppState) и типы push-уведомлений.
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use tokio::sync::broadcast;

/// Push-уведомление: полный рескан или точечный список id файлов/папок.
/// (вариант All зарезервирован: полный рескан при восстановлении из бэкапа)
#[allow(dead_code)]
pub(crate) enum PushPayload {
    All,
    Ids(Vec<u64>),
}

#[derive(Clone)]

pub(crate) struct AppState {
    /// Каталог данных приложения (config.json, index.db, previews/, uploads/).
    /// Windows: %APPDATA%\rustcloud, Linux: $XDG_CONFIG_HOME/rustcloud (~/.config/rustcloud).
    pub(crate) data_dir: PathBuf,
    pub(crate) storage_root: PathBuf,
    /// Временные папки chunked upload (/remote.php/dav/uploads/...).
    pub(crate) uploads_root: PathBuf,
    /// Пользователи: логин -> PBKDF2-хеш пароля (см. users.rs; источник — index.db).
    pub(crate) users: HashMap<String, String>,
    /// Login Flow v2: token -> Some((loginName, appPassword)) после подтверждения в браузере.
    pub(crate) login_flow: Arc<Mutex<HashMap<String, Option<(String, String)>>>>,
    /// notify_push: канал уведомлений для WS-клиентов (notify_file / список id).
    pub(crate) push_tx: broadcast::Sender<Arc<PushPayload>>,
    /// Индекс хранилища в SQLite (файлы + рекурсивные размеры папок).
    /// Память ограничена педж-кэшем, не зависит от числа файлов.
    pub(crate) db: Arc<Mutex<rusqlite::Connection>>,
}

/// Base URL сервера из заголовка Host (клиенту нужны абсолютные URL).

pub(crate) const VERSION_STRING: &str = "32.0.0";

