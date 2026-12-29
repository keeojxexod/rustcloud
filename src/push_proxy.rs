//! Nextcloud Push Proxy client + device registration (`/ocs/v2.php/apps/notifications/api/v2/push`).
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::response::Response;
use base64::Engine;
use rand::rngs::OsRng;
use rsa::pkcs1v15::SigningKey;
use rsa::pkcs8::{DecodePrivateKey, DecodePublicKey, EncodePrivateKey, EncodePublicKey, LineEnding};
use rsa::signature::{RandomizedSigner, SignatureEncoding};
use rsa::{Oaep, RsaPrivateKey, RsaPublicKey};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::json;
use sha1::Sha1;
use sha2::{Digest, Sha512};

use crate::auth::{check_basic_auth, unauthorized};
use crate::ocs::{ocs_error, ocs_response};
use crate::state::AppState;

pub fn ensure_push_schema(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS push_user_keys (
            user_id TEXT PRIMARY KEY,
            private_pem TEXT NOT NULL,
            public_pem TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS push_devices (
            device_identifier TEXT PRIMARY KEY,
            user_id TEXT NOT NULL,
            device_public_key TEXT NOT NULL,
            push_token_hash TEXT NOT NULL,
            proxy_server TEXT NOT NULL,
            app_type TEXT NOT NULL DEFAULT 'talk',
            created_at INTEGER NOT NULL
        );",
    )
}

fn with_db<F, T>(state: &AppState, f: F) -> Result<T, String>
where
    F: FnOnce(&Connection) -> rusqlite::Result<T>,
{
    let conn = state.db.lock().map_err(|_| "DB lock poisoned".to_string())?;
    ensure_push_schema(&conn).map_err(|e| e.to_string())?;
    f(&conn).map_err(|e| e.to_string())
}

fn get_or_create_user_key(conn: &Connection, user: &str) -> rusqlite::Result<(String, String)> {
    if let Some(row) = conn
        .query_row(
            "SELECT private_pem, public_pem FROM push_user_keys WHERE user_id = ?1",
            params![user],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
        )
        .optional()?
    {
        return Ok(row);
    }
    let mut rng = OsRng;
    let priv_key = RsaPrivateKey::new(&mut rng, 2048).expect("RSA-2048 keygen");
    let pub_key = RsaPublicKey::from(&priv_key);
    let priv_pem = priv_key
        .to_pkcs8_pem(LineEnding::LF)
        .expect("PKCS8 PEM")
        .to_string();
    let pub_pem = pub_key
        .to_public_key_pem(LineEnding::LF)
        .expect("SPKI PEM");
    conn.execute(
        "INSERT INTO push_user_keys (user_id, private_pem, public_pem) VALUES (?1, ?2, ?3)",
        params![user, priv_pem, pub_pem],
    )?;
    Ok((priv_pem, pub_pem))
}

fn parse_form_or_json(headers: &HeaderMap, uri: &Uri, body: &[u8]) -> serde_json::Map<String, serde_json::Value> {
    let mut map = serde_json::Map::new();
    if let Some(q) = uri.query() {
        for (k, v) in decode_pairs(q) {
            map.insert(k, serde_json::Value::String(v));
        }
    }
    let ct = headers
        .get("Content-Type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if ct.contains("application/json") || body.first().is_some_and(|b| *b == b'{') {
        if let Ok(serde_json::Value::Object(obj)) = serde_json::from_slice(body) {
            for (k, v) in obj {
                map.insert(k, v);
            }
        }
    } else if !body.is_empty() {
        if let Ok(s) = std::str::from_utf8(body) {
            for (k, v) in decode_pairs(s) {
                map.insert(k, serde_json::Value::String(v));
            }
        }
    }
    map
}

fn decode_pairs(q: &str) -> Vec<(String, String)> {
    q.split('&')
        .filter(|p| !p.is_empty())
        .filter_map(|p| {
            let (k, v) = p.split_once('=')?;
            Some((pct_decode(k), pct_decode(v)))
        })
        .collect()
}

fn pct_decode(s: &str) -> String {
    let s = s.replace('+', " ");
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub async fn push_register(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
    body: Bytes,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    let params = parse_form_or_json(&headers, &uri, &body);
    let push_token_hash = params
        .get("pushTokenHash")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let device_pub_key = params
        .get("devicePublicKey")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let proxy_server = params
        .get("proxyServer")
        .and_then(|v| v.as_str())
        .unwrap_or("https://push-notifications.nextcloud.com")
        .trim_end_matches('/')
        .to_string();

    if push_token_hash.len() != 128 || !push_token_hash.chars().all(|c| c.is_ascii_hexdigit()) {
        return ocs_error("INVALID_PUSHTOKEN_HASH", StatusCode::BAD_REQUEST, &headers, &uri);
    }
    if RsaPublicKey::from_public_key_pem(&device_pub_key).is_err() {
        return ocs_error("INVALID_DEVICE_KEY", StatusCode::BAD_REQUEST, &headers, &uri);
    }
    if !proxy_server.starts_with("https://") && !proxy_server.starts_with("http://") {
        return ocs_error("INVALID_PROXY_SERVER", StatusCode::BAD_REQUEST, &headers, &uri);
    }

    let res = with_db(&state, |conn| {
        let (priv_pem, pub_pem) = get_or_create_user_key(conn, &user)?;
        let priv_key = RsaPrivateKey::from_pkcs8_pem(&priv_pem)
            .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        let raw_id = serde_json::json!([format!("{user}@rustcloud"), ts]).to_string();
        let signing_key = SigningKey::<Sha512>::new(priv_key);
        let mut rng = OsRng;
        let sig = signing_key.sign_with_rng(&mut rng, raw_id.as_bytes());
        let b64 = base64::engine::general_purpose::STANDARD;
        let sig_b64 = b64.encode(sig.to_bytes());
        let dev_hash = Sha512::digest(raw_id.as_bytes());
        let dev_id = b64.encode(dev_hash);

        conn.execute(
            "DELETE FROM push_devices WHERE user_id = ?1 AND push_token_hash = ?2",
            params![user, push_token_hash],
        )?;
        conn.execute(
            "INSERT INTO push_devices (device_identifier, user_id, device_public_key, push_token_hash, proxy_server, app_type, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, 'talk', ?6)",
            params![dev_id, user, device_pub_key, push_token_hash, proxy_server, ts as i64],
        )?;
        Ok(json!({
            "publicKey": pub_pem,
            "deviceIdentifier": dev_id,
            "signature": sig_b64
        }))
    });

    match res {
        Ok(v) => {
            let mut resp = ocs_response(v, &headers, &uri);
            *resp.status_mut() = StatusCode::CREATED;
            resp
        }
        Err(e) => ocs_error(&e, StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
    }
}

pub async fn push_delete(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    let _ = with_db(&state, |conn| {
        conn.execute("DELETE FROM push_devices WHERE user_id = ?1", params![user])?;
        Ok(())
    });
    ocs_response(json!([]), &headers, &uri)
}

fn shorten_subject(s: &str, max_bytes: usize) -> String {
    if s.len() <= max_bytes {
        return s.to_string();
    }
    let mut end = 0;
    for (idx, ch) in s.char_indices() {
        if idx + ch.len_utf8() > max_bytes.saturating_sub(3) {
            break;
        }
        end = idx + ch.len_utf8();
    }
    format!("{}...", &s[..end])
}

pub fn dispatch_talk_push(
    state: &AppState,
    users: &[String],
    nid: i64,
    room_token: &str,
    subject_text: &str,
) {
    let pairs: Vec<(String, i64)> = users.iter().map(|u| (u.clone(), nid)).collect();
    dispatch_talk_push_inner(state, &pairs, room_token, subject_text, "chat");
}

pub fn dispatch_talk_call_push(
    state: &AppState,
    user_nids: &[(String, i64)],
    room_token: &str,
    subject_text: &str,
) {
    dispatch_talk_push_inner(state, user_nids, room_token, subject_text, "call");
}

fn build_push_jobs(
    conn: &Connection,
    user_nids: &[(String, i64)],
    room_token: &str,
    subject_text: &str,
    notif_type: &str,
) -> rusqlite::Result<Vec<(String, String)>> {
    let mut jobs: Vec<(String, String)> = Vec::new();
    let wrapper_type = if notif_type == "call" { "voip" } else { "alert" };
    let b64 = base64::engine::general_purpose::STANDARD;
    for (u, nid) in user_nids {
        let Some((priv_pem, _)) = conn
            .query_row(
                "SELECT private_pem, public_pem FROM push_user_keys WHERE user_id = ?1",
                params![u],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
            )
            .optional()?
        else {
            continue;
        };
        let Ok(priv_key) = RsaPrivateKey::from_pkcs8_pem(&priv_pem) else {
            continue;
        };
        let signing_key = SigningKey::<Sha512>::new(priv_key);
        let mut stmt = conn.prepare(
            "SELECT device_identifier, device_public_key, push_token_hash, proxy_server
             FROM push_devices WHERE user_id = ?1",
        )?;
        let devs: Vec<(String, String, String, String)> = stmt
            .query_map(params![u], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
            .filter_map(Result::ok)
            .collect();
        for (dev_id, dev_pub_pem, tok_hash, proxy) in devs {
            let Ok(dev_pub) = RsaPublicKey::from_public_key_pem(&dev_pub_pem) else {
                continue;
            };
            let mut payload_obj = json!({
                "nid": nid,
                "app": "spreed",
                "subject": "",
                "type": notif_type,
                "id": room_token
            });
            let base_len = payload_obj.to_string().len();
            let budget = 195usize.saturating_sub(base_len);
            payload_obj["subject"] = json!(shorten_subject(subject_text, budget));
            let json_bytes = payload_obj.to_string().into_bytes();
            let mut rng = OsRng;
            let Ok(encrypted) = dev_pub.encrypt(&mut rng, Oaep::new::<Sha1>(), &json_bytes) else {
                continue;
            };
            let sig = signing_key.sign_with_rng(&mut rng, &encrypted);
            let wrapper = json!({
                "deviceIdentifier": dev_id,
                "pushTokenHash": tok_hash,
                "subject": b64.encode(&encrypted),
                "signature": b64.encode(sig.to_bytes()),
                "priority": "high",
                "type": wrapper_type
            })
            .to_string();
            jobs.push((format!("{proxy}/notifications"), wrapper));
        }
    }
    Ok(jobs)
}

fn dispatch_talk_push_inner(
    state: &AppState,
    user_nids: &[(String, i64)],
    room_token: &str,
    subject_text: &str,
    notif_type: &str,
) {
    if user_nids.is_empty() {
        return;
    }
    let jobs = with_db(state, |conn| {
        build_push_jobs(conn, user_nids, room_token, subject_text, notif_type)
    })
    .unwrap_or_default();

    if jobs.is_empty() {
        return;
    }

    tokio::spawn(async move {
        let Ok(client) = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(10))
            .build()
        else {
            return;
        };
        for (url, body_str) in jobs {
            match client
                .post(&url)
                .form(&[("notifications[]", body_str)])
                .send()
                .await
            {
                Ok(r) if !r.status().is_success() => {
                    let st = r.status();
                    let txt = r.text().await.unwrap_or_default();
                    eprintln!("PUSH PROXY ERR {url} -> {st}: {txt}");
                }
                Err(e) => {
                    eprintln!("PUSH PROXY REQ ERR {url}: {e}");
                }
                _ => {}
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};
    use tokio::sync::broadcast;

    #[tokio::test]
    async fn test_push_register_creates_key_and_signature() {
        let dir = std::env::temp_dir().join(format!("rc-push-{}", rand::random::<u64>()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut users = HashMap::new();
        users.insert("alice".into(), crate::users::hash_password("pw"));
        let state = AppState {
            data_dir: dir.clone(),
            public_base_url: None,
            port: 8080,
            max_versions: crate::config::DEFAULT_MAX_VERSIONS,
            uploads_root: dir.join("uploads"),
            users,
            user_roots: HashMap::new(),
            login_flow: Arc::new(Mutex::new(HashMap::new())),
            push_tx: broadcast::channel(8).0,
            db: Arc::new(Mutex::new(rusqlite::Connection::open_in_memory().unwrap())),
            db_read: Arc::new(Mutex::new(Vec::new())),
            locks: Arc::new(Mutex::new(HashMap::new())),
        };
        let mut rng = OsRng;
        let dev_priv = RsaPrivateKey::new(&mut rng, 2048).unwrap();
        let dev_pub_pem = RsaPublicKey::from(&dev_priv).to_public_key_pem(LineEnding::LF).unwrap();
        let token_hash = "a".repeat(128);
        let body = serde_json::json!({
            "pushTokenHash": token_hash,
            "devicePublicKey": dev_pub_pem,
            "proxyServer": "https://push-notifications.nextcloud.com"
        })
        .to_string();
        let mut h = HeaderMap::new();
        h.insert(axum::http::header::AUTHORIZATION, "Basic YWxpY2U6cHc=".parse().unwrap());
        h.insert(axum::http::header::CONTENT_TYPE, "application/json".parse().unwrap());

        let resp = push_register(
            State(state.clone()),
            h,
            Uri::from_static("/ocs/v2.php/apps/notifications/api/v2/push?format=json"),
            Bytes::from(body),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::CREATED);
        let b = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        let v: serde_json::Value = serde_json::from_slice(&b).unwrap();
        assert!(v["ocs"]["data"]["publicKey"].as_str().unwrap().contains("BEGIN PUBLIC KEY"));
        assert!(!v["ocs"]["data"]["deviceIdentifier"].as_str().unwrap().is_empty());
        assert!(!v["ocs"]["data"]["signature"].as_str().unwrap().is_empty());

        let conn = state.db.lock().unwrap();
        let jobs = build_push_jobs(&conn, &[("alice".into(), 77)], "room1", "anna started a call", "call").unwrap();
        assert_eq!(jobs.len(), 1);
        let wrapper: serde_json::Value = serde_json::from_str(&jobs[0].1).unwrap();
        assert_eq!(wrapper["type"], "voip");
        assert_eq!(wrapper["priority"], "high");
        let enc = base64::engine::general_purpose::STANDARD.decode(wrapper["subject"].as_str().unwrap()).unwrap();
        let dec = dev_priv.decrypt(Oaep::new::<Sha1>(), &enc).unwrap();
        let inner: serde_json::Value = serde_json::from_slice(&dec).unwrap();
        assert_eq!(inner["type"], "call");
        assert_eq!(inner["nid"], 77);
        assert_eq!(inner["app"], "spreed");

        let _ = std::fs::remove_dir_all(dir);
    }
}
