//! Rustcloud — a lightweight file server compatible with Nextcloud clients
//! (Rust port of the Python reference fake-server/server.py).
//! Specification: see SPEC-RUST.md alongside.
//!
//! Structure:
//! - `config`  — reading config.json / CLI arguments;
//! - `state`   — shared state (AppState) and push notification types;
//! - `auth`    — Basic authentication;
//! - `util`    — helper functions (etag, dates, encoding, mime);
//! - `index`   — SQLite index of the storage (folder sizes, FS events);
//! - `watcher` — file system watcher;
//! - `push`    — notify_push (WebSocket);
//! - `login`   — Login Flow v2;
//! - `dav`     — WebDAV /remote.php/dav/files (+ uploads subfolder);
//! - `ocs`     — OCS endpoints (capabilities, user, search);
//! - `web`     — the rest (status.php, heartbeat, avatar, logging).

mod auth;
mod activity;
mod avatar;
mod caldav;
mod config;
mod dav;
mod index;
mod login;
mod memories;
mod notes;
mod ocs;
mod push;
mod push_proxy;
mod setup;
mod security;
mod sfu;
mod signaling;
mod streaming;
mod state;
mod systemtags;
mod talk;
mod trash;
mod user_status;
mod users;
mod util;
mod versions;
mod watcher;
mod shares;
mod web;
mod web_api;

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use axum::routing::{any, delete, get, post, put};
use axum::Router;
use tokio::sync::broadcast;

use config::Config;
use dav::{dav_favorites_root, dav_handler, share_write_guard};
use dav::uploads::uploads_handler;
use login::{login_flow_page, login_v1_flow, login_v2_poll, login_v2_start};
use ocs::{capabilities, navigation_apps, notifications_empty, ocs_user, predefined_statuses,
          search_files, search_providers, sharees_empty, shares_empty, user_status, apppassword_delete, push_register};
use push::ws_handler;
use state::{AppState, PushPayload};
use watcher::storage_watcher;
use shares::{shares_create, shares_delete, shares_list};
use web::{app_icon_svg, heartbeat, index, log_requests, photos_albums, preview, status_php, web_asset};
use util::init_etag_salt;

/// One-time migration from the old layout (files next to the binary / in the
async fn dav_options_probe() -> axum::response::Response {
    use axum::response::IntoResponse;
    (
        axum::http::StatusCode::OK,
        [
            ("DAV", "1, 2"),
            ("MS-Author-Via", "DAV"),
            ("Allow", "OPTIONS, GET, HEAD, PROPFIND"),
        ],
    )
        .into_response()
}

/// project folder) into the app data directory. Runs only if config.json is
/// not there yet.
fn migrate_legacy_files(data_dir: &Path) {
    let new_config = data_dir.join("config.json");
    let new_db = data_dir.join("index.db");
    if new_config.exists() || new_db.exists() {
        return;
    }
    // Legacy locations: current directory and next to the binary (target/release → project).
    let legacy_dirs: Vec<PathBuf> = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().and_then(|d| d.ancestors().nth(3)).map(|a| a.to_path_buf()))
        .into_iter()
        .chain(std::env::current_dir().ok())
        .collect();
    for dir in legacy_dirs {
        if !dir.join("config.json").exists() && !dir.join("index.db").exists() {
            continue;
        }
        for name in [
            "config.json",
            "index.db",
            "index.db-wal",
            "index.db-shm",
            ".etag-salt",
        ] {
            let _ = fs::copy(dir.join(name), data_dir.join(name));
        }
        for sub in ["previews", "uploads"] {
            let _ = copy_dir_recursive(&dir.join(sub), &data_dir.join(sub));
        }
        // The old config's relative storage_root pointed to the project folder —
        // rewrite it to an absolute path, otherwise the storage would be empty.
        let cfg_file = data_dir.join("config.json");
        if let Ok(raw) = fs::read_to_string(&cfg_file) {
            if let Ok(mut cfg) = serde_json::from_str::<serde_json::Value>(&raw) {
                let root = cfg
                    .get("storage_root")
                    .and_then(|v| v.as_str())
                    .map(|s| PathBuf::from(s))
                    .unwrap_or_else(|| PathBuf::from("data"));
                if root.is_relative() {
                    cfg["storage_root"] =
                        serde_json::Value::String(dir.join(root).display().to_string());
                    let _ = fs::write(&cfg_file, cfg.to_string());
                }
            }
        }
        println!("Config migrated from {} to {}", dir.display(), data_dir.display());
        return;
    }
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> std::io::Result<()> {
    if !src.is_dir() {
        return Ok(());
    }
    fs::create_dir_all(dst)?;
    for e in fs::read_dir(src)?.filter_map(|e| e.ok()) {
        let p = e.path();
        let t = dst.join(e.file_name());
        if p.is_dir() {
            let _ = copy_dir_recursive(&p, &t);
        } else {
            let _ = fs::copy(&p, &t);
        }
    }
    Ok(())
}

#[tokio::main]
async fn main() {
    // App data directory: %APPDATA%\rustcloud (Windows) or
    // $XDG_CONFIG_HOME/rustcloud → ~/.config/rustcloud (Linux). It holds
    // config.json, index.db, previews/, uploads/, .etag-salt and rustcloud.log.
    let args: Vec<String> = std::env::args().collect();
    let arg = |name: &str| -> Option<String> {
        args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
    };
    let cli_data_dir = arg("--data-dir");
    let data_dir = cli_data_dir.as_deref().map(PathBuf::from).unwrap_or_else(|| {
        dirs::config_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_else(|| PathBuf::from("."))
            .join("rustcloud")
    });
    let _ = fs::create_dir_all(&data_dir);
    // An explicit data directory must start empty; never copy the live DB into it.
    if cli_data_dir.is_none() {
        migrate_legacy_files(&data_dir);
    }

    // CLI: rustcloud [--data-dir PATH] [--port N] [--host IP] | --adduser | stop
    // With no arguments, config.json is read from the data directory.
    let cli_host = arg("--host");
    let cli_port = arg("--port");
    let add_user = args.iter().any(|a| a == "--adduser");
    let edit_user = args.iter().any(|a| a == "--edituser");
    let invite_mode = args.iter().any(|a| a == "--invite");

    // rustcloud stop — graceful shutdown of a running server (via pid file).
    if args.iter().any(|a| a == "stop" || a == "--stop") {
        setup::stop_server(&data_dir);
        return;
    }

    // --adduser mode: add a user to index.db and exit (no server).
    // Works while the server is running too — it picks the user up after restart.
    if add_user {
        let db_path = data_dir.join("index.db");
        let (users, _) = if db_path.exists() {
            users::load_users(&db_path)
        } else {
            (HashMap::new(), HashMap::new())
        };
        // Non-interactive variant for scripts: RUSTCLOUD_ADDUSER="login:password[:folder]".
        let s = match std::env::var("RUSTCLOUD_ADDUSER") {
            Ok(spec) => {
                let mut it = spec.splitn(3, ':');
                let username = it.next().unwrap_or_default().to_string();
                let password = it.next().unwrap_or_default().to_string();
                let folder = it
                    .next()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(PathBuf::from)
                    .map(|f| {
                        fs::create_dir_all(&f).expect("--adduser: failed to create folder");
                        let c = f.canonicalize().unwrap_or(f);
                        // Strip the \\?\ prefix Windows adds on canonicalize.
                        let s = c.display().to_string();
                        PathBuf::from(s.strip_prefix(r"\\?\").map(|s| s.to_string()).unwrap_or(s))
                    });
                if username.is_empty() || password.is_empty() {
                    eprintln!("--adduser: format RUSTCLOUD_ADDUSER=\"login:password:folder\"");
                    std::process::exit(2);
                }
                let folder = match folder {
                    Some(f) => f,
                    None => {
                        eprintln!("--adduser: folder is required (each user needs their own)");
                        std::process::exit(2);
                    }
                };
                setup::Setup { username, pass_hash: users::hash_password(&password), folder }
            }
            Err(_) => setup::prompt_new_user(&users.keys().cloned().collect::<Vec<_>>()),
        };
        let cfg_default_quota = data_dir
            .join("config.json")
            .exists()
            .then(|| fs::read_to_string(data_dir.join("config.json")).ok())
            .flatten()
            .and_then(|raw| serde_json::from_str::<Config>(&raw).ok())
            .map(|c| c.default_quota_kb)
            .unwrap_or(0);
        let cli_quota = arg("--quota")
            .and_then(|q| q.parse::<i64>().ok())
            .unwrap_or(cfg_default_quota);
        users::save_user_with_quota(&db_path, &s.username, &s.pass_hash, Some(&s.folder), Some(cli_quota));
        let _ = fs::create_dir_all(&s.folder);
        println!("User folder: {}", s.folder.display());
        println!("Quota (KB): {} (0/-1 = unlimited)", cli_quota);
        println!("User {} added.", s.username);
        if cfg!(windows) && !args.iter().any(|a| a == "--daemon") {
            println!("If the server is currently running, restart it to pick up the new user.");
        }
        return;
    }

    if edit_user {
        let db_path = data_dir.join("index.db");
        let (users, roots) = if db_path.exists() {
            users::load_users(&db_path)
        } else {
            (HashMap::new(), HashMap::new())
        };
        if let Ok(spec) = std::env::var("RUSTCLOUD_EDITUSER") {
            let mut it = spec.splitn(4, ':');
            let username = it.next().unwrap_or_default().trim().to_string();
            let quota_str = it.next().unwrap_or_default().trim().to_string();
            let folder_str = it.next().unwrap_or_default().trim().to_string();
            let password_str = it.next().unwrap_or_default().to_string();
            if username.is_empty() || !users.contains_key(&username) {
                eprintln!("--edituser: user '{username}' not found");
                std::process::exit(2);
            }
            let new_hash = if password_str.is_empty() {
                users[&username].clone()
            } else {
                users::hash_password(&password_str)
            };
            let new_folder = if folder_str.is_empty() {
                roots.get(&username).cloned()
            } else {
                let f = PathBuf::from(folder_str);
                let _ = fs::create_dir_all(&f);
                Some(f.canonicalize().unwrap_or(f))
            };
            let new_quota = if quota_str.is_empty() {
                None
            } else {
                quota_str.parse::<i64>().ok()
            };
            users::save_user_with_quota(&db_path, &username, &new_hash, new_folder.as_deref(), new_quota);
            println!("User {username} updated.");
            return;
        }
        println!("\n=== Edit Rustcloud User ===");
        let username = setup::read_line("Username: ");
        if !users.contains_key(&username) {
            eprintln!("User '{username}' not found.");
            std::process::exit(2);
        }
        let q_raw = setup::read_line("New quota in KB (0/-1 = unlimited, Enter = keep): ");
        let new_quota = if q_raw.is_empty() { None } else { q_raw.parse::<i64>().ok() };
        let f_raw = setup::read_line("New folder (Enter = keep current): ");
        let new_folder = if f_raw.is_empty() {
            roots.get(&username).cloned()
        } else {
            let f = PathBuf::from(f_raw);
            let _ = fs::create_dir_all(&f);
            Some(f.canonicalize().unwrap_or(f))
        };
        let p_raw = setup::read_line("New password (Enter = keep): ");
        let new_hash = if p_raw.is_empty() {
            users[&username].clone()
        } else {
            users::hash_password(&p_raw)
        };
        users::save_user_with_quota(&db_path, &username, &new_hash, new_folder.as_deref(), new_quota);
        println!("User {username} updated.");
        return;
    }

    if invite_mode {
        let db_path = data_dir.join("index.db");
        let cfg = data_dir
            .join("config.json")
            .exists()
            .then(|| fs::read_to_string(data_dir.join("config.json")).ok())
            .flatten()
            .and_then(|raw| serde_json::from_str::<Config>(&raw).ok());
        let quota_kb = arg("--quota")
            .and_then(|q| q.parse::<i64>().ok())
            .unwrap_or_else(|| cfg.as_ref().map(|c| c.default_quota_kb).unwrap_or(0));
        let token = users::create_invite(&db_path, quota_kb);
        let base = cfg
            .as_ref()
            .and_then(|c| c.public_host.as_ref().map(|h| {
                let s = c.public_scheme.as_deref().unwrap_or("http");
                match c.public_port {
                    Some(p) => format!("{s}://{h}:{p}"),
                    None => format!("{s}://{h}"),
                }
            }))
            .unwrap_or_else(|| {
                let p = cfg.as_ref().map(|c| c.port).unwrap_or(8080);
                format!("http://127.0.0.1:{p}")
            });
        println!("One-time invite link (quota {} KB):", quota_kb);
        println!("{base}/#/register?invite={token}");
        return;
    }

    let (cfg_host, cfg_port, users, user_roots, uploads_root, public_config, cfg_max_versions) = {
        // config.json lives in the app data directory.
        let config_path = data_dir.join("config.json");
        let (cfg_host, cfg_port, cfg_users, cfg_root, public_config, cfg_max_versions) = if config_path.exists() {
            let raw = fs::read_to_string(&config_path).expect("failed to read config.json");
            let config: Config = serde_json::from_str(&raw).expect("config.json: invalid format");
            let public_config = if config.public_host.is_some()
                || config.public_port.is_some()
                || config.public_scheme.is_some()
            {
                Some((
                    config.public_scheme.clone().unwrap_or_else(|| "http".into()),
                    config.public_host.clone().unwrap_or_else(|| "127.0.0.1".into()),
                    config.public_port,
                ))
            } else {
                None
            };
            // storage_root from old configs — base for migrating old users' folders.
            let root = data_dir.join(&config.storage_root);
            let root = root.canonicalize().unwrap_or(root);
            config::set_runtime_config(config.registration_enabled, config.default_quota_kb);
            (config.host, config.port, config.users, root, public_config, config.max_versions)
        } else {
            (
                "0.0.0.0".to_string(),
                8080,
                HashMap::new(),
                data_dir.join("data"),
                None,
                config::DEFAULT_MAX_VERSIONS,
            )
        };

        // Users live in index.db in the data directory (passwords are PBKDF2 hashes).
        // One-time migration from config.json (plaintext passwords) if the table is empty.
        let db_path = data_dir.join("index.db");
        users::migrate_config_users(&db_path, &cfg_users);
        let (mut users, mut user_roots) = users::load_users(&db_path);

        // Users without a folder (from older versions): give them the folder
        // from the old storage_root/<login> and record it in the DB.
        for name in users.keys().cloned().collect::<Vec<_>>() {
            if !user_roots.contains_key(&name) {
                let folder = cfg_root.join(&name);
                let _ = fs::create_dir_all(&folder);
                let folder = folder.canonicalize().unwrap_or(folder);
                let s = folder.display().to_string();
                let folder = PathBuf::from(
                    s.strip_prefix(r"\\?\").map(|s| s.to_string()).unwrap_or(s),
                );
                users::save_user(&db_path, &name, &users[&name], Some(&folder));
                user_roots.insert(name, folder);
            }
        }

        // First run: no users at all — run the wizard.
        if users.is_empty() {
            let s = setup::run_wizard(&data_dir.join("data"));
            let _ = fs::create_dir_all(&s.folder);
            users::save_user(&db_path, &s.username, &s.pass_hash, Some(&s.folder));
            let (u, r) = users::load_users(&db_path);
            users = u;
            user_roots = r;
            // Save the settings so subsequent runs skip the wizard.
            let _ = fs::write(
                &config_path,
                serde_json::json!({
                    "host": cfg_host,
                    "port": cfg_port,
                    "users": {}
                })
                .to_string(),
            );
            setup::print_addresses(cfg_port);
            if setup::offer_quiet() {
                if setup::relaunch_quiet(&data_dir) {
                    println!("Server started in silent mode, log: {}", data_dir.join("rustcloud.log").display());
                    return;
                }
                println!("Failed to restart in background — continuing in this window.");
            }
        }

        // Create user folders if they don't exist yet.
        for root in user_roots.values() {
            let _ = fs::create_dir_all(root);
        }

        let uploads_root = data_dir.join("uploads");
        (
            cfg_host,
            cfg_port,
            users,
            user_roots,
            uploads_root,
            public_config,
            cfg_max_versions,
        )
    };
    let host = cli_host.unwrap_or(cfg_host);
    let port = cli_port.map(|p| p.parse().expect("--port: number")).unwrap_or(cfg_port);
    let public_base_url = public_config.map(|(scheme, public_host, public_port)| {
        let public_port = public_port.unwrap_or(port);
        format!("{}://{}:{}", scheme, public_host, public_port)
    });

    let state = AppState {
        data_dir: data_dir.clone(),
        public_base_url,
        port,
        max_versions: cfg_max_versions,
        user_roots,
        uploads_root,
        users,
        login_flow: Arc::new(Mutex::new(HashMap::new())),
        push_tx: broadcast::channel::<Arc<PushPayload>>(64).0,
        db: Arc::new(Mutex::new(
            rusqlite::Connection::open_in_memory().expect("index: in-memory DB"),
        )),
        // Reader pool is populated in db_init (after the on-disk schema is ready).
        db_read: Arc::new(Mutex::new(Vec::new())),
        locks: Arc::new(Mutex::new(HashMap::new())),
    };
    let _ = fs::create_dir_all(&state.uploads_root);

    let app = Router::new()
        .route("/status.php", get(status_php))
        // Notes API: notes as .md files in the user's folder.
        .route("/index.php/apps/notes/api/{*rest}", any(notes::router))
        .route("/index.php/apps/notes/api", any(notes::router))

        // Trash bin (files_trashbin-compatible DAV endpoint).
        .route("/remote.php/dav/trashbin", any(trash::handler))
        .route("/remote.php/dav/trashbin/", any(trash::handler))
        .route("/remote.php/dav/trashbin/{*rest}", any(trash::handler))
        // File versions (files_versions-compatible DAV endpoint).
        .route("/remote.php/dav/versions", any(versions::handler))
        .route("/remote.php/dav/versions/", any(versions::handler))
        .route("/remote.php/dav/versions/{*rest}", any(versions::handler))
        .route("/remote.php/dav/systemtags", any(systemtags::systemtags_collection))
        .route("/remote.php/dav/systemtags/", any(systemtags::systemtags_collection))
        .route("/remote.php/dav/systemtags/{id}", any(systemtags::systemtags_item))
        .route("/remote.php/dav/systemtags-relations/files/{*rest}", any(systemtags::systemtags_relations))
        // Activity feed (OCS Activity API v2).
        .route("/ocs/v1.php/apps/activity/api/v2/activity/{*rest}", any(activity::handler))
        .route("/ocs/v2.php/apps/activity/api/v2/activity/{*rest}", any(activity::handler))
        .route("/ocs/v1.php/apps/activity/api/v2/activity", any(activity::handler))
        .route("/ocs/v2.php/apps/activity/api/v2/activity", any(activity::handler))
        // Web UI endpoints (ZIP download, server-wide Recent, SQLite-backed Tags).
        .route("/api/download/zip", post(web_api::download_zip).get(web_api::download_zip_by_ticket))
        .route("/api/download/zip/ticket", post(web_api::download_zip_ticket))
        .route("/api/recent", get(web_api::recent_files))
        .route("/api/tags", get(web_api::tags_get).post(web_api::tags_add).delete(web_api::tags_remove))
        .route("/api/app-passwords", get(web_api::app_passwords_list).post(web_api::app_passwords_create))
        .route("/api/app-passwords/{id}", delete(web_api::app_passwords_delete))
        .route("/api/server-info", get(web_api::server_info))
        .route("/api/auth-config", get(web_api::auth_config))
        .route("/api/register", post(web_api::register_user))
        .route("/api/change-password", post(web_api::change_password))
        .route("/api/qr-login/start", post(web_api::qr_login_start))
        .route("/api/qr-login/poll", post(web_api::qr_login_poll))
        .route("/api/qr-login/confirm", post(web_api::qr_login_confirm))
        // Root /api/* aliases for Memories (clients with cached baseUrl=<server>).
        .route("/api/{*rest}", any(memories::root_router))
        // Memories API (Memories Android clients): describe without authorization.
        .route("/index.php/apps/memories/api/describe", get(memories::describe))
        .route("/apps/memories/api/describe", get(memories::describe))
        .route("/index.php/apps/memories/api/config", get(memories::config))
        .route("/apps/memories/api/config", get(memories::config))
        .route("/index.php/apps/memories/api/config/{key}", put(memories::set_config))
        .route("/apps/memories/api/config/{key}", put(memories::set_config))
        .route("/index.php/apps/memories/api/days", get(memories::days))
        .route("/apps/memories/api/days", get(memories::days))
        .route("/index.php/apps/memories/api/days/{ids}", get(memories::day))
        .route("/apps/memories/api/days/{ids}", get(memories::day))
        .route("/index.php/apps/memories/api/image/preview/{id}", get(memories::preview))
        .route("/apps/memories/api/image/preview/{id}", get(memories::preview))
        .route("/index.php/apps/memories/api/image/info/{id}", get(memories::info))
        .route("/apps/memories/api/image/info/{id}", get(memories::info))
        .route("/index.php/apps/memories/api/stream/{id}", get(memories::stream))
        .route("/apps/memories/api/stream/{id}", get(memories::stream))
        .route("/index.php/apps/memories/api/clusters/{*rest}", get(memories::clusters))
        .route("/apps/memories/api/clusters/{*rest}", get(memories::clusters))
        .route("/index.php/apps/memories/api/folders/sub", get(memories::folders_sub))
        .route("/apps/memories/api/folders/sub", get(memories::folders_sub))
        // Login Flow v1 & v2
        .route("/index.php/login/flow", any(login_v1_flow))
        .route("/login/flow", any(login_v1_flow))
        .route("/index.php/login/v2", post(login_v2_start))
        .route("/index.php/login/v2/poll", any(login_v2_poll))
        .route("/index.php/login/v2/flow/{token}", any(login_flow_page))
        // Client heartbeat: empty 204.
        .route("/index.php/204", get(heartbeat))
        // Photos albums: empty collection instead of 404 (otherwise "album error").
        .route("/remote.php/dav/photos/{*rest}", any(photos_albums))
        .route("/remote.php/dav/photos", any(photos_albums))
        // Files app icon from navigation/apps — serve a stub.
        .route("/apps/files/img/app.svg", get(app_icon_svg))
        // notify_push websocket
        .route("/ws", any(ws_handler))
        // Nextcloud Talk HPB signaling websocket
        .route("/standalone-signaling/spreed", any(signaling::ws_spreed_handler))
        .route("/standalone-signaling/spreed/", any(signaling::ws_spreed_handler))
        .route("/standalone-signaling/spreed/spreed", any(signaling::ws_spreed_handler))
        // search (the client uses v2)
        .route("/ocs/v1.php/search/providers", get(search_providers))
        .route("/ocs/v2.php/search/providers", get(search_providers))
        .route("/ocs/v1.php/search/providers/{provider}/search", get(search_files))
        .route("/ocs/v2.php/search/providers/{provider}/search", get(search_files))
        // navigation
        .route("/ocs/v1.php/core/navigation/apps", get(navigation_apps))
        .route("/ocs/v2.php/core/navigation/apps", get(navigation_apps))
        // User avatars: generated default or the authenticated user's custom image.
        .route("/remote.php/dav/avatars/{*rest}", get(avatar::get))
        .route("/index.php/avatar/{*rest}", get(avatar::get))
        .route("/index.php/avatar", post(avatar::upload).delete(avatar::delete))
        .route("/index.php/avatar/", post(avatar::upload).delete(avatar::delete))
        .route("/index.php/core/preview", get(preview))
        // Yaga/Neon and other clients request previews as preview.png.
        .route("/index.php/core/preview.png", get(preview))
        .route("/ocs/v1.php/cloud/capabilities", get(capabilities))
        .route("/ocs/v2.php/cloud/capabilities", get(capabilities))
        .route("/ocs/v1.php/cloud/user", get(ocs_user))
        .route("/ocs/v2.php/cloud/user", get(ocs_user))
        .route("/ocs/v1.php/cloud/users/{id}", get(ocs_user))
        .route("/ocs/v2.php/cloud/users/{id}", get(ocs_user))
        .route(
            "/ocs/v1.php/apps/notifications/api/v2/notifications",
            get(talk::notifications_list).delete(talk::notifications_delete_all),
        )
        .route(
            "/ocs/v2.php/apps/notifications/api/v2/notifications",
            get(talk::notifications_list).delete(talk::notifications_delete_all),
        )
        .route(
            "/ocs/v1.php/apps/notifications/api/v2/notifications/{id}",
            get(talk::notifications_get_one).delete(talk::notifications_delete_one),
        )
        .route(
            "/ocs/v2.php/apps/notifications/api/v2/notifications/{id}",
            get(talk::notifications_get_one).delete(talk::notifications_delete_one),
        )
        .route(
            "/ocs/v2.php/apps/user_status/api/v1/predefined_statuses",
            get(predefined_statuses),
        )
        .route(
            "/ocs/v1.php/apps/user_status/api/v1/predefined_statuses",
            get(predefined_statuses),
        )
        .route(
            "/ocs/v2.php/apps/user_status/api/v1/user_status",
            get(user_status::user_status_get).delete(user_status::user_status_reset),
        )
        .route(
            "/ocs/v1.php/apps/user_status/api/v1/user_status",
            get(user_status::user_status_get).delete(user_status::user_status_reset),
        )
        .route(
            "/ocs/v2.php/apps/user_status/api/v1/user_status/status",
            put(user_status::user_status_set_status),
        )
        .route(
            "/ocs/v1.php/apps/user_status/api/v1/user_status/status",
            put(user_status::user_status_set_status),
        )
        .route(
            "/ocs/v2.php/apps/user_status/api/v1/user_status/message/custom",
            put(user_status::user_status_set_custom_message),
        )
        .route(
            "/ocs/v1.php/apps/user_status/api/v1/user_status/message/custom",
            put(user_status::user_status_set_custom_message),
        )
        .route(
            "/ocs/v2.php/apps/user_status/api/v1/user_status/message/predefined",
            put(user_status::user_status_set_predefined_message),
        )
        .route(
            "/ocs/v1.php/apps/user_status/api/v1/user_status/message/predefined",
            put(user_status::user_status_set_predefined_message),
        )
        .route(
            "/ocs/v2.php/apps/user_status/api/v1/user_status/message",
            delete(user_status::user_status_clear_message),
        )
        .route(
            "/ocs/v1.php/apps/user_status/api/v1/user_status/message",
            delete(user_status::user_status_clear_message),
        )
        .route(
            "/ocs/v2.php/apps/user_status/api/v1/heartbeat",
            any(user_status::user_status_heartbeat),
        )
        .route(
            "/ocs/v1.php/apps/user_status/api/v1/heartbeat",
            any(user_status::user_status_heartbeat),
        )
        .route(
            "/ocs/v2.php/apps/user_status/api/v1/statuses",
            get(user_status::user_status_list),
        )
        .route(
            "/ocs/v1.php/apps/user_status/api/v1/statuses",
            get(user_status::user_status_list),
        )
        .route(
            "/ocs/v2.php/apps/user_status/api/v1/statuses/{user_id}",
            get(user_status::user_status_get_other),
        )
        .route(
            "/ocs/v1.php/apps/user_status/api/v1/statuses/{user_id}",
            get(user_status::user_status_get_other),
        )
        .route(
            "/ocs/v2.php/apps/notifications/api/v2/push",
            post(push_proxy::push_register).delete(push_proxy::push_delete),
        )
        .route(
            "/ocs/v1.php/apps/notifications/api/v2/push",
            post(push_proxy::push_register).delete(push_proxy::push_delete),
        )
        .route("/ocs/v2.php/core/apppassword", delete(apppassword_delete))
        .route(
            "/ocs/v1.php/apps/files_sharing/api/v1/shares",
            get(shares_list).post(shares_create),
        )
        .route(
            "/ocs/v2.php/apps/files_sharing/api/v1/shares",
            get(shares_list).post(shares_create),
        )
        .route(
            "/ocs/v1.php/apps/files_sharing/api/v1/shares/{id}",
            get(shares::shares_get).put(shares::shares_update).delete(shares::shares_delete),
        )
        .route(
            "/ocs/v2.php/apps/files_sharing/api/v1/shares/{id}",
            get(shares::shares_get).put(shares::shares_update).delete(shares::shares_delete),
        )
        .route(
            "/ocs/v1.php/apps/files_sharing/api/v1/sharees",
            get(shares::sharees),
        )
        .route(
            "/ocs/v2.php/apps/files_sharing/api/v1/sharees",
            get(shares::sharees),
        )
        // Nextcloud Talk (spreed) text-only messaging OCS API
        .route("/ocs/v2.php/core/autocomplete/get", get(talk::core_autocomplete))
        .route("/ocs/v1.php/core/autocomplete/get", get(talk::core_autocomplete))
        .route("/index.php/contactsmenu/findOne", post(|| async { axum::Json(serde_json::json!({})) }))
        .route("/contactsmenu/findOne", post(|| async { axum::Json(serde_json::json!({})) }))
        .route("/ocs/v2.php/apps/files/api/v1/templates", get(talk::files_templates_empty))
        .route("/ocs/v1.php/apps/files/api/v1/templates", get(talk::files_templates_empty))
        .route("/ocs/v2.php/profile/{user_id}", get(talk::profile_ok))
        .route("/ocs/v2.php/references/resolve", get(talk::references_resolve_ok))
        .route("/ocs/v2.php/apps/dav/api/v1/events/upcoming", get(talk::upcoming_events_empty))
        .route("/ocs/v1.php/apps/dav/api/v1/events/upcoming", get(talk::upcoming_events_empty))
        .route("/ocs/v2.php/apps/spreed/api/{ver}/signaling/settings", get(talk::signaling_settings))
        .route("/ocs/v1.php/apps/spreed/api/{ver}/signaling/settings", get(talk::signaling_settings))
        .route("/ocs/v2.php/apps/spreed/api/{ver}/signaling/{token}", any(talk::signaling_room))
        .route("/ocs/v1.php/apps/spreed/api/{ver}/signaling/{token}", any(talk::signaling_room))
        .route("/ocs/v2.php/apps/spreed/api/{ver}/call/{token}", get(talk::call_get_peers).post(talk::call_join).put(talk::call_update_flags).delete(talk::call_leave))
        .route("/ocs/v1.php/apps/spreed/api/{ver}/call/{token}", get(talk::call_get_peers).post(talk::call_join).put(talk::call_update_flags).delete(talk::call_leave))
        .route("/ocs/v2.php/apps/spreed/api/{ver}/call/{token}/ring/{attendee_id}", post(talk::call_ring))
        .route("/ocs/v1.php/apps/spreed/api/{ver}/call/{token}/ring/{attendee_id}", post(talk::call_ring))
        .route("/ocs/v2.php/apps/spreed/api/{ver}/listed-room", get(talk::listed_rooms))
        .route("/ocs/v1.php/apps/spreed/api/{ver}/listed-room", get(talk::listed_rooms))
        .route("/ocs/v2.php/apps/spreed/api/{ver}/federation/invitation", get(talk::federation_invitations_empty))
        .route("/ocs/v1.php/apps/spreed/api/{ver}/federation/invitation", get(talk::federation_invitations_empty))
        .route("/ocs/v2.php/apps/spreed/api/{ver}/reaction/{token}/{message_id}", get(talk::reaction_list).post(talk::reaction_add).delete(talk::reaction_delete))
        .route("/ocs/v1.php/apps/spreed/api/{ver}/reaction/{token}/{message_id}", get(talk::reaction_list).post(talk::reaction_add).delete(talk::reaction_delete))
        .route("/ocs/v2.php/apps/spreed/api/{ver}/room/{token}/breakout-rooms", get(talk::room_breakout_rooms))
        .route("/ocs/v1.php/apps/spreed/api/{ver}/room/{token}/breakout-rooms", get(talk::room_breakout_rooms))
        .route("/ocs/v2.php/apps/spreed/api/{ver}/room/{token}/breakout-rooms/participants", get(talk::room_breakout_rooms))
        .route("/ocs/v1.php/apps/spreed/api/{ver}/room/{token}/breakout-rooms/participants", get(talk::room_breakout_rooms))
        .route("/ocs/v2.php/apps/spreed/api/{ver}/room/{token}/avatar", get(talk::room_avatar).post(talk::room_avatar_upload).delete(talk::room_avatar_delete))
        .route("/ocs/v1.php/apps/spreed/api/{ver}/room/{token}/avatar", get(talk::room_avatar).post(talk::room_avatar_upload).delete(talk::room_avatar_delete))
        .route("/ocs/v2.php/apps/spreed/api/{ver}/room/{token}/avatar/dark", get(talk::room_avatar))
        .route("/ocs/v1.php/apps/spreed/api/{ver}/room/{token}/avatar/dark", get(talk::room_avatar))
        .route("/ocs/v2.php/apps/spreed/api/{ver}/room/{token}/avatar/emoji", post(talk::room_avatar_emoji))
        .route("/ocs/v1.php/apps/spreed/api/{ver}/room/{token}/avatar/emoji", post(talk::room_avatar_emoji))
        .route("/ocs/v2.php/apps/spreed/api/{ver}/room/{token}/archive", post(talk::room_archive_set).delete(talk::room_archive_unset))
        .route("/ocs/v1.php/apps/spreed/api/{ver}/room/{token}/archive", post(talk::room_archive_set).delete(talk::room_archive_unset))
        .route("/ocs/v2.php/apps/spreed/api/{ver}/room/{token}/listable", axum::routing::put(talk::room_set_listable))
        .route("/ocs/v1.php/apps/spreed/api/{ver}/room/{token}/listable", axum::routing::put(talk::room_set_listable))
        .route("/ocs/v2.php/apps/spreed/api/{ver}/room/{token}/participants/state", axum::routing::put(talk::participants_state_ok))
        .route("/ocs/v1.php/apps/spreed/api/{ver}/room/{token}/participants/state", axum::routing::put(talk::participants_state_ok))
        .route("/ocs/v2.php/apps/spreed/api/{ver}/chat/{token}/share", get(talk::chat_share_list))
        .route("/ocs/v1.php/apps/spreed/api/{ver}/chat/{token}/share", get(talk::chat_share_list))
        .route("/ocs/v2.php/apps/spreed/api/{ver}/chat/{token}/share/overview", get(talk::chat_share_overview))
        .route("/ocs/v1.php/apps/spreed/api/{ver}/chat/{token}/share/overview", get(talk::chat_share_overview))
        .route("/ocs/v2.php/apps/spreed/api/{ver}/chat/{token}/{message_id}/context", get(talk::chat_message_context))
        .route("/ocs/v1.php/apps/spreed/api/{ver}/chat/{token}/{message_id}/context", get(talk::chat_message_context))
        .route("/ocs/v2.php/apps/spreed/api/{ver}/chat/{token}/schedule", get(talk::chat_schedule_empty))
        .route("/ocs/v1.php/apps/spreed/api/{ver}/chat/{token}/schedule", get(talk::chat_schedule_empty))
        .route("/ocs/v2.php/apps/spreed/api/{ver}/chat/subscribed-threads", get(talk::chat_subscribed_threads_empty))
        .route("/ocs/v1.php/apps/spreed/api/{ver}/chat/subscribed-threads", get(talk::chat_subscribed_threads_empty))
        .route("/ocs/v2.php/apps/spreed/api/{ver}/room", get(talk::rooms_list).post(talk::room_create))
        .route("/ocs/v1.php/apps/spreed/api/{ver}/room", get(talk::rooms_list).post(talk::room_create))
        .route("/ocs/v2.php/apps/spreed/api/{ver}/room/note-to-self", get(talk::room_note_to_self))
        .route("/ocs/v1.php/apps/spreed/api/{ver}/room/note-to-self", get(talk::room_note_to_self))
        .route("/ocs/v2.php/apps/spreed/api/{ver}/room/{token}", get(talk::room_get).put(talk::room_rename).delete(talk::room_delete))
        .route("/ocs/v1.php/apps/spreed/api/{ver}/room/{token}", get(talk::room_get).put(talk::room_rename).delete(talk::room_delete))
        .route("/ocs/v2.php/apps/spreed/api/{ver}/room/{token}/description", axum::routing::put(talk::room_set_description))
        .route("/ocs/v1.php/apps/spreed/api/{ver}/room/{token}/description", axum::routing::put(talk::room_set_description))
        .route("/ocs/v2.php/apps/spreed/api/{ver}/room/{token}/read-only", axum::routing::put(talk::room_set_read_only))
        .route("/ocs/v1.php/apps/spreed/api/{ver}/room/{token}/read-only", axum::routing::put(talk::room_set_read_only))
        .route("/ocs/v2.php/apps/spreed/api/{ver}/room/{token}/attendees/permissions", axum::routing::put(talk::room_set_attendee_permissions))
        .route("/ocs/v1.php/apps/spreed/api/{ver}/room/{token}/attendees/permissions", axum::routing::put(talk::room_set_attendee_permissions))
        .route("/ocs/v2.php/apps/spreed/api/{ver}/room/{token}/permissions/all", axum::routing::put(talk::room_set_default_permissions))
        .route("/ocs/v1.php/apps/spreed/api/{ver}/room/{token}/permissions/all", axum::routing::put(talk::room_set_default_permissions))
        .route("/ocs/v2.php/apps/spreed/api/{ver}/room/{token}/mention-permissions", axum::routing::put(talk::room_set_mention_permissions))
        .route("/ocs/v1.php/apps/spreed/api/{ver}/room/{token}/mention-permissions", axum::routing::put(talk::room_set_mention_permissions))
        .route("/ocs/v2.php/apps/spreed/api/{ver}/room/{token}/notify", post(talk::room_set_notify))
        .route("/ocs/v1.php/apps/spreed/api/{ver}/room/{token}/notify", post(talk::room_set_notify))
        .route("/ocs/v2.php/apps/spreed/api/{ver}/room/{token}/notify-calls", post(talk::room_set_notify_calls))
        .route("/ocs/v1.php/apps/spreed/api/{ver}/room/{token}/notify-calls", post(talk::room_set_notify_calls))
        .route("/ocs/v2.php/apps/spreed/api/{ver}/room/{token}/public", post(talk::room_make_public).delete(talk::room_make_private))
        .route("/ocs/v1.php/apps/spreed/api/{ver}/room/{token}/public", post(talk::room_make_public).delete(talk::room_make_private))
        .route("/ocs/v2.php/apps/spreed/api/{ver}/room/{token}/participants", get(talk::room_participants).post(talk::room_add_participant).delete(talk::room_remove_participant))
        .route("/ocs/v1.php/apps/spreed/api/{ver}/room/{token}/participants", get(talk::room_participants).post(talk::room_add_participant).delete(talk::room_remove_participant))
        .route("/ocs/v2.php/apps/spreed/api/{ver}/room/{token}/participants/self", delete(talk::room_leave_self))
        .route("/ocs/v1.php/apps/spreed/api/{ver}/room/{token}/participants/self", delete(talk::room_leave_self))
        .route("/ocs/v2.php/apps/spreed/api/{ver}/room/{token}/moderators", post(talk::room_promote_moderator).delete(talk::room_demote_moderator))
        .route("/ocs/v1.php/apps/spreed/api/{ver}/room/{token}/moderators", post(talk::room_promote_moderator).delete(talk::room_demote_moderator))
        .route("/ocs/v2.php/apps/spreed/api/{ver}/room/{token}/participants/active", post(talk::room_join_active).delete(talk::room_leave_active))
        .route("/ocs/v1.php/apps/spreed/api/{ver}/room/{token}/participants/active", post(talk::room_join_active).delete(talk::room_leave_active))
        .route("/ocs/v2.php/apps/spreed/api/{ver}/room/{token}/favorite", post(talk::room_favorite_set).delete(talk::room_favorite_unset))
        .route("/ocs/v1.php/apps/spreed/api/{ver}/room/{token}/favorite", post(talk::room_favorite_set).delete(talk::room_favorite_unset))
        .route("/ocs/v2.php/apps/spreed/api/{ver}/room/{token}/favorites", post(talk::room_favorite_set).delete(talk::room_favorite_unset))
        .route("/ocs/v1.php/apps/spreed/api/{ver}/room/{token}/favorites", post(talk::room_favorite_set).delete(talk::room_favorite_unset))
        .route("/ocs/v2.php/apps/spreed/api/{ver}/chat/{token}", get(talk::chat_receive).post(talk::chat_send))
        .route("/ocs/v1.php/apps/spreed/api/{ver}/chat/{token}", get(talk::chat_receive).post(talk::chat_send))
        .route("/ocs/v2.php/apps/spreed/api/{ver}/chat/{token}/read", post(talk::chat_read).delete(talk::chat_unread))
        .route("/ocs/v1.php/apps/spreed/api/{ver}/chat/{token}/read", post(talk::chat_read).delete(talk::chat_unread))
        .route("/ocs/v2.php/apps/spreed/api/{ver}/chat/{token}/attachment", post(talk::chat_attachment_post))
        .route("/ocs/v1.php/apps/spreed/api/{ver}/chat/{token}/attachment", post(talk::chat_attachment_post))
        .route("/ocs/v2.php/apps/spreed/api/{ver}/chat/{token}/mentions", get(talk::chat_mentions))
        .route("/ocs/v1.php/apps/spreed/api/{ver}/chat/{token}/mentions", get(talk::chat_mentions))
        .route("/core/img/filetypes/link.svg", get(talk::filetype_link_svg))
        .route("/ocs/v2.php/apps/spreed/api/{ver}/chat/{token}/attachment/folder", post(talk::chat_attachment_folder))
        .route("/ocs/v1.php/apps/spreed/api/{ver}/chat/{token}/attachment/folder", post(talk::chat_attachment_folder))
        .route("/ocs/v2.php/apps/spreed/api/{ver}/chat/{token}/{message_id}", axum::routing::put(talk::chat_edit).delete(talk::chat_delete))
        .route("/ocs/v1.php/apps/spreed/api/{ver}/chat/{token}/{message_id}", axum::routing::put(talk::chat_edit).delete(talk::chat_delete))
        .route("/ocs/v2.php/apps/spreed/api/{ver}/chat/{token}/{message_id}/pin", post(talk::chat_pin).delete(talk::chat_unpin))
        .route("/ocs/v1.php/apps/spreed/api/{ver}/chat/{token}/{message_id}/pin", post(talk::chat_pin).delete(talk::chat_unpin))
        .route("/ocs/v2.php/apps/spreed/api/{ver}/chat/{token}/{message_id}/pin/self", axum::routing::delete(talk::chat_unpin_self))
        .route("/ocs/v1.php/apps/spreed/api/{ver}/chat/{token}/{message_id}/pin/self", axum::routing::delete(talk::chat_unpin_self))
        .route("/ocs/v2.php/apps/spreed/api/{ver}/chat/{token}/{message_id}/reminder", get(talk::chat_reminder_get).post(talk::chat_reminder_set).delete(talk::chat_reminder_delete))
        .route("/ocs/v1.php/apps/spreed/api/{ver}/chat/{token}/{message_id}/reminder", get(talk::chat_reminder_get).post(talk::chat_reminder_set).delete(talk::chat_reminder_delete))
        .route("/ocs/v2.php/apps/spreed/api/{ver}/poll/{token}", post(talk::poll_create))
        .route("/ocs/v1.php/apps/spreed/api/{ver}/poll/{token}", post(talk::poll_create))
        .route("/ocs/v2.php/apps/spreed/api/{ver}/poll/{token}/drafts", get(talk::poll_drafts_empty))
        .route("/ocs/v1.php/apps/spreed/api/{ver}/poll/{token}/drafts", get(talk::poll_drafts_empty))
        .route("/ocs/v2.php/apps/spreed/api/{ver}/poll/{token}/{poll_id}", get(talk::poll_get).post(talk::poll_vote).delete(talk::poll_close))
        .route("/ocs/v1.php/apps/spreed/api/{ver}/poll/{token}/{poll_id}", get(talk::poll_get).post(talk::poll_vote).delete(talk::poll_close))
        .route("/call/{token}", get(talk::call_link_stub))
        .route("/index.php/call/{token}", get(talk::call_link_stub))
        // Public links: page + download + WebDAV proxy by token.
        .route("/s/{*rest}", any(shares::public_page))
        .route("/s/", any(shares::public_page))
        .route("/index.php/s/{*rest}", any(shares::public_page))
        .route("/public.php", axum::routing::options(dav_options_probe))
        .route("/public.php/", axum::routing::options(dav_options_probe))
        .route("/public.php/webdav", any(shares::public_webdav))
        .route("/public.php/webdav/", any(shares::public_webdav))
        .route("/public.php/webdav/{*rest}", any(shares::public_webdav))
        .route("/", get(index).options(dav_options_probe))
        .route("/index.php", get(index))
        .route("/index.php/f/{fileid}", get(index))
        .route("/index.php/apps/files", get(index))
        .route("/index.php/apps/files/{*rest}", get(index))
        .route("/assets/{file}", get(web_asset))
        // Important: the route must match both "/demo" and "/demo/" — no trailing-slash redirect.
        .route("/remote.php/dav/files/", any(dav_handler))
        .route("/remote.php/dav/files/{*rest}", any(dav_handler))
        // webdav alias: same handler, the path is rewritten internally to /dav/files/<user>/...
        // DAV root: on the real server it requires auth (401 + WWW-Authenticate).
        // The Android client probes HEAD /remote.php/dav as a DAV availability check.
        .route("/remote.php/dav", any(dav_favorites_root))
        .route("/remote.php/dav/", any(dav_favorites_root))
        .route("/remote.php/webdav", any(dav_handler))
        .route("/remote.php/webdav/", any(dav_handler))
        .route("/remote.php/webdav/{*rest}", any(dav_handler))
        // Chunked upload (the client advertises dav.chunking 1.0)
        .route("/remote.php/dav/uploads/", any(uploads_handler))
        .route("/remote.php/dav/uploads/{*rest}", any(uploads_handler))
        .route("/.well-known/caldav", any(caldav::well_known_caldav))
        .route("/remote.php/dav/principals/users/{*rest}", any(caldav::principals_handler))
        .route("/remote.php/dav/calendars/{*rest}", any(caldav::calendars_handler))
        .route("/apps/calendar/v1/autocompletion/attendee", axum::routing::post(caldav::attendee_autocomplete))
        .route("/index.php/apps/calendar/v1/autocompletion/attendee", axum::routing::post(caldav::attendee_autocomplete))
        .with_state(state.clone())
        // Large files: lift the default 2 MB body limit (otherwise PUT > 2 MB -> 413).
        .layer(axum::extract::DefaultBodyLimit::max(4 * 1024 * 1024 * 1024))
        .layer(axum::middleware::from_fn(log_requests))
        .layer(axum::middleware::from_fn_with_state(state.clone(), share_write_guard));

    let addr = format!("{host}:{port}");
    let listener = tokio::net::TcpListener::bind(&addr)
        .await
        .unwrap_or_else(|e| panic!("failed to bind {addr}: {e}"));
    println!("Rustcloud on http://{addr}");
    println!("User folders:");
    for (u, r) in &state.user_roots {
        println!("  {u} -> {}", r.display());
    }
    caldav::db_init(&state);
    talk::db_init(&state);
    talk::start_reminder_worker(state.clone());
    init_etag_salt(&state);
    println!("Users: {}", state.users.keys().cloned().collect::<Vec<_>>().join(", "));

    // Storage watcher for notify_push
    {
        let st = state.clone();
        tokio::spawn(async move { storage_watcher(st).await });
    }

    // PID file for `rustcloud stop`.
    setup::write_pid_file(&data_dir);

    // Graceful shutdown: Ctrl+C (Windows/Linux) and SIGTERM (Linux, `rustcloud stop`).
    async fn shutdown_signal() {
        #[cfg(windows)]
        {
            let _ = tokio::signal::ctrl_c().await;
        }
        #[cfg(not(windows))]
        {
            use tokio::signal::unix::{signal, SignalKind};
            let mut term = signal(SignalKind::terminate()).expect("SIGTERM handler");
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {}
                _ = term.recv() => {}
            }
        }
    }

    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal())
    .await
    .unwrap();
    setup::remove_pid_file(&state.data_dir);
    println!("Server stopped.");
}
