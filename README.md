# Rustcloud

A blazing-fast, single-binary Nextcloud-compatible file server written in Rust. It serves your existing disk directories directly without proprietary storage layers or heavy databases.

## 🚀 Why Rustcloud?

Nextcloud provides fantastic ecosystem support across desktop and mobile devices, but running a full PHP-FPM, MariaDB, and Redis stack can be overkill for single users or lightweight home servers.

Rustcloud gives you the best of both worlds:

- **Zero-Migration "Live" Directories**: Your server folder remains a standard, plain-text directory on disk. Add, modify, or delete files directly in the OS, and your Nextcloud clients instantly pick up the changes (filesystem watcher + `notify_push` over WebSocket).
- **Native Nextcloud Client Support**: Works seamlessly with official Nextcloud desktop and mobile apps (Windows, macOS, Linux, Android, iOS) — including Login Flow v2, virtual files and photo auto-upload.
- **Single Binary**: Zero external dependencies, minimal RAM usage, and instant startup time.
- **No Database Bloat**: No external PostgreSQL or MySQL required. A tiny embedded SQLite index tracks folder sizes and etags; RAM usage does not depend on the number of files.

## ✨ Key Features

- **Full WebDAV**: PROPFIND / GET / PUT / MKCOL / MOVE / COPY / DELETE / PROPPATCH, chunked upload (`/remote.php/dav/uploads`) and `Range` resume for large files.
- **Mobile Auto-Upload**: Automatic backup for your photos and videos via the official Android/iOS Nextcloud app.
- **Virtual Files (VFS) Support**: Fully compatible with Windows VFS (Cloud Files API) on-demand file streaming.
- **Instant Change Propagation**: Native filesystem events (no polling) bubble up to the sync root; connected clients are notified over WebSocket (`notify_push`) and rescan immediately.
- **File Search**: Implements the client search API (search providers) over the served folder.
- **Real Quota**: Free/used space is reported from the actual disk.
- **Basic Auth + Login Flow v2**: Credentials in `config.json` or on the command line; clients authenticate through the standard browser login flow.
- **Reverse-Proxy Friendly**: Correct absolute URLs behind HTTPS reverse proxies (`X-Forwarded-*`).

## 🛠️ Quick Start

### 1. Installation

Build it yourself:

```
git clone <repository-url>
cd rustcloud
cargo build --release
```

### 2. Run in One Line

Point the server to any directory on your computer or NAS:

```
./rustcloud --root "/path/to/your/files" --port 8080 --user "user" --password "secret"
```

Or use a `config.json` next to the binary (also supports multiple users):

```json
{
  "host": "0.0.0.0",
  "port": 8080,
  "storage_root": "data",
  "users": { "demo": "demo" }
}
```

```
./rustcloud
```

If no users are configured yet, a **first-run wizard** starts in the terminal: it asks for
an administrator name, a password (stored as a PBKDF2-HMAC-SHA256 hash, never in plain
text) and a sync folder, then prints the addresses clients can connect to. It can also
relaunch the server in **quiet mode** — a background process with no console window
(Windows), logging to `rustcloud.log`. Users live in the `users` table of `index.db`;
plain-text users in `config.json` are migrated to hashed entries automatically.

All application data lives in the per-user config directory — `%APPDATA%\rustcloud`
on Windows, `~/.config/rustcloud` (XDG) on Linux: `config.json`, `index.db` (index,
favorites, users), `previews/`, `uploads/`, `.etag-salt` and `rustcloud.log`.
Settings next to the binary are detected and migrated there on first start.

### 3. Connect Your Clients

Open your official Nextcloud Desktop App or Nextcloud Mobile App, set the server address to:

```
http://<your-ip-or-domain>:8080
```

Log in with the credentials set during startup. You're good to go!

## 📋 Architecture Overview

```
+-------------------------------------------------------------------+
|              Official Nextcloud Apps / Browsers                   |
|      (Desktop VFS, Android/iOS Auto-Upload, Web Clients)          |
+-------------------------------------------------------------------+
                                  │
      ┌───────────────────────────┴───────────────────────────┐
      │  Nextcloud OCS API / WebDAV Protocols & Static Web    │
      └───────────────────────────┬───────────────────────────┘
                                  │
+-------------------------------------------------------------------+
|                            Rustcloud                              |
|   Axum Server | SQLite Index | FS Watcher | notify_push (WS)      |
+-------------------------------------------------------------------+
                                  │
      ┌───────────────────────────┴───────────────────────────┐
      │       Direct File System Access (source of truth)     │
      └───────────────────────────┬───────────────────────────┘
                                  │
+-------------------------------------------------------------------+
|                        Host File System                           |
|             e.g., C:\Data or /mnt/storage/my_files                |
+-------------------------------------------------------------------+
```

## ⚙️ Configuration & CLI Options

```
Usage: rustcloud [OPTIONS]

Options:
  --root <PATH>        Path to the served folder (one-user "share a folder" mode)
  --port <PORT>        Listen port [default: 8080]
  --host <ADDRESS>     Listen address [default: 0.0.0.0]
  --user <USER>        Username in --root mode [default: demo]
  --password <PASS>    Password in --root mode [default: demo]
  --adduser            Add a user (name, password, shared folder) and exit;
                       non-interactive: RUSTCLOUD_ADDUSER="login:password[:folder]"
  -h, --help           Print help information
```

Without `--root` the server reads `config.json` (found in the working directory or next to the binary). On the first run (no users yet) the setup wizard runs instead, and the chosen settings are written back to `config.json`.

## 🛣️ Roadmap

- [x] WebDAV & OCS, Login Flow v2
- [x] Android / iOS photo auto-upload support
- [x] Desktop client VFS (virtual files) support
- [x] Chunked upload + Range (resume) downloads
- [x] `notify_push` (WebSocket) change notifications
- [x] SQLite index with recursive folder sizes
- [ ] On-the-fly image thumbnails
- [ ] Public sharing links & File Drop web interface
- [ ] Direct Subsonic API layer for streaming /Music folder
- [ ] CalDAV / CardDAV support over plain .ics / .vcf files

## 📜 License

Distributed under the MIT License. See LICENSE for more information.
