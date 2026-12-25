//! Users: stored in index.db (the users table), passwords — PBKDF2-HMAC-SHA256.
//! Hash format: pbkdf2$<iterations>$<salt_b64>$<hash_b64>.
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use pbkdf2::pbkdf2_hmac;
use sha2::Sha256;

const ITERATIONS: u32 = 100_000;

/// b64 encoder (standard alphabet with padding), without external crates.
fn b64_encode(data: &[u8]) -> String {
    const TBL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(TBL[(n >> 18) as usize & 63] as char);
        out.push(TBL[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { TBL[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { TBL[n as usize & 63] as char } else { '=' });
    }
    out
}

fn b64_decode(s: &str) -> Option<Vec<u8>> {
    fn val(c: u8) -> Option<u32> {
        match c {
            b'A'..=b'Z' => Some((c - b'A') as u32),
            b'a'..=b'z' => Some((c - b'a' + 26) as u32),
            b'0'..=b'9' => Some((c - b'0' + 52) as u32),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let s: Vec<u8> = s.bytes().filter(|&b| b != b'=').collect();
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    for chunk in s.chunks(4) {
        let mut n: u32 = 0;
        for (i, &c) in chunk.iter().enumerate() {
            n |= val(c)? << (18 - 6 * i);
        }
        out.push((n >> 16) as u8);
        if chunk.len() > 2 {
            out.push((n >> 8) as u8);
        }
        if chunk.len() > 3 {
            out.push(n as u8);
        }
    }
    Some(out)
}

pub(crate) fn hash_password(password: &str) -> String {
    let salt: [u8; 16] = rand::random();
    let mut out = [0u8; 32];
    pbkdf2_hmac::<Sha256>(password.as_bytes(), &salt, ITERATIONS, &mut out);
    format!("pbkdf2${ITERATIONS}${}${}", b64_encode(&salt), b64_encode(&out))
}

/// Constant-time comparison (the loop is not shortened on mismatch).
fn eq_ct(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut d = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        d |= x ^ y;
    }
    d == 0
}

pub(crate) fn verify_password(password: &str, stored: &str) -> bool {
    let Some(rest) = stored.strip_prefix("pbkdf2$") else { return false };
    let Some((iters, rest)) = rest.split_once('$') else { return false };
    let Ok(iters) = iters.parse::<u32>() else { return false };
    if !(1_000..=10_000_000).contains(&iters) {
        return false;
    }
    let Some((salt_b64, hash_b64)) = rest.split_once('$') else { return false };
    let (Some(salt), Some(expected)) = (b64_decode(salt_b64), b64_decode(hash_b64)) else {
        return false;
    };
    let mut out = vec![0u8; expected.len()];
    pbkdf2_hmac::<Sha256>(password.as_bytes(), &salt, iters, &mut out);
    eq_ct(&out, &expected)
}

pub(crate) fn validate_username(username: &str) -> Result<(), &'static str> {
    if !(3..=32).contains(&username.len()) {
        return Err("Username must be 3 to 32 characters long");
    }
    let mut chars = username.chars();
    if !chars.next().is_some_and(|c| c.is_ascii_alphanumeric()) {
        return Err("Username must start with a letter or digit");
    }
    if !username
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
    {
        return Err("Username may only contain letters, digits, '_', '-', '.'");
    }
    Ok(())
}

pub(crate) fn validate_password_strength(
    password: &str,
    username: Option<&str>,
) -> Result<(), &'static str> {
    if password.chars().count() < 8 {
        return Err("Password must be at least 8 characters long");
    }
    let has_letter = password.chars().any(|c| c.is_alphabetic());
    let has_num_or_sym = password
        .chars()
        .any(|c| c.is_ascii_digit() || (!c.is_alphanumeric() && !c.is_whitespace()));
    if !has_letter || !has_num_or_sym {
        return Err("Password must include at least one letter and one digit or symbol");
    }
    if let Some(u) = username {
        if !u.is_empty() && password.eq_ignore_ascii_case(u) {
            return Err("Password must not be the same as the username");
        }
    }
    Ok(())
}

pub(crate) fn ensure_users_schema(conn: &rusqlite::Connection) {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS users(
            username  TEXT PRIMARY KEY,
            pass_hash TEXT NOT NULL,
            folder    TEXT,
            quota_kb  INTEGER NOT NULL DEFAULT 0
        );
        CREATE TABLE IF NOT EXISTS invites(
            token      TEXT PRIMARY KEY,
            quota_kb   INTEGER NOT NULL DEFAULT 0,
            created_at INTEGER NOT NULL,
            used_by    TEXT
        );",
    )
    .expect("users: схема");
    let _ = conn.execute("ALTER TABLE users ADD COLUMN folder TEXT;", []);
    let _ = conn.execute(
        "ALTER TABLE users ADD COLUMN quota_kb INTEGER NOT NULL DEFAULT 0;",
        [],
    );
}

/// Open/create the users table and load the users into memory.
/// Returns (password hashes, individual root folders).
pub(crate) fn load_users(db_path: &Path) -> (HashMap<String, String>, HashMap<String, PathBuf>) {
    let conn = rusqlite::Connection::open(db_path)
        .unwrap_or_else(|e| panic!("users: не удалось открыть {}: {e}", db_path.display()));
    let _ = conn.pragma_update(None, "journal_mode", "WAL");
    ensure_users_schema(&conn);
    let mut users = HashMap::new();
    let mut roots = HashMap::new();
    let Ok(mut stmt) = conn.prepare("SELECT username, pass_hash, folder FROM users") else {
        return (users, roots);
    };
    if let Ok(rows) = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, Option<String>>(2)?,
        ))
    }) {
        for row in rows.flatten() {
            if let Some(f) = row.2.filter(|s| !s.trim().is_empty()) {
                roots.insert(row.0.clone(), PathBuf::from(f));
            }
            users.insert(row.0, row.1);
        }
    }
    (users, roots)
}

/// Save a single user (INSERT OR REPLACE); folder — the individual folder.
pub(crate) fn save_user(db_path: &Path, username: &str, pass_hash: &str, folder: Option<&Path>) {
    save_user_with_quota(db_path, username, pass_hash, folder, None);
}

/// Save a single user with explicit optional quota_kb (None preserves existing quota or defaults to 0).
pub(crate) fn save_user_with_quota(
    db_path: &Path,
    username: &str,
    pass_hash: &str,
    folder: Option<&Path>,
    quota_kb: Option<i64>,
) {
    let conn = crate::index::open_with_defaults(
        rusqlite::Connection::open(db_path).expect("users: открыть БД"),
    );
    ensure_users_schema(&conn);
    let q = match quota_kb {
        Some(v) => v,
        None => conn
            .query_row(
                "SELECT quota_kb FROM users WHERE username = ?1",
                [username],
                |r| r.get::<_, i64>(0),
            )
            .unwrap_or(0),
    };
    conn.execute(
        "INSERT OR REPLACE INTO users(username, pass_hash, folder, quota_kb) VALUES (?1, ?2, ?3, ?4)",
        rusqlite::params![username, pass_hash, folder.map(|p| p.display().to_string()), q],
    )
    .expect("users: запись пользователя");
}

pub(crate) fn create_invite(db_path: &Path, quota_kb: i64) -> String {
    let conn = crate::index::open_with_defaults(
        rusqlite::Connection::open(db_path).expect("users: открыть БД"),
    );
    ensure_users_schema(&conn);
    let token = format!("{:016x}{:016x}", rand::random::<u64>(), rand::random::<u64>());
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    conn.execute(
        "INSERT INTO invites(token, quota_kb, created_at, used_by) VALUES (?1, ?2, ?3, NULL)",
        rusqlite::params![token, quota_kb, now],
    )
    .expect("users: создание приглашения");
    token
}

/// Migrate users from config.json (plaintext password) into the DB when the table is empty.
pub(crate) fn migrate_config_users(db_path: &Path, config_users: &HashMap<String, String>) {
    if config_users.is_empty() {
        return;
    }
    let conn = crate::index::open_with_defaults(rusqlite::Connection::open(db_path).expect("users: открыть БД"));
    conn.execute_batch("CREATE TABLE IF NOT EXISTS users(
                           username  TEXT PRIMARY KEY,
                           pass_hash TEXT NOT NULL);")
        .expect("users: схема");
    let n: i64 = conn
        .query_row("SELECT COUNT(*) FROM users", [], |r| r.get(0))
        .unwrap_or(0);
    if n > 0 {
        return;
    }
    for (user, pass) in config_users {
        let hash = hash_password(pass);
        let _ = conn.execute(
            "INSERT OR REPLACE INTO users(username, pass_hash) VALUES (?1, ?2)",
            rusqlite::params![user, hash],
        );
    }
}
