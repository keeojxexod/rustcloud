//! Индекс хранилища в SQLite: рекурсивные размеры папок, события ФС, etag папок.
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;


use crate::state::AppState;
use crate::util::*;
pub(crate) fn quota(state: &AppState, user: &str) -> (u64, u64) {
    let user_root = state.user_root(user);
    let used = folder_size(state, &user_root);
    let free = fs2::available_space(&state.user_root(user)).unwrap_or(0);
    (used, free)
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

/// Парсит "Range: bytes=a-b" | "bytes=a-" | "bytes=-N" с учётом размера файла

/// -> Some((start, end включительно)) или None (включая невалидные диапазоны).

/// Открыть/создать индекс и синхронизировать его с диском.
pub(crate) fn db_init(state: &AppState) {
    let db_path = state.data_dir.join("index.db");
    let conn = open_with_defaults(rusqlite::Connection::open(&db_path)
        .unwrap_or_else(|e| panic!("index: не удалось открыть {}: {e}", db_path.display())));
    // Память под педж-кэш ограничена, не растёт с числом файлов.
    let _ = conn.pragma_update(None, "cache_size", -8192); // 8 МБ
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
             deleted_at INTEGER NOT NULL);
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
    // Полный обход — только при старте. Дерево сканируем в несколько потоков
    // (по верхнеуровневым веткам каждого корня), агрегаты считаем одним
    // обходом снизу вверх. Пока идёт перестройка, клиенты ждут на мьютексе БД.
    let t0 = std::time::Instant::now();
    let mut files: Vec<(String, u64, i64)> = Vec::new();
    let mut dirs: Vec<(String, u64, i64, i64)> = Vec::new();
    {
        // Верхнеуровневые записи каждого корня: каждую папку сканируем
        // в своём потоке, файлы верхнего уровня — в главном потоке.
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
                            // Строка и для самой ветки (верхнеуровневой папки).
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
        // Корень каждого хранилища: агрегат = все файлы поддерева (files уже
        // содержит всё), плюс mtime самих папок и корня.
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
    let _ = conn.execute("COMMIT", []);
    eprintln!("index: перестройка завершена за {}мс", t0.elapsed().as_millis());
    *state.db.lock().unwrap() = conn;
    // Пул читателей: читающие запросы (PROPFIND/favorite/fileid) идут через
    // отдельные соединения и в WAL-режиме не ждут мьютекс писателя.
    let readers = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).min(8);
    let mut pool = state.db_read.lock().unwrap();
    pool.clear();
    for _ in 0..readers {
        if let Ok(c) = rusqlite::Connection::open(&db_path) {
            pool.push(open_with_defaults(c));
        }
    }
}

/// Выполнить читающий запрос через пул read-only соединений (WAL):
/// читатели не блокируют друг друга и не ждут мьютекс писателя.
/// Если пул пуст (до db_init или все заняты) — открывается временное
/// соединение, которое после запроса закрывается.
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
                // Файла БД ещё нет (ранний старт) — общий соединением под мьютексом.
                Err(_) => {
                    let conn = state.db.lock().unwrap();
                    f(&conn)
                }
            }
        }
    }
}

/// Общие прагмы для свежеоткрытого соединения (WAL + busy_timeout).
pub(crate) fn open_with_defaults(conn: rusqlite::Connection) -> rusqlite::Connection {
    let _ = conn.pragma_update(None, "journal_mode", "WAL");
    // Ждём блокировку вместо мгновенного SQLITE_BUSY (параллельные записи
    // из watcher/activity/threads по отдельным соединениям).
    let _ = conn.busy_timeout(std::time::Duration::from_secs(5));
    conn
}

pub(crate) fn path_str(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

/// Локальное время для строк лога: "2026-12-11 09:41:23".

/// Рекурсивное поддерево, посчитанное одним обходом снизу вверх:
/// (список файлов, агрегаты каждой папки). O(n) вместо O(n·d) при
/// повторных dir_stats для каждой папки.
fn scan_subtree(
    dir: &Path,
    files: &mut Vec<(String, u64, i64)>,
    dirs: &mut Vec<(String, u64, i64, i64)>,
) -> (u64, u64, i64) {
    let mut size = 0u64;
    let mut nfiles = 0u64;
    // База — mtime самой папки (иначе etag всех пустых папок одинаков).
    let mut maxmtime = fs::metadata(dir)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    if let Ok(rd) = fs::read_dir(dir) {
        for e in rd.filter_map(|e| e.ok()) {
            let p = e.path();
            // Системные скрытые папки (.rc-*, .rustcloud) в индекс не попадают.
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

/// Все папки, включая корень.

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

/// Точечное применение события ФС к индексу.

pub(crate) fn apply_event(state: &AppState, event: &notify::Event) {
    use notify::EventKind;
    for path in &event.paths {
        match event.kind {
            EventKind::Remove(_) => db_remove_prefix(state, path),
            EventKind::Create(_) | EventKind::Modify(_) => {
                if path.is_dir() {
                    // Новая папка: регистрируем её и все файлы внутри.
                    let conn = state.db.lock().unwrap();
                    let (size, nfiles, maxmtime) = dir_stats(path);
                    let _ = conn.execute(
                        "INSERT OR REPLACE INTO dirs(path, size, nfiles, maxmtime) VALUES (?1, ?2, ?3, ?4)",
                        rusqlite::params![path_str(path), size as i64, nfiles as i64, maxmtime],
                    );
                    let mut files: Vec<(String, u64, i64)> = Vec::new();
                    let mut subdirs: Vec<(String, u64, i64, i64)> = Vec::new();
                    scan_subtree(path, &mut files, &mut subdirs);
                    for (p, size, mtime) in files {
                        upsert_file(&conn, &state.root_of(Path::new(&p)), &p, size, mtime);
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
    // Системные скрытые пути (.rc-*) не индексируем.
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
}

/// Вставить/обновить файл и поправить агрегаты всех папок-предков.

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

/// Удалить файл/папку (вместе с содержимым) из индекса.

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
    // Маппинг fileid удаляемых файлов больше не нужен.
    let _ = conn.execute("DELETE FROM fileids WHERE path LIKE ?1 ESCAPE '\\'", [&pattern]);
    adjust_dirs(&conn, &state.root_of(path), path, -removed, -nremoved, 0);
}

/// Обновить агрегаты (size, nfiles, maxmtime) всех папок-предков до корня хранилища.

pub(crate) fn adjust_dirs(
    conn: &rusqlite::Connection,
    root: &Path,
    file: &Path,
    size_delta: i64,
    count_delta: i64,
    mtime: i64,
) {
    // mtime > 0 — только продление etag-цепочки предков (MKCOL/MOVE), без size/count.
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

/// Рекурсивные агрегаты папки прямым обходом (используется при старте/промахе).

pub(crate) fn dir_stats(dir: &Path) -> (u64, u64, i64) {
    let mut size = 0u64;
    let mut nfiles = 0u64;
    // Базой берём mtime самой папки: иначе etag всех пустых папок
    // одинаковый (maxmtime=0) и не меняется никогда.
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

/// Размер папки: из индекса; при промахе — прямой обход (новая папка до события).

pub(crate) fn folder_size(state: &AppState, dir: &Path) -> u64 {
    dir_stats_cached(state, dir).0
}

/// Размер/число файлов/maxmtime папки: из кэша dirs, при промахе — обход ФС
/// БЕЗ удержания блокировки БД (иначе зависают все PROPFIND и push).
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
    let stats = dir_stats(dir);
    let conn = state.db.lock().unwrap();
    let _ = conn.execute(
        "INSERT OR REPLACE INTO dirs(path, size, nfiles, maxmtime) VALUES (?1, ?2, ?3, ?4)",
        rusqlite::params![ps, stats.0 as i64, stats.1 as i64, stats.2],
    );
    stats
}

/// Рекурсивный обход папки: (размер, число файлов, max mtime) — см. dir_stats ниже.

/// Etag папки, отражающий всё её поддерево: меняется при любом изменении

/// внутри, как у настоящего сервера ("пузырится" до корня).

pub(crate) fn folder_etag(state: &AppState, dir: &Path) -> String {
    // Кэш смотрим под блокировкой, но обход ФС при промахе — после её снятия.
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
        // Промах (папка ещё не в индексе): считаем прямым обходом.
        None => {
            let (s, n, m) = dir_stats(dir);
            etag_from_stats(s, n, m)
        }
    }
}

/// Nonce запуска сервера: с каждым рестартом все etag папок меняются, и

/// клиенты гарантированно делают полный рескан (лечит застрявшие журналы).

/// Полный снимок дерева (резерв для принудительной пересборки индекса).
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


/// Избранное файла/папки (oc:favorite): читаем из БД.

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

/// Установить/снять избранное.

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

/// При переименовании/перемещении — переносим признак избранного за файлом.

pub(crate) fn favorite_move(state: &AppState, from: &Path, to: &Path) {
    let conn = state.db.lock().unwrap();
    let _ = conn.execute(
        "UPDATE OR REPLACE favorites SET path = ?2 WHERE path = ?1",
        [path_str(from), path_str(to)],
    );
}

/// Стабильный fileid: берём из таблицы fileids, при отсутствии — вычисляем
/// хеш и запоминаем (переживает переименования через fileid_move).
pub(crate) fn fileid_get_or_create(state: &AppState, path: &Path, fallback: u64) -> u64 {
    let ps = path_str(path);
    let known = read_conn(state, |conn| {
        conn.query_row(
            "SELECT fid FROM fileids WHERE path = ?1",
            [&ps],
            |r| r.get::<_, i64>(0),
        )
        .ok()
    });
    if let Some(fid) = known {
        return fid as u64;
    }
    let conn = state.db.lock().unwrap();
    let _ = conn.execute(
        "INSERT OR REPLACE INTO fileids(path, fid) VALUES (?1, ?2)",
        rusqlite::params![ps, fallback as i64],
    );
    fallback
}

/// При MOVE файл сохраняет свой fileid (как у настоящего Nextcloud).
/// Для папки переносится маппинг всего поддерева.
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

/// При MOVE/переименовании папки переносим её строки в кэше dirs (поддерево).
pub(crate) fn dirs_move(state: &AppState, from: &Path, to: &Path) {
    let fs_ = path_str(from);
    let ts_ = path_str(to);
    let pattern = format!(
        "{}\\\\%",
        fs_.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")
    );
    let conn = state.db.lock().unwrap();
    let _ = conn.execute(
        "UPDATE OR REPLACE dirs SET path = ?2 WHERE path = ?1",
        rusqlite::params![fs_, ts_],
    );
    let _ = conn.execute(
        "UPDATE OR REPLACE dirs SET path = ?2 || substr(path, length(?1) + 1)
         WHERE path LIKE ?3 ESCAPE '\\'",
        rusqlite::params![fs_, ts_, pattern],
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{AppState, PushPayload};
    use std::collections::HashMap;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    /// Тестовое состояние: временный каталог с файловым index.db и пулом читателей.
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
        // Писатель долго держит мьютекс общей БД; читатель через пул обязан
        // уложиться в разумное время (это и лечит тормоза PROPFIND).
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
        // Многопользовательский сценарий: несколько читателей + писатель
        // одновременно; без зависаний и с согласованным результатом.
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
            // Писатель параллельно ставит избранное.
            s.spawn(|| {
                for i in 0..20 {
                    let p = root.join(format!("f{i}.txt"));
                    favorite_set(&state, &p, i % 2 == 0);
                }
            });
        });
        // После завершения писателя читатель видит все значения.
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
        // Параллельные читатели: пул опустошается, открываются временные
        // соединения, пул восстанавливается.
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
}
