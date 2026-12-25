//! SQLite storage index: recursive folder sizes, FS events, folder etags.
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;


use crate::state::AppState;
use crate::util::*;
/// Returns the user's configured quota in bytes (`None` if unlimited: 0 or -1).
pub(crate) fn user_quota_bytes(state: &AppState, user: &str) -> Option<u64> {
    let kb: i64 = {
        let db = state.db.lock().unwrap();
        db.query_row(
            "SELECT quota_kb FROM users WHERE username = ?1",
            [user],
            |r| r.get(0),
        )
        .unwrap_or_else(|_| crate::config::default_quota_kb())
    };
    if kb > 0 {
        Some((kb as u64).saturating_mul(1024))
    } else {
        None
    }
}

pub(crate) fn quota(state: &AppState, user: &str) -> (u64, u64) {
    let user_root = state.user_root(user);
    let used = folder_size(state, &user_root);
    let disk_free = fs2::available_space(&user_root).unwrap_or(0);
    let free = match user_quota_bytes(state, user) {
        Some(limit) => disk_free.min(limit.saturating_sub(used)),
        None => disk_free,
    };
    (used, free)
}

/// Check if adding `additional_bytes` (minus `replaced_bytes` if overwriting an existing file)
/// fits within `user`'s quota. Returns `Err((used, limit))` if exceeded.
pub(crate) fn quota_check_write(
    state: &AppState,
    user: &str,
    additional_bytes: u64,
    replaced_bytes: u64,
) -> Result<(), (u64, u64)> {
    let Some(limit) = user_quota_bytes(state, user) else {
        return Ok(());
    };
    let user_root = state.user_root(user);
    let used = folder_size(state, &user_root);
    let new_used = used.saturating_sub(replaced_bytes).saturating_add(additional_bytes);
    if new_used > limit {
        Err((used, limit))
    } else {
        Ok(())
    }
}

pub(crate) fn dir_size(path: &Path) -> u64 {
    let mut total = 0;
    if let Ok(rd) = fs::read_dir(path) {
        for e in rd.filter_map(|e| e.ok()) {
            let p = e.path();
            if p.is_dir() {
                total += dir_size(&p);
            } else if let Ok(md) = e.metadata() {
                total += md.len();
            }
        }
    }
    total
}

/// Parses "Range: bytes=a-b" | "bytes=a-" | "bytes=-N" given the file size

/// -> Some((start, end inclusive)) or None (including invalid ranges).

/// Open/create the index and synchronize it with disk.
pub(crate) fn db_init(state: &AppState) {
    let db_path = state.data_dir.join("index.db");
    let conn = open_with_defaults(rusqlite::Connection::open(&db_path)
        .unwrap_or_else(|e| panic!("index: не удалось открыть {}: {e}", db_path.display())));
    // Page-cache memory is bounded, does not grow with the number of files.
    let _ = conn.pragma_update(None, "cache_size", -8192); // 8 MB
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS files(
             path  TEXT PRIMARY KEY,
             size  INTEGER NOT NULL,
             mtime INTEGER NOT NULL);
         CREATE TABLE IF NOT EXISTS dirs(
             path      TEXT PRIMARY KEY,
             size      INTEGER NOT NULL,
             nfiles    INTEGER NOT NULL,
             maxmtime  INTEGER NOT NULL);
         CREATE TABLE IF NOT EXISTS favorites(
             path TEXT PRIMARY KEY,
             fav  INTEGER NOT NULL);
         CREATE TABLE IF NOT EXISTS trashbin(
             tpath      TEXT PRIMARY KEY,
             orig       TEXT NOT NULL,
             name       TEXT NOT NULL,
             deleted_at INTEGER NOT NULL,
             size       INTEGER NOT NULL DEFAULT 0);
         CREATE TABLE IF NOT EXISTS fileids(
             path TEXT PRIMARY KEY,
             fid  INTEGER NOT NULL);
         CREATE TABLE IF NOT EXISTS activity(
             id INTEGER PRIMARY KEY AUTOINCREMENT,
             user        TEXT NOT NULL,
             type        TEXT NOT NULL,
             subject     TEXT NOT NULL,
             object_name TEXT NOT NULL,
             object_path TEXT NOT NULL,
             object_id   INTEGER NOT NULL,
             ts          INTEGER NOT NULL);
         CREATE INDEX IF NOT EXISTS activity_user ON activity(user, id DESC);",
    )
    .expect("index: схема");
    ensure_trash_size_column(&conn);
    #[cfg(windows)]
    normalize_db_separators(&conn);
    // Full walk — only at startup. The tree is scanned in several threads
    // (one per top-level branch of each root); aggregates are computed in a
    // single bottom-up pass. While the rebuild is running, clients wait on
    // the DB mutex.
    let t0 = std::time::Instant::now();
    let mut files: Vec<(String, u64, i64)> = Vec::new();
    let mut dirs: Vec<(String, u64, i64, i64)> = Vec::new();
    {
        // Top-level entries of each root: each folder is scanned in its own
        // thread, top-level files are handled in the main thread.
        let mut branches: Vec<PathBuf> = Vec::new();
        for root in state.all_roots() {
            if let Ok(rd) = fs::read_dir(&root) {
                for e in rd.filter_map(|e| e.ok()) {
                    let p = e.path();
                    if p.file_name().map(|n| n.to_string_lossy().starts_with('.')).unwrap_or(false) {
                        continue;
                    }
                    if p.is_dir() {
                        branches.push(p);
                    } else if let Ok(md) = e.metadata() {
                        let m = md
                            .modified()
                            .ok()
                            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                            .map(|d| d.as_millis() as i64)
                            .unwrap_or(0);
                        files.push((path_str(&p), md.len(), m));
                    }
                }
            }
        }
        let results: Vec<(Vec<(String, u64, i64)>, Vec<(String, u64, i64, i64)>)> =
            std::thread::scope(|s| {
                let handles: Vec<_> = branches
                    .into_iter()
                    .map(|b| {
                        s.spawn(move || {
                            let mut f = Vec::new();
                            let mut d = Vec::new();
                            let totals = scan_subtree(&b, &mut f, &mut d);
                            // A row for the branch itself (top-level folder) too.
                            d.push((path_str(&b), totals.0, totals.1 as i64, totals.2));
                            (f, d)
                        })
                    })
                    .collect();
                handles.into_iter().map(|h| h.join().unwrap_or_default()).collect()
            });
        for (mut f, mut d) in results {
            files.append(&mut f);
            dirs.append(&mut d);
        }
    }
    eprintln!(
        "index: обход дерева {} файлов / {} папок за {}мс ({} потоков)",
        files.len(),
        dirs.len(),
        t0.elapsed().as_millis(),
        std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1)
    );
    let _ = conn.execute("DELETE FROM files", []);
    let _ = conn.execute("DELETE FROM dirs", []);
    let _ = conn.execute("BEGIN", []);
    {
        let mut stmt = conn
            .prepare("INSERT OR REPLACE INTO files(path, size, mtime) VALUES (?1, ?2, ?3)")
            .expect("index: prepare files");
        for (p, size, mtime) in &files {
            let _ = stmt.execute(rusqlite::params![p, size, mtime]);
        }
    }
    {
        let mut stmt = conn
            .prepare("INSERT OR REPLACE INTO dirs(path, size, nfiles, maxmtime) VALUES (?1, ?2, ?3, ?4)")
            .expect("index: prepare dirs");
        for (p, size, nfiles, maxmtime) in &dirs {
            let _ = stmt.execute(rusqlite::params![p, size, nfiles, maxmtime]);
        }
        // Root of each storage: aggregate = all files of the subtree (files
        // already contains everything), plus the mtimes of the folders and the root.
        for root in state.all_roots() {
            let rp = path_str(&root);
            let mut rsize = 0u64;
            let mut rn = 0u64;
            let mut rm = 0i64;
            for (p, size, mtime) in &files {
                if p.starts_with(&rp) {
                    rsize += size;
                    rn += 1;
                    rm = rm.max(*mtime);
                }
            }
            for (p, _s, _n, m) in &dirs {
                if p.starts_with(&rp) {
                    rm = rm.max(*m);
                }
            }
            let root_mtime = fs::metadata(&root)
                .ok()
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0);
            rm = rm.max(root_mtime);
            let _ = stmt.execute(rusqlite::params![rp, rsize as i64, rn as i64, rm]);
        }
    }
    // Startup is a write phase: persist stable ids for everything found on
    // disk. Existing ids are preserved; read requests never insert ids.
    {
        let mut stmt = conn
            .prepare("INSERT OR IGNORE INTO fileids(path, fid) VALUES (?1, ?2)")
            .expect("index: prepare fileids");
        for (p, _, _) in &files {
            let fs_path = Path::new(p);
            let fallback = file_id_fallback(fs_path, &state.root_of(fs_path));
            let _ = stmt.execute(rusqlite::params![p, fallback as i64]);
        }
        for (p, _, _, _) in &dirs {
            let fs_path = Path::new(p);
            let fallback = file_id_fallback(fs_path, &state.root_of(fs_path));
            let _ = stmt.execute(rusqlite::params![p, fallback as i64]);
        }
        for root in state.all_roots() {
            let fallback = file_id_fallback(&root, &state.root_of(&root));
            let _ = stmt.execute(rusqlite::params![path_str(&root), fallback as i64]);
        }
    }
    let _ = conn.execute("COMMIT", []);
    eprintln!("index: перестройка завершена за {}мс", t0.elapsed().as_millis());
    *state.db.lock().unwrap() = conn;
    // Reader pool: read queries (PROPFIND/favorite/fileid) go through
    // separate connections and, in WAL mode, do not wait for the writer mutex.
    let readers = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).min(8);
    let mut pool = state.db_read.lock().unwrap();
    pool.clear();
    for _ in 0..readers {
        if let Ok(c) = rusqlite::Connection::open(&db_path) {
            pool.push(open_with_defaults(c));
        }
    }
}

/// Run a read query through the pool of read-only connections (WAL):
/// readers do not block each other and do not wait for the writer mutex.
/// If the pool is empty (before db_init or all connections busy) — a temporary
/// connection is opened and closed after the query.
pub(crate) fn read_conn<T>(state: &AppState, f: impl FnOnce(&rusqlite::Connection) -> T) -> T {
    let popped = state.db_read.lock().unwrap().pop();
    match popped {
        Some(conn) => {
            let r = f(&conn);
            state.db_read.lock().unwrap().push(conn);
            r
        }
        None => {
            let db_path = state.data_dir.join("index.db");
            match rusqlite::Connection::open(&db_path) {
                Ok(c) => {
                    let c = open_with_defaults(c);
                    f(&c)
                }
                // The DB file does not exist yet (early startup) — shared connection under the mutex.
                Err(_) => {
                    let conn = state.db.lock().unwrap();
                    f(&conn)
                }
            }
        }
    }
}

/// Common pragmas for a freshly opened connection (WAL + busy_timeout).
pub(crate) fn open_with_defaults(conn: rusqlite::Connection) -> rusqlite::Connection {
    let _ = conn.pragma_update(None, "journal_mode", "WAL");
    // Wait for the lock instead of failing instantly with SQLITE_BUSY (parallel
    // writes from watcher/activity/threads over separate connections).
    let _ = conn.busy_timeout(std::time::Duration::from_secs(5));
    conn
}

pub(crate) fn path_str(p: &Path) -> String {
    let s = p.to_string_lossy().into_owned();
    // The index key must use one separator style. On Windows, paths built via
    // `root.join("a/b")` keep the forward slash while `read_dir` yields
    // backslashes; without normalization the same file gets two DB rows.
    #[cfg(windows)]
    let s = s.replace('/', "\\");
    s
}

/// Add the trash size column to databases created by older builds.
fn ensure_trash_size_column(conn: &rusqlite::Connection) {
    let has_size = conn
        .prepare("PRAGMA table_info(trashbin)")
        .and_then(|mut stmt| {
            let names = stmt
                .query_map([], |row| row.get::<_, String>(1))?
                .flatten()
                .collect::<Vec<_>>();
            Ok(names)
        })
        .map(|names| names.iter().any(|n| n == "size"))
        .unwrap_or(false);
    if !has_size {
        let _ = conn.execute(
            "ALTER TABLE trashbin ADD COLUMN size INTEGER NOT NULL DEFAULT 0",
            [],
        );
    }
}

/// One-time cleanup of index rows written with mixed separators (old Windows
/// builds). Merges duplicates instead of keeping both spellings of a path.
#[cfg(windows)]
fn normalize_db_separators(conn: &rusqlite::Connection) {
    for table in ["files", "dirs", "favorites", "fileids"] {
        let _ = conn.execute(
            &format!("UPDATE OR IGNORE {table} SET path = REPLACE(path, '/', '\\') WHERE path LIKE '%/%'"),
            [],
        );
        let _ = conn.execute(
            &format!(
                "DELETE FROM {table} WHERE path LIKE '%/%' AND EXISTS \
                 (SELECT 1 FROM {table} t2 WHERE t2.path = REPLACE({table}.path, '/', '\\'))"
            ),
            [],
        );
    }
    let _ = conn.execute("UPDATE OR IGNORE trashbin SET tpath = REPLACE(tpath, '/', '\\') WHERE tpath LIKE '%/%'", []);
    let _ = conn.execute(
        "DELETE FROM trashbin WHERE tpath LIKE '%/%' AND EXISTS \
         (SELECT 1 FROM trashbin t2 WHERE t2.tpath = REPLACE(trashbin.tpath, '/', '\\'))",
        [],
    );
    let _ = conn.execute("UPDATE trashbin SET orig = REPLACE(orig, '/', '\\') WHERE orig LIKE '%/%'", []);
}

/// Local time for log lines: "2026-12-11 09:41:23".

/// A subtree computed recursively in one bottom-up pass:
/// (list of files, aggregates of each folder). O(n) instead of O(n·d) for
/// repeated dir_stats for each folder.
fn scan_subtree(
    dir: &Path,
    files: &mut Vec<(String, u64, i64)>,
    dirs: &mut Vec<(String, u64, i64, i64)>,
) -> (u64, u64, i64) {
    let mut size = 0u64;
    let mut nfiles = 0u64;
    // Base is the folder's own mtime (otherwise all empty folders get the same etag).
    let mut maxmtime = fs::metadata(dir)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    if let Ok(rd) = fs::read_dir(dir) {
        for e in rd.filter_map(|e| e.ok()) {
            let p = e.path();
            // System hidden folders (.rc-*, .rustcloud) are not included in the index.
            if p.file_name().map(|n| n.to_string_lossy().starts_with('.')).unwrap_or(false) {
                continue;
            }
            let Ok(md) = e.metadata() else { continue };
            let m = md
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0);
            maxmtime = maxmtime.max(m);
            if md.is_dir() {
                let (s, n, m2) = scan_subtree(&p, files, dirs);
                size += s;
                nfiles += n;
                maxmtime = maxmtime.max(m2);
                dirs.push((path_str(&p), s, n as i64, m2));
            } else {
                size += md.len();
                nfiles += 1;
                files.push((path_str(&p), md.len(), m));
            }
        }
    }
    (size, nfiles, maxmtime)
}

/// All folders, including the root.

pub(crate) fn all_dirs(root: &Path) -> Vec<PathBuf> {
    let mut out = vec![root.to_path_buf()];
    let mut i = 0;
    while i < out.len() {
        if let Ok(rd) = fs::read_dir(&out[i]) {
            for e in rd.filter_map(|e| e.ok()) {
                if e.path().is_dir() {
                    out.push(e.path());
                }
            }
        }
        i += 1;
    }
    out
}

/// Update a directory's etag without rescanning its subtree. File events
/// update size/count through `upsert_file`; a missing row is the only case
/// that needs a full fallback scan.
fn touch_dir(state: &AppState, path: &Path) {
    let mtime = fs::metadata(path)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    let ps = path_str(path);
    let exists = {
        let conn = state.db.lock().unwrap();
        conn.query_row("SELECT 1 FROM dirs WHERE path = ?1", [&ps], |_| Ok(()))
            .is_ok()
    };
    if !exists {
        let (size, nfiles, maxmtime) = dir_stats(path);
        let conn = state.db.lock().unwrap();
        let _ = conn.execute(
            "INSERT OR REPLACE INTO dirs(path, size, nfiles, maxmtime) VALUES (?1, ?2, ?3, ?4)",
            rusqlite::params![ps, size as i64, nfiles as i64, maxmtime],
        );
        adjust_dirs(&conn, &state.root_of(path), path, 0, 0, maxmtime);
        return;
    }
    let conn = state.db.lock().unwrap();
    let _ = conn.execute(
        "UPDATE dirs SET maxmtime = MAX(maxmtime, ?1) WHERE path = ?2",
        rusqlite::params![mtime, ps],
    );
    adjust_dirs(&conn, &state.root_of(path), path, 0, 0, mtime);
}

/// Apply a single FS event to the index.

/// Matches the index rules: any path component starting with '.' is hidden
/// from the index. Filesystem watcher events for such paths must not write
/// index rows, although they may still produce client push events.
pub(crate) fn is_hidden_index_path(path: &Path) -> bool {
    path.components()
        .any(|c| c.as_os_str().to_string_lossy().starts_with('.'))
}

pub(crate) fn apply_event(state: &AppState, event: &notify::Event) {
    use notify::EventKind;
    for path in &event.paths {
        if is_hidden_index_path(path) {
            continue;
        }
        match event.kind {
            EventKind::Remove(_) => db_remove_prefix(state, path),
            EventKind::Create(_) | EventKind::Modify(_) => {
                if path.is_dir() {
                    if matches!(event.kind, EventKind::Modify(_)) {
                        touch_dir(state, path);
                        continue;
                    }
                    // New folder: register it and all files inside.
                    let conn = state.db.lock().unwrap();
                    let (size, nfiles, maxmtime) = dir_stats(path);
                    let _ = conn.execute(
                        "INSERT OR REPLACE INTO dirs(path, size, nfiles, maxmtime) VALUES (?1, ?2, ?3, ?4)",
                        rusqlite::params![path_str(path), size as i64, nfiles as i64, maxmtime],
                    );
                    let mut files: Vec<(String, u64, i64)> = Vec::new();
                    let mut subdirs: Vec<(String, u64, i64, i64)> = Vec::new();
                    scan_subtree(path, &mut files, &mut subdirs);
                    for (p, size, mtime) in &files {
                        upsert_file(&conn, &state.root_of(Path::new(p)), p, *size, *mtime);
                    }
                    // Persist ids on write events, never from read requests.
                    let mut id_paths = vec![path_str(path)];
                    id_paths.extend(files.iter().map(|(p, _, _)| p.clone()));
                    id_paths.extend(subdirs.iter().map(|(p, _, _, _)| p.clone()));
                    for p in id_paths {
                        let fs_path = Path::new(&p);
                        let fallback = file_id_fallback(fs_path, &state.root_of(fs_path));
                        fileid_ensure_conn(&conn, &p, fallback);
                    }
                } else {
                    update_file(state, path);
                }
            }
            _ => {}
        }
    }
}

pub(crate) fn update_file(state: &AppState, path: &Path) {
    // System hidden paths (.rc-*) are not indexed.
    if path.file_name().map(|n| n.to_string_lossy().starts_with('.')).unwrap_or(false) {
        return;
    }
    let md = match fs::metadata(path) {
        Ok(md) => md,
        Err(_) => return db_remove_prefix(state, path),
    };
    let mtime = md
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    let conn = state.db.lock().unwrap();
    upsert_file(&conn, &state.root_of(path), &path_str(path), md.len(), mtime);
    let fallback = file_id_fallback(path, &state.root_of(path));
    fileid_ensure_conn(&conn, &path_str(path), fallback);
}

/// Insert/update a file and fix the aggregates of all ancestor folders.

pub(crate) fn upsert_file(conn: &rusqlite::Connection, root: &Path, path: &str, size: u64, mtime: i64) {
    let (old_size, existed): (i64, bool) = conn
        .query_row("SELECT size FROM files WHERE path = ?1", [path], |r| r.get(0))
        .map(|s| (s, true))
        .unwrap_or((0, false));
    let _ = conn.execute(
        "INSERT OR REPLACE INTO files(path, size, mtime) VALUES (?1, ?2, ?3)",
        rusqlite::params![path, size as i64, mtime],
    );
    adjust_dirs(
        conn,
        root,
        Path::new(path),
        size as i64 - old_size,
        if existed { 0 } else { 1 },
        mtime,
    );
}

/// Remove a file/folder (with its contents) from the index.

pub(crate) fn db_remove_prefix(state: &AppState, path: &Path) {
    let prefix = path_str(path);
    let pattern = format!(
        "{}\\\\%",
        prefix.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")
    );
    let conn = state.db.lock().unwrap();
    let (removed, nremoved): (i64, i64) = conn
        .query_row(
            "SELECT COALESCE(SUM(size),0), COUNT(*) FROM files WHERE path LIKE ?1 ESCAPE '\\'",
            [&pattern],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap_or((0, 0));
    let _ = conn.execute("DELETE FROM files WHERE path LIKE ?1 ESCAPE '\\'", [&pattern]);
    let _ = conn.execute("DELETE FROM dirs WHERE path = ?1", [prefix]);
    // The fileid mapping of removed files is no longer needed.
    let _ = conn.execute("DELETE FROM fileids WHERE path LIKE ?1 ESCAPE '\\'", [&pattern]);
    adjust_dirs(&conn, &state.root_of(path), path, -removed, -nremoved, 0);
}

/// Update the aggregates (size, nfiles, maxmtime) of all ancestor folders up to the storage root.

pub(crate) fn adjust_dirs(
    conn: &rusqlite::Connection,
    root: &Path,
    file: &Path,
    size_delta: i64,
    count_delta: i64,
    mtime: i64,
) {
    // mtime > 0 — only extends the ancestors' etag chain (MKCOL/MOVE), without size/count.
    if size_delta == 0 && count_delta == 0 && mtime == 0 {
        return;
    }
    let mut d = file.parent().map(Path::to_path_buf);
    while let Some(dir) = d {
        let _ = conn.execute(
            "UPDATE dirs SET size = MAX(0, size + ?1),
                              nfiles = MAX(0, nfiles + ?2),
                              maxmtime = MAX(maxmtime + 1, ?3)
             WHERE path = ?4",
            rusqlite::params![size_delta, count_delta, mtime, path_str(&dir)],
        );
        if dir == root {
            break;
        }
        d = dir.parent().map(Path::to_path_buf);
    }
}

/// Recursive aggregates of a folder via a direct walk (used at startup/on cache miss).

pub(crate) fn dir_stats(dir: &Path) -> (u64, u64, i64) {
    let mut size = 0u64;
    let mut nfiles = 0u64;
    // The base is the folder's own mtime: otherwise all empty folders have
    // the same etag (maxmtime=0) and it never changes.
    let mut maxmtime = fs::metadata(dir)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    if let Ok(rd) = fs::read_dir(dir) {
        for e in rd.filter_map(|e| e.ok()) {
            let p = e.path();
            if p.is_dir() {
                let (s, n, m) = dir_stats(&p);
                size += s;
                nfiles += n;
                maxmtime = maxmtime.max(m);
            } else if let Ok(md) = e.metadata() {
                size += md.len();
                nfiles += 1;
                let m = md
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_millis() as i64)
                    .unwrap_or(0);
                maxmtime = maxmtime.max(m);
            }
        }
    }
    (size, nfiles, maxmtime)
}

/// Folder size: from the index; on miss — direct walk (a new folder before the event).

pub(crate) fn folder_size(state: &AppState, dir: &Path) -> u64 {
    dir_stats_cached(state, dir).0
}

/// Folder size/file count/maxmtime: from the dirs cache; on miss — a read-only
/// FS walk. Read requests must never write to the database; write paths maintain
/// the cache themselves.
pub(crate) fn dir_stats_cached(state: &AppState, dir: &Path) -> (u64, u64, i64) {
    let ps = path_str(dir);
    let cached: Option<(i64, i64, i64)> = read_conn(state, |conn| {
        conn.query_row(
            "SELECT size, nfiles, maxmtime FROM dirs WHERE path = ?1",
            [&ps],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .ok()
    });
    if let Some((s, n, m)) = cached {
        return (s.max(0) as u64, n.max(0) as u64, m);
    }
    dir_stats(dir)
}

/// Recursive folder walk: (size, file count, max mtime) — see dir_stats below.

/// Folder etag reflecting its entire subtree: changes on any change

/// inside, like a real server ("bubbles up" to the root).

pub(crate) fn folder_etag(state: &AppState, dir: &Path) -> String {
    // The cache is read under the lock, but the FS walk on a miss happens after releasing it.
    let row: Option<(i64, i64, i64)> = {
        let conn = state.db.lock().unwrap();
        conn.query_row(
            "SELECT size, nfiles, maxmtime FROM dirs WHERE path = ?1",
            [path_str(dir)],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .ok()
    };
    match row {
        Some((size, nfiles, maxmtime)) => {
            etag_from_stats(size.max(0) as u64, nfiles.max(0) as u64, maxmtime)
        }
        // Miss (the folder is not in the index yet): compute via a direct walk.
        None => {
            let (s, n, m) = dir_stats(dir);
            etag_from_stats(s, n, m)
        }
    }
}

/// Server-start nonce: with each restart all folder etags change, and

/// clients are guaranteed to do a full rescan (fixes stuck journals).

/// Full snapshot of the tree (backup for forced index rebuild).
#[allow(dead_code)]
pub(crate) fn collect_snapshot(dir: &Path, out: &mut std::collections::BTreeMap<PathBuf, (u64, i64)>) {
    if let Ok(rd) = fs::read_dir(dir) {
        for e in rd.filter_map(|e| e.ok()) {
            let p = e.path();
            if let Ok(md) = e.metadata() {
                let mtime = md
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_millis() as i64)
                    .unwrap_or(0);
                if md.is_dir() {
                    collect_snapshot(&p, out);
                } else {
                    out.insert(p, (md.len(), mtime));
                }
            }
        }
    }
}


/// File/folder favorite flag (oc:favorite): read from the DB.

pub(crate) fn favorite_get(state: &AppState, path: &Path) -> bool {
    read_conn(state, |conn| {
        conn.query_row(
            "SELECT fav FROM favorites WHERE path = ?1",
            [path_str(path)],
            |r| r.get::<_, i64>(0),
        )
        .map(|v| v != 0)
        .unwrap_or(false)
    })
}

/// Set/clear the favorite flag.

pub(crate) fn favorite_set(state: &AppState, path: &Path, fav: bool) {
    let conn = state.db.lock().unwrap();
    if fav {
        let _ = conn.execute(
            "INSERT OR REPLACE INTO favorites(path, fav) VALUES (?1, 1)",
            [path_str(path)],
        );
    } else {
        let _ = conn.execute("DELETE FROM favorites WHERE path = ?1", [path_str(path)]);
    }
}

/// On rename/move — move the favorite flag along with the file.

pub(crate) fn favorite_move(state: &AppState, from: &Path, to: &Path) {
    let fs = path_str(from);
    let ts = path_str(to);
    let escaped = fs.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_");
    let pattern_bs = format!("{escaped}\\\\%");
    let pattern_fs = format!("{escaped}/%");
    let conn = state.db.lock().unwrap();
    let _ = conn.execute(
        "UPDATE OR REPLACE favorites SET path = ?2 WHERE path = ?1",
        rusqlite::params![fs, ts],
    );
    let _ = conn.execute(
        "UPDATE OR REPLACE favorites SET path = ?2 || substr(path, length(?1) + 1)
         WHERE path LIKE ?3 ESCAPE '\\' OR path LIKE ?4 ESCAPE '\\'",
        rusqlite::params![fs, ts, pattern_bs, pattern_fs],
    );
}

/// Read a stable fileid without writing. Missing ids fall back to the stable
/// path hash in `util::file_id_of`; write paths call `fileid_ensure` to persist
/// them for rename stability.
pub(crate) fn fileid_get(state: &AppState, path: &Path) -> Option<u64> {
    let ps = path_str(path);
    read_conn(state, |conn| {
        conn.query_row(
            "SELECT fid FROM fileids WHERE path = ?1",
            [&ps],
            |r| r.get::<_, i64>(0),
        )
        .ok()
    })
    .map(|fid| fid as u64)
}

fn fileid_ensure_conn(conn: &rusqlite::Connection, ps: &str, fallback: u64) {
    let known = conn
        .query_row("SELECT fid FROM fileids WHERE path = ?1", [ps], |r| {
            r.get::<_, i64>(0)
        })
        .ok();
    if known.is_none() {
        let _ = conn.execute(
            "INSERT OR REPLACE INTO fileids(path, fid) VALUES (?1, ?2)",
            rusqlite::params![ps, fallback as i64],
        );
    }
}

/// Stable fileid: taken from the fileids table; if absent — a hash is
/// computed and remembered (survives renames via fileid_move).
pub(crate) fn fileid_get_or_create(state: &AppState, path: &Path, fallback: u64) -> u64 {
    if let Some(fid) = fileid_get(state, path) {
        return fid;
    }
    let ps = path_str(path);
    let conn = state.db.lock().unwrap();
    fileid_ensure_conn(&conn, &ps, fallback);
    fallback
}

/// On MOVE a file keeps its fileid (like real Nextcloud).
/// For a folder the mapping of the whole subtree is moved.
pub(crate) fn fileid_move(state: &AppState, from: &Path, to: &Path) {
    let fs = path_str(from);
    let ts = path_str(to);
    let pattern = format!(
        "{}\\\\%",
        fs.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")
    );
    let conn = state.db.lock().unwrap();
    let _ = conn.execute(
        "UPDATE OR REPLACE fileids SET path = ?2 WHERE path = ?1",
        rusqlite::params![fs, ts],
    );
    let _ = conn.execute(
        "UPDATE OR REPLACE fileids SET path = ?2 || substr(path, length(?1) + 1)
         WHERE path LIKE ?3 ESCAPE '\\'",
        rusqlite::params![fs, ts, pattern],
    );
}

/// On MOVE/rename of a file or folder, move its rows in both `dirs` and `files` caches.
pub(crate) fn dirs_move(state: &AppState, from: &Path, to: &Path) {
    let fs_ = path_str(from);
    let ts_ = path_str(to);
    let escaped = fs_.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_");
    let pattern_bs = format!("{escaped}\\\\%");
    let pattern_fs = format!("{escaped}/%");
    let conn = state.db.lock().unwrap();
    let _ = conn.execute(
        "UPDATE OR REPLACE dirs SET path = ?2 WHERE path = ?1",
        rusqlite::params![fs_, ts_],
    );
    let _ = conn.execute(
        "UPDATE OR REPLACE dirs SET path = ?2 || substr(path, length(?1) + 1)
         WHERE path LIKE ?3 ESCAPE '\\' OR path LIKE ?4 ESCAPE '\\'",
        rusqlite::params![fs_, ts_, pattern_bs, pattern_fs],
    );
    let _ = conn.execute(
        "UPDATE OR REPLACE files SET path = ?2 WHERE path = ?1",
        rusqlite::params![fs_, ts_],
    );
    let _ = conn.execute(
        "UPDATE OR REPLACE files SET path = ?2 || substr(path, length(?1) + 1)
         WHERE path LIKE ?3 ESCAPE '\\' OR path LIKE ?4 ESCAPE '\\'",
        rusqlite::params![fs_, ts_, pattern_bs, pattern_fs],
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{AppState, PushPayload};
    use std::collections::HashMap;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    /// Test state: a temporary directory with a file-backed index.db and a reader pool.
    fn test_state(tag: &str) -> (AppState, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!(
            "rustcloud-test-{}-{}",
            tag,
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let root = dir.join("demo");
        fs::create_dir_all(&root).unwrap();
        let mut user_roots = HashMap::new();
        user_roots.insert("test".to_string(), root);
        let state = AppState {
            data_dir: dir.clone(),
            public_base_url: None,
            port: 8080,
            max_versions: crate::config::DEFAULT_MAX_VERSIONS,
            uploads_root: dir.join("uploads"),
            users: HashMap::new(),
            user_roots,
            login_flow: Arc::new(std::sync::Mutex::new(HashMap::new())),
            push_tx: tokio::sync::broadcast::channel::<Arc<PushPayload>>(16).0,
            db: Arc::new(std::sync::Mutex::new(
                rusqlite::Connection::open_in_memory().unwrap(),
            )),
            db_read: Arc::new(std::sync::Mutex::new(Vec::new())),
            locks: Arc::new(std::sync::Mutex::new(std::collections::HashMap::new())),
        };
        (state, dir)
    }

    #[test]
    fn read_conn_sees_committed_writes() {
        let (state, dir) = test_state("rw");
        db_init(&state);
        let p = state.user_root("test").join("a.txt");
        fs::write(&p, "x").unwrap();
        assert!(!favorite_get(&state, &p));
        favorite_set(&state, &p, true);
        assert!(favorite_get(&state, &p), "читатель должен видеть коммит писателя");
        favorite_set(&state, &p, false);
        assert!(!favorite_get(&state, &p));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn favorite_move_preserves_nested_favorites() {
        let (state, dir) = test_state("favorite-move");
        db_init(&state);
        let root = state.user_root("test");
        let from = root.join("old-folder");
        let to = root.join("new-folder");
        let child = from.join("nested.txt");
        fs::create_dir_all(&from).unwrap();
        fs::write(&child, "data").unwrap();
        favorite_set(&state, &from, true);
        favorite_set(&state, &child, true);

        favorite_move(&state, &from, &to);

        assert!(favorite_get(&state, &to));
        assert!(favorite_get(&state, &to.join("nested.txt")));
        assert!(!favorite_get(&state, &child));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn fileid_stable_across_read_conn() {
        let (state, dir) = test_state("fid");
        db_init(&state);
        let p = state.user_root("test").join("b.txt");
        fs::write(&p, "y").unwrap();
        let id1 = fileid_get_or_create(&state, &p, 12345);
        let id2 = file_id_of(&state, &p);
        assert_eq!(id1, 12345);
        assert_eq!(id2, 12345, "повторное чтение (через пул) — тот же id");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn readers_do_not_block_on_writer() {
        // The writer holds the shared DB mutex for a long time; the reader via
        // the pool must finish within a reasonable time (this is what fixes
        // slow PROPFINDs).
        let (state, dir) = test_state("noblk");
        db_init(&state);
        let p = state.user_root("test").join("c.txt");
        fs::write(&p, "z").unwrap();
        let wstate = state.db.clone();
        let writer = std::thread::spawn(move || {
            let _guard = wstate.lock().unwrap();
            std::thread::sleep(Duration::from_millis(400));
        });
        std::thread::sleep(Duration::from_millis(50));
        let t0 = Instant::now();
        let fav = favorite_get(&state, &p);
        assert!(t0.elapsed() < Duration::from_millis(200), "читатель ждал мьютекс писателя: {:?}", t0.elapsed());
        assert!(!fav);
        writer.join().unwrap();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn concurrent_readers_and_writer() {
        // Multi-user scenario: several readers + a writer at the same time;
        // no hangs and a consistent result.
        let (state, dir) = test_state("conc");
        db_init(&state);
        let root = state.user_root("test");
        for i in 0..20 {
            let p = root.join(format!("f{i}.txt"));
            fs::write(&p, "data").unwrap();
            fileid_get_or_create(&state, &p, i as u64 + 1);
        }
        let mut results: Vec<std::sync::mpsc::Receiver<()>> = Vec::new();
        std::thread::scope(|s| {
            for _ in 0..4 {
                s.spawn(|| {
                    for i in 0..20 {
                        let p = root.join(format!("f{i}.txt"));
                        assert_eq!(file_id_of(&state, &p), i as u64 + 1);
                        let _ = favorite_get(&state, &p);
                        let _ = dir_stats_cached(&state, &root);
                    }
                });
            }
            // The writer sets favorites in parallel.
            s.spawn(|| {
                for i in 0..20 {
                    let p = root.join(format!("f{i}.txt"));
                    favorite_set(&state, &p, i % 2 == 0);
                }
            });
        });
        // After the writer finishes, the reader sees all values.
        for i in 0..20 {
            let p = root.join(format!("f{i}.txt"));
            assert_eq!(favorite_get(&state, &p), i % 2 == 0);
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn pool_refills_and_is_bounded() {
        let (state, dir) = test_state("pool");
        db_init(&state);
        let pool_len = state.db_read.lock().unwrap().len();
        assert!(pool_len >= 1, "db_init должен наполнить пул читателей");
        // Parallel readers: the pool is drained, temporary connections are
        // opened, the pool is restored.
        std::thread::scope(|s| {
            for _ in 0..(pool_len * 3) {
                s.spawn(|| {
                    let r = read_conn(&state, |c| {
                        c.query_row("SELECT COUNT(*) FROM dirs", [], |r| r.get::<_, i64>(0))
                    });
                    assert!(r.unwrap_or(-1) >= 0);
                });
            }
        });
        assert_eq!(state.db_read.lock().unwrap().len(), pool_len);
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(windows)]
    #[test]
    fn path_str_uses_backslashes() {
        assert_eq!(
            super::path_str(Path::new("C:\\root/docs/file.txt")),
            "C:\\root\\docs\\file.txt"
        );
    }

    #[cfg(windows)]
    #[test]
    fn normalize_db_separators_merges_duplicates() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE files(path TEXT PRIMARY KEY, size INTEGER NOT NULL, mtime INTEGER NOT NULL);
             CREATE TABLE dirs(path TEXT PRIMARY KEY, size INTEGER NOT NULL, nfiles INTEGER NOT NULL, maxmtime INTEGER NOT NULL);
             CREATE TABLE favorites(path TEXT PRIMARY KEY, fav INTEGER NOT NULL);
             CREATE TABLE fileids(path TEXT PRIMARY KEY, fid INTEGER NOT NULL);
             CREATE TABLE trashbin(tpath TEXT PRIMARY KEY, orig TEXT NOT NULL, name TEXT NOT NULL, deleted_at INTEGER NOT NULL);",
        )
        .unwrap();
        conn.execute("INSERT INTO files VALUES('C:\\root/docs/a.txt', 1, 1)", []).unwrap();
        conn.execute("INSERT INTO files VALUES('C:\\root\\docs\\a.txt', 2, 2)", []).unwrap();
        conn.execute("INSERT INTO files VALUES('C:\\root/b.txt', 1, 1)", []).unwrap();
        conn.execute(
            "INSERT INTO trashbin VALUES('C:\\root/.trash/a.d1', 'C:\\root/docs/a.txt', 'a', 1)",
            [],
        )
        .unwrap();

        super::normalize_db_separators(&conn);

        let mut stmt = conn.prepare("SELECT path FROM files ORDER BY path").unwrap();
        let paths: Vec<String> = stmt
            .query_map([], |r| r.get(0))
            .unwrap()
            .flatten()
            .collect();
        assert_eq!(
            paths,
            vec!["C:\\root\\b.txt".to_string(), "C:\\root\\docs\\a.txt".to_string()]
        );
        let (tpath, orig): (String, String) = conn
            .query_row("SELECT tpath, orig FROM trashbin", [], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap();
        assert_eq!(tpath, "C:\\root\\.trash\\a.d1");
        assert_eq!(orig, "C:\\root\\docs\\a.txt");
    }

    #[test]
    fn read_helpers_do_not_write_index() {
        let (state, dir) = test_state("readonly");
        db_init(&state);
        let root = state.user_root("test");
        let sub = root.join("newdir");
        std::fs::create_dir_all(&sub).unwrap();
        let file = sub.join("a.txt");
        std::fs::write(&file, b"abc").unwrap();

        let count = |table: &str| -> i64 {
            state
                .db
                .lock()
                .unwrap()
                .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
                .unwrap()
        };
        let dirs_before = count("dirs");
        let fids_before = count("fileids");

        let stats = dir_stats_cached(&state, &sub);
        assert_eq!(stats.0, 3);
        let _fid = crate::util::file_id_of(&state, &file);

        assert_eq!(count("dirs"), dirs_before, "read stats wrote dirs");
        assert_eq!(count("fileids"), fids_before, "read file id wrote fileids");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn hidden_index_paths_are_ignored() {
        assert!(is_hidden_index_path(Path::new("C:\\root\\.rustcloud\\trashbin\\a.d1")));
        assert!(is_hidden_index_path(Path::new("C:\\root\\.rustcloud\\versions\\a.txt.v1")));
        assert!(is_hidden_index_path(Path::new("C:\\root\\.hidden\\a.txt")));
        assert!(!is_hidden_index_path(Path::new("C:\\root\\docs\\a.txt")));
    }
}
