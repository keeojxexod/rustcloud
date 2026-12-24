<div align="center">
  <img src="assets/logo.svg" alt="Rustcloud logo" width="240">
</div>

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
- **Image Thumbnails**: JPEG/PNG/GIF/WebP/BMP previews are generated automatically (256 px, cached on disk) with EXIF-orientation handling; Photos Albums endpoints are supported.
- **Favorites**: The "Favorites" view in mobile and desktop clients works via SEARCH/REPORT over `oc:favorite`.
- **Sharing & Permissions**: Share files and folders with users (view/edit) or via public links, with live UI updates and searchable sharee autocomplete.
- **User Avatars**: Deterministic GitHub-style transparent identicons generated automatically for every user, plus custom square PNG/JPEG avatar upload and reset in Settings (`POST`/`DELETE /index.php/avatar/`, DAV sizes up to 1024 px).
- **File Search**: Implements the client search API (search providers) over the served folder.
- **Real Quota**: Free/used space is reported from the actual disk.
- **Multi-User**: Each user has their own arbitrary folder on disk (`user1` → `C:\temp`,
  `user2` → `D:\data`, ...); passwords are stored as PBKDF2-HMAC-SHA256 hashes (never in plain text).
- **Basic Auth + Login Flow v2**: Clients authenticate through the standard browser login flow.
- **Reverse-Proxy Friendly**: Correct absolute URLs behind HTTPS reverse proxies (`X-Forwarded-*`).
- **Cross-Platform**: Windows (x64) and Linux (x64 glibc, x64 static musl, arm64 musl); quiet/background mode without a console window on Windows.

## 📦 Download

Ready-to-run binaries are published on the [Releases](https://github.com/keeojxexod/rustcloud/releases) page. Every release includes:

| Archive | Platform |
|---|---|
| `rustcloud-vX.Y.Z-windows-x64.zip` | Windows x64 |
| `rustcloud-vX.Y.Z-linux-x64.tar.gz` | Linux x64 (glibc) |
| `rustcloud-vX.Y.Z-linux-x64-musl.tar.gz` | Linux x64, static — runs on any distribution |
| `rustcloud-vX.Y.Z-linux-arm64-musl.tar.gz` | Linux ARM64 (e.g. Raspberry Pi), static |

Or build it yourself:

```
git clone https://github.com/keeojxexod/rustcloud
cd rustcloud
cargo build --release
```

## 🛠️ Quick Start

### 1. First Run

Unpack the archive and start the binary (no arguments needed):

```
./rustcloud            # Linux
rustcloud.exe          # Windows
```

A **first-run wizard** starts in the terminal: it asks for an administrator name,
a password (stored as a PBKDF2-HMAC-SHA256 hash, never in plain text) and the
administrator's folder, then prints the addresses clients can connect to,
e.g. `http://192.168.0.10:8080/`.
It can also relaunch the server in **quiet mode** — a background process with no
console window (Windows), logging to `rustcloud.log`.

### 2. Add More Users (Optional)

```
rustcloud --adduser
```

You will be asked for the user name, password and the folder to share for that user.
Each user gets **their own arbitrary folder** — it can be anywhere on disk:

- `user1` → `C:\temp`
- `user2` → `C:\downloads\test`
- `user3` → `D:\data`

For scripts there is a non-interactive variant: `RUSTCLOUD_ADDUSER="login:password:folder"`.
Restart the server afterwards so it picks up the new user.

You can also specify the listen port and address on the command line:

```
./rustcloud --port 8080 --host 0.0.0.0
```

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
  --data-dir <PATH>    Use an isolated config/data directory (must be empty for a new instance)
  --port <PORT>        Listen port [default: 8080]
  --host <ADDRESS>     Listen address [default: 0.0.0.0]
  --adduser            Add a user (name, password, their folder) and exit;
                       non-interactive: RUSTCLOUD_ADDUSER="login:password:folder"
  stop                 Stop the running server (reads rustcloud.pid)
  -h, --help           Print help information
```

### Public links and absolute URLs

Set `public_host`, `public_port`, and optionally `public_scheme` in `config.json`
to control the base URL used in share links and other absolute client-facing URLs:

```json
{
  "host": "0.0.0.0",
  "port": 8081,
  "storage_root": "data",
  "public_host": "127.0.0.1",
  "public_port": 8081,
  "public_scheme": "http"
}
```

If these fields are absent, the server uses the request `Host` header and its
actual listening port as a fallback; it never falls back to a hard-coded `8080`.

### WebSocket change events

After authenticating, a client can send `listen notify_file_paths` to receive
path-aware events instead of a full rescan:

```
notify_file_path {"paths":[{"path":"folder/file.txt","area":"files"}]}
```

`path` is relative to the authenticated user's DAV root. `area` is `files`,
`trash`, or `system`; hidden Trash/system locations are not disclosed. Legacy
clients that do not subscribe continue to receive `notify_file` or
`notify_file_id` as before. Share events are sent only to the owner and, for a
user share, the recipient.

## Authentication

Authentication always goes through the user database (`users` table in
`index.db`, PBKDF2-hashed passwords): when a client connects, the server
checks that the user exists and the password is correct.

**Stopping the server**: run `rustcloud stop` — it reads the PID file
(`rustcloud.pid` in the config directory) and terminates the process.
Ctrl+C also performs a graceful shutdown; on Linux SIGTERM works the same way
(systemd sends it automatically for services).

All application data lives in the per-user config directory — `%APPDATA%\rustcloud`
on Windows, `~/.config/rustcloud` (XDG) on Linux:

| File / Folder | Purpose |
|---|---|
| `config.json` | host, port, storage root (written by the setup wizard) |
| `index.db` | SQLite index (files, folder sizes, favorites, users) |
| `previews/` | cached image thumbnails |
| `uploads/` | temporary chunked-upload files |
| `rustcloud.log` | server log in quiet mode |

Settings found next to the binary from older versions are migrated there automatically.

## 🛣️ Roadmap

- [x] WebDAV & OCS, Login Flow v2
- [x] Android / iOS photo auto-upload support
- [x] Desktop client VFS (virtual files) support
- [x] Chunked upload + Range (resume) downloads
- [x] `notify_push` (WebSocket) change notifications
- [x] SQLite index with recursive folder sizes
- [x] On-the-fly image thumbnails with caching (JPEG/PNG/GIF/WebP/BMP, EXIF orientation)
- [x] Favorites (mobile & desktop clients)
- [x] Multi-user with per-user folders and PBKDF2 password hashes
- [x] First-run setup wizard and quiet background mode
- [ ] Public sharing links & File Drop web interface
- [ ] Direct Subsonic API layer for streaming /Music folder
- [ ] CalDAV / CardDAV support over plain .ics / .vcf files
- [ ] Video thumbnails

## 📜 License

Distributed under the MIT License. See LICENSE for more information.
