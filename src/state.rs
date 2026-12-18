//! Состояние сервера (AppState) и типы push-уведомлений.
use std::collections::HashMap;
use std::path::{Path, PathBuf};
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
    /// Временные папки chunked upload (/remote.php/dav/uploads/...).
    pub(crate) uploads_root: PathBuf,
    /// Пользователи: логин -> PBKDF2-хеш пароля (см. users.rs; источник — index.db).
    pub(crate) users: HashMap<String, String>,
    /// Корневые папки пользователей: логин -> папка, которую ему раздаём.
    /// У каждого пользователя своя произвольная папка (обязательно).
    pub(crate) user_roots: HashMap<String, PathBuf>,
    /// Login Flow v2: token -> Some((loginName, appPassword)) после подтверждения в браузере.
    pub(crate) login_flow: Arc<Mutex<HashMap<String, Option<(String, String)>>>>,
    /// notify_push: канал уведомлений для WS-клиентов (notify_file / список id).
    pub(crate) push_tx: broadcast::Sender<Arc<PushPayload>>,
    /// Индекс хранилища в SQLite (файлы + рекурсивные размеры папок).
    /// Память ограничена педж-кэшем, не зависит от числа файлов.
    pub(crate) db: Arc<Mutex<rusqlite::Connection>>,
    /// Пул read-only соединений к тому же index.db (WAL): читатели (PROPFIND,
    /// favorite, fileid) не ждут мьютекс писателя. См. index::read_conn.
    pub(crate) db_read: Arc<Mutex<Vec<rusqlite::Connection>>>,
    /// Активные WebDAV-блокировки (LOCK): путь -> описание лока. В памяти:
    /// локи транзиентны, после рестарта сервера действующие локи не сохраняются.
    pub(crate) locks: Arc<Mutex<HashMap<PathBuf, crate::dav::LockInfo>>>,
}

pub(crate) const SYSTEM_DIR: &str = ".rustcloud";

impl AppState {
    /// Корень файлов пользователя: его индивидуальная папка.
    /// Системная папка пользователя (.rustcloud): версии, корзина, превью.
    /// Находится внутри корня пользователя и скрыта из всех листингов
    /// (любое имя с ведущей точкой исключается из DAV и индекса).
    pub(crate) fn system_dir(&self, user: &str) -> PathBuf {
        self.user_root(user).join(SYSTEM_DIR)
    }

    /// Системная папка по пути файла (для кэша превью): берём корень
    /// пользователя, в котором лежит файл, и добавляем .rustcloud.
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

    /// Самый длинный корень пользователя, содержащий путь (для индекса и id файлов).
    pub(crate) fn root_of(&self, path: &Path) -> PathBuf {
        self.user_roots
            .values()
            .filter(|r| path.starts_with(r))
            .max_by_key(|r| r.as_os_str().len())
            .cloned()
            .unwrap_or_else(|| path.to_path_buf())
    }

    /// Все корни пользователей (для наблюдателя ФС и первичного скана).
    pub(crate) fn all_roots(&self) -> Vec<PathBuf> {
        self.user_roots.values().cloned().collect()
    }
}

/// Base URL сервера из заголовка Host (клиенту нужны абсолютные URL).

pub(crate) const VERSION_STRING: &str = "32.0.0";

