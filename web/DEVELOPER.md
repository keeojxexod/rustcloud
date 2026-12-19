# Rustcloud Web UI — Developer & Agent Guide

A fast, lightweight Nextcloud-compatible web client built with **Svelte 5 + Vite 8 + Tailwind CSS v4**, embedded into the single-binary **Rust (`rustcloud`)** server.

## 1. Architecture Overview

```
fake-server-rs/
├── src/
│   ├── main.rs        # Axum router (WebDAV, OCS, WebSocket /ws, /api/*, web UI)
│   ├── auth.rs        # Basic/Bearer auth with 5-minute in-memory PBKDF2 cache
│   ├── shares.rs      # Shares (public links, user shares, sharees, public ZIP)
│   ├── web.rs         # Embeds web/dist/index.html via include_str!, serves /assets/*
│   └── web_api.rs     # Web UI endpoints: /api/recent, /api/download/zip, /api/tags + unit tests
└── web/
    ├── dist/          # Built assets (index.html embedded at Rust compile time)
    └── src/
        ├── App.svelte            # Main shell, state, keyboard shortcuts, WS sync, modals
        ├── lib/
        │   ├── api.js            # WebDAV / OCS / /api/* client, formatBytes, formatDate
        │   ├── skins.css         # Design tokens (skin × theme × accent), scrollbar & hover rules
        │   └── Logo.svelte       # Rustcloud SVG logo
        └── components/
            ├── Topbar.svelte     # Brand, New menu, Search icon button, Avatar menu
            ├── Sidebar.svelte    # Navigation + Trash + Storage quota bar
            ├── FileList.svelte   # Flat list view (batched, inline rename, lazy thumbs, Shared column)
            ├── FileGrid.svelte   # Folder pills + file cards (lazy previews, inline rename)
            ├── FileTypeIcon.svelte # Shared file/folder icon mapper (follows --accent)
            ├── Inspector.svelte  # Right properties panel (stem-only rename, multi-select summary)
            ├── SearchDialog.svelte # Ctrl+K search modal with keyboard navigation
            ├── ShareModal.svelte # Two-tab sharing modal (Public link | People + sharees autocomplete)
            ├── DetailsModal.svelte # Popup for Tags, Shares, Activity (from context menu)
            ├── SettingsModal.svelte # Linear-style Settings (General, Appearance, Files, About)
            ├── Lightbox.svelte   # Fullscreen image slideshow with preload
            ├── ContextMenu.svelte # Right-click menu (Select, Fav, Open, Download, Rename, Move, Share, Details, Delete)
            └── Toasts.svelte     # Notifications with optional Undo action
```

### How Serving Works
- `src/web.rs` embeds `web/dist/index.html` using `include_str!("../web/dist/index.html")` at compile time.
- `/assets/{file}` reads from the relative path `web/dist/assets/{file}` based on the server's **working directory** — always start `rustcloud` from `fake-server-rs/`.
- After any frontend change, you **must** rebuild `web/` and recompile/restart `rustcloud` in `--release` mode.

## 2. Build, Test & Run Commands

Always run **from the appropriate directory**:

```powershell
# 1. Run Rust unit tests (run before every build)
cd c:\projects\nextcloud\fake-server-rs
cargo test --bin rustcloud

# 2. Build frontend (Windows PowerShell: use npm.cmd)
cd c:\projects\nextcloud\fake-server-rs\web
npm.cmd run build

# 3. Rebuild and run Rust server in release mode (CRITICAL: debug PBKDF2 is ~30x slower)
cd c:\projects\nextcloud\fake-server-rs
Stop-Process -Name rustcloud -ErrorAction SilentlyContinue
cargo run --release
```

Server listens on `http://0.0.0.0:8080`.

## 3. Backend APIs Used by the Web UI

| Feature | Endpoint | Notes |
|---|---|---|
| List / Upload / Rename / Delete | `/remote.php/dav/files/{user}/...` | Standard WebDAV (`PROPFIND`, `PUT`, `MKCOL`, `MOVE`, `DELETE`, `PROPPATCH`) |
| Thumbnails | `/index.php/core/preview?fileId=...&x=256&y=256` | Fetched with `Authorization` header as `blob:` URLs (never bare `<img src>`) |
| Search | `/ocs/v2.php/search/providers/files/search?term=...&format=json` | OCS v2 |
| Shares (others / me) | `/ocs/v2.php/apps/files_sharing/api/v1/shares` | Add `?shared_with_me=true` for incoming shares |
| User autocomplete | `/ocs/v2.php/apps/files_sharing/api/v1/sharees?format=json&itemType=file&search=...` | Real user search |
| Activity | `/ocs/v2.php/apps/activity/api/v2/activity` | Supports `?object_id={fileId}` |
| Trash | `/remote.php/dav/trashbin/{user}/trash/` | `DELETE` empties trash permanently |
| Live updates | `ws(s)://{host}/ws` | Sends `username` then `password` lines; auto-reconnects; offline overlay after 5s |
| Recent files | `GET /api/recent?limit=50` | Walks user's root, skips `.` dirs |
| Multi-file / folder ZIP | `POST /api/download/zip` | Body: `{ "paths": ["dir", "file.txt"] }`, returns `application/zip` |
| Server-side Tags | `GET / POST / DELETE /api/tags` | SQLite `file_tags` table |

## 4. Core Design & Code Principles

1. **Language:** All UI text, code comments, docs, and git commits must be in **English**.
2. **Icons over emojis:** Always use `lucide-svelte`. Keep folder strokes thin (`strokeWidth={1.15}`) and colored with `text-[var(--accent)]`. Reuse `FileTypeIcon.svelte` everywhere.
3. **Design tokens only:** Use CSS variables from `src/lib/skins.css` (`--bg-app`, `--bg-surface`, `--bg-hover`, `--bg-active`, `--bg-selected`, `--accent`, `--accent-soft`, `--text-primary`, `--text-secondary`, `--text-tertiary`, `--border-color`). Never hardcode blue accents.
   - Accent selectors use `html[data-skin][data-accent="..."]` to override `[data-skin]` defaults.
   - Use `.rc-menu-item` for consistent menu hover highlights and `.rc-bar-btn` for floating action bar buttons.
4. **Zero layout shift:** Inline rename inputs in `FileList`, `FileGrid`, and `Inspector` must match their label height/line-height exactly (`shadow-[inset_0_0_0_1px_var(--accent)]`, square `rounded-none`).
5. **Unified views:** `All files`, `Recent`, `Favorites`, `Shared with others`, `Shared with me`, `Tags › #tag`, and `Search results` all render through the same `FileList` / `FileGrid` components.
6. **Keyboard & Selection rules:**
   - Track selection anchor by **path** (`lastCheckedPath`), never by numeric index (so sorting/filtering never breaks `Shift+click`).
   - Use `e.code` for shortcuts (`KeyK`, `KeyA`, `KeyX`, `KeyV`) so they work across keyboard layouts.
   - Guard global shortcuts whenever any modal (`searchOpen`, `settingsOpen`, `shareModalOpen`, `detailsModalOpen`, `contextMenu.item`) or input is active.
   - Marquee (rubber-band) selection is **mouse-only** (`e.pointerType === 'mouse'`).
7. **Consistent formatting:**
   - Dates: ISO `YYYY-MM-DD` via `formatDate()`.
   - Sizes: no bytes (`0 KB` minimum, `>= 1000` rollover) via `formatBytes()` / `formatSizeParts()`.
8. **Destructive actions:** Prefer immediate soft-remove + `Undo` toast over native `confirm()` (only permanent actions like `Empty trash` prompt for confirmation).
9. **Mobile-first modals:** Keep dialogs `max-h-[90vh]` with inner scroll and stack sidebars into horizontal tab bars below `sm:`.

## 5. Known Gotchas & Pitfalls

- **`node_modules/`:** Ignored in `.gitignore`; do not commit.
- **`<img>` auth:** Browser `<img>` tags do not send `Authorization: Basic`, so always fetch previews via `fetchPreviewBlob()` with an in-memory cache and in-flight deduplication.
- **Svelte 5:** Use `$state`, `$derived`, `$effect`. Never place `{@const}` directly inside a plain `<div>` — compute derived values in `<script>`.
- **Verification:** Always run `cargo test --bin rustcloud` and `npm.cmd run build` before restarting. Never leave stray `rustcloud.exe` processes running from another working directory.
