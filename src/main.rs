//! Rustcloud — лёгкий файловый сервер, совместимый с клиентами Nextcloud
//! (Rust-порт Python-эталона fake-server/server.py).
//! Спецификация: SPEC-RUST.md рядом.
//!
//! Структура:
//! - `config`  — чтение config.json / CLI-аргументов;
//! - `state`   — общее состояние (AppState) и типы push-уведомлений;
//! - `auth`    — Basic-аутентификация;
//! - `util`    — вспомогательные функции (etag, даты, кодирование, mime);
//! - `index`   — SQLite-индекс хранилища (размеры папок, события ФС);
//! - `watcher` — наблюдатель файловой системы;
//! - `push`    — notify_push (WebSocket);
//! - `login`   — Login Flow v2;
//! - `dav`     — WebDAV /remote.php/dav/files (+ подпапка uploads);
//! - `ocs`     — OCS-эндпоинты (capabilities, user, поиск);
//! - `web`     — прочее (status.php, heartbeat, аватар, логирование).

mod auth;
mod config;
mod dav;
mod index;
mod login;
mod ocs;
mod push;
mod setup;
mod state;
mod users;
mod util;
mod watcher;
mod web;

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use axum::routing::{any, delete, get, post};
use axum::Router;
use tokio::sync::broadcast;

use config::Config;
use dav::{dav_favorites_root, dav_handler};
use dav::uploads::uploads_handler;
use login::{login_flow_page, login_v2_poll, login_v2_start};
use ocs::{capabilities, navigation_apps, notifications_empty, ocs_user, predefined_statuses,
          search_files, search_providers, sharees_empty, shares_empty, user_status, activity_empty, apppassword_delete, push_register};
use push::ws_handler;
use state::{AppState, PushPayload};
use watcher::storage_watcher;
use web::{app_icon_svg, avatar, heartbeat, index, log_requests, photos_albums, preview, status_php};
use util::init_etag_salt;

#[tokio::main]
async fn main() {
    // CLI: rustcloud [--root <папка>] [--port N] [--host IP]
    //      [--user login --password pass]
    // Без аргументов берётся config.json рядом (как раньше).
    let args: Vec<String> = std::env::args().collect();
    let arg = |name: &str| -> Option<String> {
        args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
    };
    let cli_root = arg("--root");
    let cli_host = arg("--host");
    let cli_port = arg("--port");
    let cli_user = arg("--user");
    let cli_pass = arg("--password");

    let (host, port, users, storage_root, uploads_root) = if cli_root.is_some() || cli_user.is_some() {
        // Режим «поделиться папкой»: хранилище = указанная папка, один пользователь.
        let root = cli_root.unwrap_or_else(|| ".".into());
        let root = fs::canonicalize(&root).expect("--root: папка не найдена");
        let users = HashMap::from([(
            cli_user.unwrap_or_else(|| "demo".into()),
            cli_pass.unwrap_or_else(|| "demo".into()),
        )]);
        let uploads = root.parent().unwrap_or(Path::new(".")).join(".nextcloud-fake-uploads");
        (
            cli_host.unwrap_or_else(|| "0.0.0.0".into()),
            cli_port.map(|p| p.parse().expect("--port: число")).unwrap_or(8080),
            users,
            root,
            uploads,
        )
    } else {
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|p| p.to_path_buf()));
        // Ищем config.json: рядом с текущей директорией, затем рядом с бинарём (target/... → ../..).
        // Теперь config.json необязателен: при первом запуске его создаст мастер.
        let config_path = ["config.json"]
            .iter()
            .map(PathBuf::from)
            .chain(
                exe_dir
                    .as_ref()
                    .and_then(|d| d.ancestors().nth(3))
                    .map(|a| a.join("config.json"))
                    .into_iter(),
            )
            .find(|p| p.exists());

        let (cfg_host, cfg_port, cfg_users, cfg_root) = match &config_path {
            Some(config_path) => {
                let raw = fs::read_to_string(config_path).expect("не удалось прочитать config.json");
                let config: Config = serde_json::from_str(&raw).expect("config.json: неверный формат");
                let root = config_path
                    .parent()
                    .unwrap_or(Path::new("."))
                    .join(&config.storage_root);
                let root = root.canonicalize().unwrap_or(root);
                (config.host, config.port, config.users, root)
            }
            None => (
                "0.0.0.0".into(),
                8080,
                HashMap::new(),
                PathBuf::from("data").canonicalize().unwrap_or_else(|_| PathBuf::from("data")),
            ),
        };

        // Пользователи живут в index.db рядом с хранилищем (пароли — PBKDF2-хеши).
        // Разовая миграция из config.json (открытые пароли), если таблица ещё пуста.
        let db_path = cfg_root.parent().unwrap_or(Path::new(".")).join("index.db");
        users::migrate_config_users(&db_path, &cfg_users);
        let mut users = users::load_users(&db_path);
        let mut storage_root = cfg_root;

        // Первый запуск: ни одного пользователя — проводим через мастер.
        if users.is_empty() {
            let s = setup::run_wizard(&storage_root);
            storage_root = s.folder;
            let db_path = storage_root.parent().unwrap_or(Path::new(".")).join("index.db");
            users::save_user(&db_path, &s.username, &s.pass_hash);
            users = users::load_users(&db_path);
            // Сохраняем настройки, чтобы последующие запуски обходились без мастера.
            let cfg_out = config_path.unwrap_or_else(|| PathBuf::from("config.json"));
            let _ = fs::write(
                &cfg_out,
                serde_json::json!({
                    "host": cfg_host,
                    "port": cfg_port,
                    "storage_root": storage_root.display().to_string(),
                    "users": {}
                })
                .to_string(),
            );
            setup::print_addresses(cfg_port);
            if setup::offer_quiet() {
                if setup::relaunch_quiet() {
                    println!("Сервер запущен в тихом режиме, лог: rustcloud.log");
                    return;
                }
                println!("Не удалось перезапуститься в фоне — продолжаю в этом окне.");
            }
        }

        let uploads_root = storage_root
            .parent()
            .unwrap_or(Path::new("."))
            .join("uploads");
        (
            cli_host.unwrap_or(cfg_host),
            cli_port.map(|p| p.parse().expect("--port: число")).unwrap_or(cfg_port),
            users,
            storage_root,
            uploads_root,
        )
    };
    fs::create_dir_all(&storage_root).expect("не удалось создать хранилище");

    let state = AppState {
        storage_root,
        uploads_root,
        users,
        login_flow: Arc::new(Mutex::new(HashMap::new())),
        push_tx: broadcast::channel::<Arc<PushPayload>>(64).0,
        db: Arc::new(Mutex::new(
            rusqlite::Connection::open_in_memory().expect("index: временная БД"),
        )),
    };
    let _ = fs::create_dir_all(&state.uploads_root);

    let app = Router::new()
        .route("/status.php", get(status_php))
        // Login Flow v2
        .route("/index.php/login/v2", post(login_v2_start))
        .route("/index.php/login/v2/poll", any(login_v2_poll))
        .route("/index.php/login/v2/flow/{token}", any(login_flow_page))
        // Heartbeat клиента: пустой 204.
        .route("/index.php/204", get(heartbeat))
        // Альбомы Photos: пустая коллекция вместо 404 (иначе «ошибка альбомов»).
        .route("/remote.php/dav/photos/{*rest}", any(photos_albums))
        .route("/remote.php/dav/photos", any(photos_albums))
        // Иконка приложения Files из navigation/apps — отдаём заглушку.
        .route("/apps/files/img/app.svg", get(app_icon_svg))
        // notify_push websocket
        .route("/ws", any(ws_handler))
        // поиск (клиент использует v2)
        .route("/ocs/v1.php/search/providers", get(search_providers))
        .route("/ocs/v2.php/search/providers", get(search_providers))
        .route("/ocs/v1.php/search/providers/{provider}/search", get(search_files))
        .route("/ocs/v2.php/search/providers/{provider}/search", get(search_files))
        // навигация
        .route("/ocs/v1.php/core/navigation/apps", get(navigation_apps))
        .route("/ocs/v2.php/core/navigation/apps", get(navigation_apps))
        // Аватар: заглушка 200 image/png (как генерирует настоящий сервер).
        .route("/remote.php/dav/avatars/{*rest}", get(avatar))
        .route("/index.php/avatar/{*rest}", get(avatar))
        .route("/index.php/core/preview", get(preview))
        .route("/ocs/v1.php/cloud/capabilities", get(capabilities))
        .route("/ocs/v2.php/cloud/capabilities", get(capabilities))
        .route("/ocs/v1.php/cloud/user", get(ocs_user))
        .route("/ocs/v2.php/cloud/user", get(ocs_user))
        .route(
            "/ocs/v1.php/apps/notifications/api/v2/notifications",
            get(notifications_empty),
        )
        .route(
            "/ocs/v2.php/apps/notifications/api/v2/notifications",
            get(notifications_empty),
        )
        .route(
            "/ocs/v2.php/apps/user_status/api/v1/predefined_statuses",
            get(predefined_statuses),
        )
        .route("/ocs/v2.php/apps/user_status/api/v1/user_status", get(user_status))
        .route("/ocs/v2.php/apps/activity/api/v2/activity/filter", any(activity_empty))
        .route(
            "/ocs/v2.php/apps/notifications/api/v2/push",
            post(push_register).delete(push_register),
        )
        .route("/ocs/v2.php/core/apppassword", delete(apppassword_delete))
        .route("/ocs/v1.php/apps/files_sharing/api/v1/shares", any(shares_empty))
        .route("/ocs/v2.php/apps/files_sharing/api/v1/shares", any(shares_empty))
        .route("/ocs/v1.php/apps/files_sharing/api/v1/sharees", any(sharees_empty))
        .route("/ocs/v2.php/apps/files_sharing/api/v1/sharees", any(sharees_empty))
        .route("/", get(index))
        .route("/index.php", get(index))
        // Важно: маршрут должен матчить и "/demo", и "/demo/" — никакого редиректа на слэш.
        .route("/remote.php/dav/files/", any(dav_handler))
        .route("/remote.php/dav/files/{*rest}", any(dav_handler))
        // Алиас webdav: тот же хендлер, путь перезаписывается внутри на /dav/files/<user>/...
        // Корень DAV: у настоящего сервера требует авторизацию (401 + WWW-Authenticate).
        // Android-клиент пробует HEAD /remote.php/dav как проверку доступности DAV.
        .route("/remote.php/dav", any(dav_favorites_root))
        .route("/remote.php/dav/", any(dav_favorites_root))
        .route("/remote.php/webdav", any(dav_handler))
        .route("/remote.php/webdav/", any(dav_handler))
        .route("/remote.php/webdav/{*rest}", any(dav_handler))
        // Chunked upload (клиент заявляет dav.chunking 1.0)
        .route("/remote.php/dav/uploads/", any(uploads_handler))
        .route("/remote.php/dav/uploads/{*rest}", any(uploads_handler))
        .with_state(state.clone())
        // Большие файлы: снимаем дефолтный лимит тела 2 МБ (иначе PUT > 2 МБ -> 413).
        .layer(axum::extract::DefaultBodyLimit::max(4 * 1024 * 1024 * 1024))
        .layer(axum::middleware::from_fn(log_requests));

    let addr = format!("{host}:{port}");
    let listener = tokio::net::TcpListener::bind(&addr)
        .await
        .unwrap_or_else(|e| panic!("не удалось занять порт {addr}: {e}"));
    println!("Rustcloud on http://{addr}");
    println!("Storage root: {}", state.storage_root.display());
    init_etag_salt(&state);
    println!("Users: {}", state.users.keys().cloned().collect::<Vec<_>>().join(", "));

    // Наблюдатель хранилища для notify_push
    {
        let st = state.clone();
        tokio::spawn(async move { storage_watcher(st).await });
    }

    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .await
    .unwrap();
}
