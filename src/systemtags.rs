//! WebDAV SystemTags & SystemTags-Relations (per-user tags mapped over SQLite `user_tags` + `file_tags`).
use std::path::PathBuf;

use axum::body::Bytes;
use axum::extract::{Path as AxumPath, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;

use crate::auth::check_basic_auth;
use crate::dav::{DAV_BASE, SharedCtx, entries_multistatus_xml, multistatus_wrap};
use crate::state::AppState;
use crate::util::xml_escape;

#[derive(Clone, Debug)]
pub(crate) struct UserTag {
    pub id: i64,
    pub name: String,
    pub color: String,
    pub files_assigned: i64,
    pub reference_fileid: u64,
}

/// Ensure every tag present in `file_tags` for `user` also has a numeric ID in `user_tags`.
pub(crate) fn sync_user_tags(db: &rusqlite::Connection, user: &str) {
    let _ = db.execute(
        "INSERT OR IGNORE INTO user_tags(user, name)
         SELECT DISTINCT user, tag FROM file_tags WHERE user = ?1",
        [user],
    );
}

/// Load all `(rel_path -> Vec<UserTag>)` for `user` in one query (used by DAV PROPFIND).
pub(crate) fn user_file_tags_map(
    state: &AppState,
    user: &str,
) -> std::collections::HashMap<String, Vec<UserTag>> {
    let mut map: std::collections::HashMap<String, Vec<UserTag>> = std::collections::HashMap::new();
    let db = state.db.lock().unwrap();
    sync_user_tags(&db, user);
    if let Ok(mut stmt) = db.prepare(
        "SELECT ft.path, ut.id, ut.name, ut.color
         FROM file_tags ft
         JOIN user_tags ut ON ut.user = ft.user AND ut.name = ft.tag
         WHERE ft.user = ?1
         ORDER BY ut.name COLLATE NOCASE",
    ) {
        if let Ok(rows) = stmt.query_map([user], |r| {
            Ok((
                r.get::<_, String>(0)?,
                UserTag {
                    id: r.get(1)?,
                    name: r.get(2)?,
                    color: r.get(3)?,
                    files_assigned: 0,
                    reference_fileid: 0,
                },
            ))
        }) {
            for (path, tag) in rows.flatten() {
                map.entry(path).or_default().push(tag);
            }
        }
    };
    map
}

pub(crate) fn system_tags_xml(tags: &[UserTag]) -> String {
    if tags.is_empty() {
        return "<nc:system-tags/>".to_string();
    }
    let inner: String = tags
        .iter()
        .map(|t| {
            format!(
                "<nc:system-tag oc:can-assign=\"true\" oc:id=\"{}\" oc:user-assignable=\"true\" oc:user-visible=\"true\" nc:color=\"{}\">{}</nc:system-tag>",
                t.id,
                xml_escape(&t.color),
                xml_escape(&t.name)
            )
        })
        .collect();
    format!("<nc:system-tags>{inner}</nc:system-tags>")
}

fn tag_stats(state: &AppState, db: &rusqlite::Connection, user: &str, tag_name: &str) -> (i64, u64) {
    let mut paths: Vec<String> = Vec::new();
    if let Ok(mut stmt) = db.prepare("SELECT path FROM file_tags WHERE user = ?1 AND tag = ?2") {
        if let Ok(rows) = stmt.query_map(rusqlite::params![user, tag_name], |r| r.get::<_, String>(0)) {
            paths.extend(rows.flatten());
        }
    }
    let count = paths.len() as i64;
    let own_root = state.user_root(user);
    let mut ref_fid = 0u64;
    for rel in paths {
        if let Some(full) = crate::security::safe_join(&own_root, &rel) {
            if full.exists() {
                ref_fid = crate::util::file_id_of(state, &full);
                break;
            }
        }
    }
    (count, ref_fid)
}

fn list_user_tags(state: &AppState, user: &str) -> Vec<UserTag> {
    let db = state.db.lock().unwrap();
    sync_user_tags(&db, user);
    let mut raw: Vec<(i64, String, String)> = Vec::new();
    if let Ok(mut stmt) = db.prepare(
        "SELECT id, name, color FROM user_tags WHERE user = ?1 ORDER BY name COLLATE NOCASE",
    ) {
        if let Ok(rows) = stmt.query_map([user], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))
        }) {
            raw.extend(rows.flatten());
        }
    }
    raw.into_iter()
        .map(|(id, name, color)| {
            let (files_assigned, reference_fileid) = tag_stats(state, &db, user, &name);
            UserTag {
                id,
                name,
                color,
                files_assigned,
                reference_fileid,
            }
        })
        .collect()
}

fn get_user_tag_by_id(state: &AppState, user: &str, id: i64) -> Option<UserTag> {
    let db = state.db.lock().unwrap();
    sync_user_tags(&db, user);
    let (id, name, color) = db
        .query_row(
            "SELECT id, name, color FROM user_tags WHERE id = ?1 AND user = ?2",
            rusqlite::params![id, user],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)),
        )
        .ok()?;
    let (files_assigned, reference_fileid) = tag_stats(state, &db, user, &name);
    Some(UserTag {
        id,
        name,
        color,
        files_assigned,
        reference_fileid,
    })
}

fn xml_multistatus_response(body_inner: &str) -> Response {
    let body = multistatus_wrap(body_inner);
    let mut resp = (StatusCode::MULTI_STATUS, body).into_response();
    resp.headers_mut().insert(
        "Content-Type",
        HeaderValue::from_static("application/xml; charset=utf-8"),
    );
    resp
}

fn tag_props_xml(t: &UserTag) -> String {
    let name = xml_escape(&t.name);
    let color = xml_escape(&t.color);
    format!(
        "<d:getetag>\"{}-{}\"</d:getetag>\
         <oc:id>{}</oc:id>\
         <oc:display-name>{name}</oc:display-name>\
         <oc:user-visible>true</oc:user-visible>\
         <oc:user-assignable>true</oc:user-assignable>\
         <oc:can-assign>true</oc:can-assign>\
         <nc:color>{color}</nc:color>\
         <nc:files-assigned>{}</nc:files-assigned>\
         <nc:reference-fileid>{}</nc:reference-fileid>",
        t.id, t.files_assigned, t.id, t.files_assigned, t.reference_fileid
    )
}

fn tag_response_xml(href: &str, t: &UserTag) -> String {
    format!(
        "<d:response><d:href>{href}</d:href><d:propstat><d:prop>{}</d:prop>\
         <d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>",
        tag_props_xml(t)
    )
}

fn collection_response_xml(href: &str, depth: &str) -> String {
    if depth == "0" {
        format!(
            "<d:response><d:href>{href}</d:href><d:propstat><d:prop>\
             <d:resourcetype><d:collection/></d:resourcetype>\
             </d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>"
        )
    } else {
        // Depth 1 (e.g. GetTagsRemoteOperation): requested tag properties do not exist on
        // the collection node itself, so 200 OK propstat must be empty (404 Not Found).
        format!(
            "<d:response><d:href>{href}</d:href><d:propstat><d:prop>\
             <oc:id/><oc:display-name/><nc:color/>\
             </d:prop><d:status>HTTP/1.1 404 Not Found</d:status></d:propstat></d:response>"
        )
    }
}

fn depth_header(headers: &HeaderMap) -> &str {
    headers
        .get("depth")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("1")
}

#[derive(Deserialize)]
struct CreateTagBody {
    name: String,
    #[serde(default)]
    color: Option<String>,
}

/// `/remote.php/dav/systemtags` & `/remote.php/dav/systemtags/`
pub(crate) async fn systemtags_collection(
    State(state): State<AppState>,
    method: Method,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return crate::auth::unauthorized();
    };
    match method.as_str() {
        "OPTIONS" => {
            let mut resp = StatusCode::OK.into_response();
            resp.headers_mut().insert(
                "Allow",
                HeaderValue::from_static("OPTIONS, PROPFIND, POST"),
            );
            resp.headers_mut().insert("DAV", HeaderValue::from_static("1, 3"));
            resp
        }
        "PROPFIND" => {
            let depth = depth_header(&headers);
            let mut xml = collection_response_xml("/remote.php/dav/systemtags/", depth);
            if depth != "0" {
                for t in list_user_tags(&state, &user) {
                    xml.push_str(&tag_response_xml(
                        &format!("/remote.php/dav/systemtags/{}", t.id),
                        &t,
                    ));
                }
            }
            xml_multistatus_response(&xml)
        }
        "POST" => {
            let Ok(req) = serde_json::from_slice::<CreateTagBody>(&body) else {
                return StatusCode::BAD_REQUEST.into_response();
            };
            let name = req.name.trim();
            if name.is_empty() {
                return StatusCode::BAD_REQUEST.into_response();
            }
            let color = req.color.unwrap_or_default();
            let db = state.db.lock().unwrap();
            sync_user_tags(&db, &user);
            let existing: Option<i64> = db
                .query_row(
                    "SELECT id FROM user_tags WHERE user = ?1 AND name = ?2",
                    rusqlite::params![&user, name],
                    |r| r.get(0),
                )
                .ok();
            if existing.is_some() {
                return StatusCode::CONFLICT.into_response();
            }
            if db
                .execute(
                    "INSERT INTO user_tags(user, name, color) VALUES(?1, ?2, ?3)",
                    rusqlite::params![&user, name, &color],
                )
                .is_err()
            {
                return StatusCode::INTERNAL_SERVER_ERROR.into_response();
            }
            let id = db.last_insert_rowid();
            let mut resp = StatusCode::CREATED.into_response();
            if let Ok(val) = HeaderValue::from_str(&format!("/remote.php/dav/systemtags/{id}")) {
                resp.headers_mut().insert("Content-Location", val);
            }
            resp
        }
        _ => StatusCode::METHOD_NOT_ALLOWED.into_response(),
    }
}

fn extract_xml_tag_value(xml: &str, local_name: &str) -> Option<String> {
    // Match `<...:local_name>value</...:local_name>` or `<local_name>value</local_name>`.
    let open_end = format!(":{local_name}>");
    let open_plain = format!("<{local_name}>");
    let start = if let Some(idx) = xml.find(&open_end) {
        idx + open_end.len()
    } else if let Some(idx) = xml.find(&open_plain) {
        idx + open_plain.len()
    } else {
        return None;
    };
    let rest = &xml[start..];
    let end = rest.find("</")?;
    Some(rest[..end].trim().to_string())
}

/// `/remote.php/dav/systemtags/{id}`
pub(crate) async fn systemtags_item(
    State(state): State<AppState>,
    method: Method,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    body: Bytes,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return crate::auth::unauthorized();
    };
    let Ok(tag_id) = id.trim_end_matches('/').parse::<i64>() else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Some(tag) = get_user_tag_by_id(&state, &user, tag_id) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    match method.as_str() {
        "PROPFIND" => {
            let xml = tag_response_xml(&format!("/remote.php/dav/systemtags/{tag_id}"), &tag);
            xml_multistatus_response(&xml)
        }
        "PROPPATCH" => {
            let b = String::from_utf8_lossy(&body);
            let new_name = extract_xml_tag_value(&b, "display-name");
            let new_color = extract_xml_tag_value(&b, "color");
            let db = state.db.lock().unwrap();
            if let Some(ref name) = new_name {
                let trimmed = name.trim();
                if trimmed.is_empty() {
                    return StatusCode::BAD_REQUEST.into_response();
                }
                if trimmed != tag.name {
                    let _ = db.execute(
                        "UPDATE user_tags SET name = ?1 WHERE id = ?2 AND user = ?3",
                        rusqlite::params![trimmed, tag_id, &user],
                    );
                    let _ = db.execute(
                        "UPDATE file_tags SET tag = ?1 WHERE user = ?2 AND tag = ?3",
                        rusqlite::params![trimmed, &user, &tag.name],
                    );
                }
            }
            if let Some(ref color) = new_color {
                let _ = db.execute(
                    "UPDATE user_tags SET color = ?1 WHERE id = ?2 AND user = ?3",
                    rusqlite::params![color.trim(), tag_id, &user],
                );
            }
            drop(db);
            let updated = get_user_tag_by_id(&state, &user, tag_id).unwrap_or(tag);
            let xml = tag_response_xml(&format!("/remote.php/dav/systemtags/{tag_id}"), &updated);
            xml_multistatus_response(&xml)
        }
        "DELETE" => {
            let db = state.db.lock().unwrap();
            let _ = db.execute(
                "DELETE FROM file_tags WHERE user = ?1 AND tag = ?2",
                rusqlite::params![&user, &tag.name],
            );
            let _ = db.execute(
                "DELETE FROM user_tags WHERE id = ?1 AND user = ?2",
                rusqlite::params![tag_id, &user],
            );
            StatusCode::NO_CONTENT.into_response()
        }
        _ => StatusCode::METHOD_NOT_ALLOWED.into_response(),
    }
}

/// Resolve a `file_id` to `(relative_path_for_user, disk_path)` if `user` has read access
/// (either own file or via an incoming share).
fn resolve_fileid_for_user(state: &AppState, user: &str, file_id: u64) -> Option<(String, PathBuf)> {
    let full = crate::web::path_by_fileid(state, file_id)?;
    if !full.exists() {
        return None;
    }
    if let Some(rel) = crate::security::relative_user_path(state, user, &full) {
        if crate::security::authorize_read_path(state, user, &full) {
            return Some((rel, full));
        }
    }
    for s in crate::shares::shares_for_user(state, user) {
        if let Some(base) = crate::shares::share_fs_path(state, &s, None) {
            if let Ok(sub) = full.strip_prefix(&base) {
                let sub_s = sub.to_string_lossy().replace('\\', "/");
                let mount = s.file_target.trim_matches('/');
                let rel = if sub_s.is_empty() {
                    mount.to_string()
                } else {
                    format!("{mount}/{sub_s}")
                };
                return Some((rel, full));
            }
        }
    }
    None
}

/// `/remote.php/dav/systemtags-relations/files/{*rest}`
/// Handles:
/// - `PROPFIND /files/{file_id}`
/// - `PUT /files/{file_id}/{tag_id}`
/// - `DELETE /files/{file_id}/{tag_id}`
pub(crate) async fn systemtags_relations(
    State(state): State<AppState>,
    method: Method,
    headers: HeaderMap,
    AxumPath(rest): AxumPath<String>,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return crate::auth::unauthorized();
    };
    let parts: Vec<&str> = rest.trim_matches('/').split('/').filter(|s| !s.is_empty()).collect();
    let Some(Ok(file_id)) = parts.first().map(|s| s.parse::<u64>()) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Some((rel_path, _full)) = resolve_fileid_for_user(&state, &user, file_id) else {
        return StatusCode::NOT_FOUND.into_response();
    };

    match (method.as_str(), parts.len()) {
        ("PROPFIND", 1) => {
            let base_href = format!("/remote.php/dav/systemtags-relations/files/{file_id}/");
            let depth = depth_header(&headers);
            let mut xml = collection_response_xml(&base_href, depth);
            if depth != "0" {
                let db = state.db.lock().unwrap();
                sync_user_tags(&db, &user);
                if let Ok(mut stmt) = db.prepare(
                    "SELECT ut.id, ut.name, ut.color
                     FROM file_tags ft
                     JOIN user_tags ut ON ut.user = ft.user AND ut.name = ft.tag
                     WHERE ft.user = ?1 AND ft.path = ?2
                     ORDER BY ut.name COLLATE NOCASE",
                ) {
                    if let Ok(rows) = stmt.query_map(rusqlite::params![&user, &rel_path], |r| {
                        Ok(UserTag {
                            id: r.get(0)?,
                            name: r.get(1)?,
                            color: r.get(2)?,
                            files_assigned: 0,
                            reference_fileid: 0,
                        })
                    }) {
                        for t in rows.flatten() {
                            xml.push_str(&tag_response_xml(&format!("{base_href}{}", t.id), &t));
                        }
                    }
                };
            }
            xml_multistatus_response(&xml)
        }
        ("PUT", 2) => {
            let Ok(tag_id) = parts[1].parse::<i64>() else {
                return StatusCode::NOT_FOUND.into_response();
            };
            let Some(tag) = get_user_tag_by_id(&state, &user, tag_id) else {
                return StatusCode::NOT_FOUND.into_response();
            };
            let db = state.db.lock().unwrap();
            let _ = db.execute(
                "INSERT OR IGNORE INTO file_tags(user, path, tag) VALUES(?1, ?2, ?3)",
                rusqlite::params![&user, &rel_path, &tag.name],
            );
            StatusCode::CREATED.into_response()
        }
        ("DELETE", 2) => {
            let Ok(tag_id) = parts[1].parse::<i64>() else {
                return StatusCode::NOT_FOUND.into_response();
            };
            let Some(tag) = get_user_tag_by_id(&state, &user, tag_id) else {
                return StatusCode::NOT_FOUND.into_response();
            };
            let db = state.db.lock().unwrap();
            let _ = db.execute(
                "DELETE FROM file_tags WHERE user = ?1 AND path = ?2 AND tag = ?3",
                rusqlite::params![&user, &rel_path, &tag.name],
            );
            StatusCode::NO_CONTENT.into_response()
        }
        _ => StatusCode::METHOD_NOT_ALLOWED.into_response(),
    }
}

/// Extract `<oc:systemtag>ID</oc:systemtag>` (or `<systemtag>ID</systemtag>`) values from REPORT XML.
pub(crate) fn extract_systemtag_ids(xml: &str) -> Vec<i64> {
    let mut ids = Vec::new();
    let mut rest = xml;
    while let Some(idx) = rest.find("systemtag>") {
        let after = &rest[idx + "systemtag>".len()..];
        if let Some(end) = after.find("</") {
            if let Ok(id) = after[..end].trim().parse::<i64>() {
                ids.push(id);
            }
            rest = &after[end..];
        } else {
            break;
        }
    }
    ids.sort_unstable();
    ids.dedup();
    ids
}

/// Render `207 Multi-Status` for `REPORT` `<oc:filter-files>` with `<oc:systemtag>`.
pub(crate) fn report_by_systemtags(state: &AppState, user: &str, body_str: &str) -> Response {
    let tag_ids = extract_systemtag_ids(body_str);
    let own_root = state.user_root(user);
    let incoming_shares: Vec<(crate::shares::Share, String, PathBuf)> =
        crate::shares::shares_for_user(state, user)
            .into_iter()
            .filter_map(|s| {
                let base = crate::shares::share_fs_path(state, &s, None)?;
                let name = s.file_target.trim_start_matches('/').to_string();
                Some((s, name, base))
            })
            .collect();

    let mut rel_paths: Vec<String> = Vec::new();
    if !tag_ids.is_empty() {
        let db = state.db.lock().unwrap();
        sync_user_tags(&db, user);
        let mut tag_names: Vec<String> = Vec::new();
        for tid in &tag_ids {
            if let Ok(name) = db.query_row(
                "SELECT name FROM user_tags WHERE id = ?1 AND user = ?2",
                rusqlite::params![tid, user],
                |r| r.get::<_, String>(0),
            ) {
                tag_names.push(name);
            }
        }
        if !tag_names.is_empty() {
            if let Ok(mut stmt) =
                db.prepare("SELECT DISTINCT path FROM file_tags WHERE user = ?1 AND tag = ?2")
            {
                for tname in &tag_names {
                    if let Ok(rows) = stmt.query_map(rusqlite::params![user, tname], |r| {
                        r.get::<_, String>(0)
                    }) {
                        rel_paths.extend(rows.flatten());
                    }
                }
            }
        }
    }
    rel_paths.sort();
    rel_paths.dedup();

    let mut xml_parts = String::new();
    for rel in rel_paths {
        if let Some(full) = crate::security::safe_join(&own_root, &rel) {
            if full.exists() && crate::security::authorize_read_path(state, user, &full) {
                xml_parts.push_str(&entries_multistatus_xml(state, user, &[full], None));
                continue;
            }
        }
        if let Some((s, name, base)) = incoming_shares.iter().find(|(_, n, _)| {
            rel == *n || rel.starts_with(&format!("{n}/"))
        }) {
            let sub = rel.strip_prefix(name).unwrap_or("").trim_start_matches('/');
            let full = if sub.is_empty() {
                Some(base.clone())
            } else {
                crate::security::safe_join(base, sub)
            };
            if let Some(full) = full.filter(|p| p.exists()) {
                let sc = SharedCtx {
                    recipient: user,
                    share_name: name,
                    base: base.as_path(),
                    item_source: &s.item_source,
                };
                xml_parts.push_str(&entries_multistatus_xml(
                    state,
                    &s.uid_initiator,
                    &[full],
                    Some(&sc),
                ));
            }
        }
    }
    let _ = DAV_BASE;
    xml_multistatus_response(&xml_parts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::Arc;

    fn test_state(tag: &str) -> (AppState, PathBuf) {
        let dir = std::env::temp_dir().join(format!(
            "rustcloud-systemtags-{tag}-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let alice_root = dir.join("alice");
        let bob_root = dir.join("bob");
        std::fs::create_dir_all(&alice_root).unwrap();
        std::fs::create_dir_all(&bob_root).unwrap();
        let mut users = HashMap::new();
        users.insert("alice".into(), crate::users::hash_password("pw"));
        users.insert("bob".into(), crate::users::hash_password("pw"));
        let mut user_roots = HashMap::new();
        user_roots.insert("alice".into(), alice_root);
        user_roots.insert("bob".into(), bob_root);
        let state = AppState {
            data_dir: dir.clone(),
            public_base_url: None,
            port: 8080,
            max_versions: crate::config::DEFAULT_MAX_VERSIONS,
            uploads_root: dir.join("uploads"),
            users,
            user_roots,
            login_flow: Arc::new(std::sync::Mutex::new(HashMap::new())),
            push_tx: tokio::sync::broadcast::channel::<Arc<crate::state::PushPayload>>(16).0,
            db: Arc::new(std::sync::Mutex::new(
                rusqlite::Connection::open_in_memory().unwrap(),
            )),
            db_read: Arc::new(std::sync::Mutex::new(Vec::new())),
            locks: Arc::new(std::sync::Mutex::new(HashMap::new())),
        };
        crate::index::db_init(&state);
        crate::shares::db_init(&state);
        crate::web_api::db_init(&state);
        (state, dir)
    }

    fn auth_headers(user: &str) -> HeaderMap {
        let tok = match user {
            "alice" => "YWxpY2U6cHc=",
            "bob" => "Ym9iOnB3",
            _ => "",
        };
        let mut h = HeaderMap::new();
        h.insert("authorization", format!("Basic {tok}").parse().unwrap());
        h
    }

    #[tokio::test]
    async fn systemtags_create_assign_propfind_report_and_isolation() {
        let (state, dir) = test_state("crud");
        let file = state.user_root("alice").join("doc.txt");
        std::fs::write(&file, b"hi").unwrap();
        crate::index::db_init(&state);
        let fid = crate::util::file_id_of(&state, &file);

        // 1. Create tag as alice via POST /remote.php/dav/systemtags/
        let post_resp = systemtags_collection(
            State(state.clone()),
            Method::POST,
            auth_headers("alice"),
            Bytes::from_static(br##"{"name":"Work","color":"#ff0000"}"##),
        )
        .await;
        assert_eq!(post_resp.status(), StatusCode::CREATED);
        let loc = post_resp
            .headers()
            .get("Content-Location")
            .unwrap()
            .to_str()
            .unwrap()
            .to_string();
        let tag_id: i64 = loc.rsplit('/').next().unwrap().parse().unwrap();

        // 2. PROPFIND /remote.php/dav/systemtags/ as alice lists it, as bob does not.
        let pf_alice = systemtags_collection(
            State(state.clone()),
            Method::from_bytes(b"PROPFIND").unwrap(),
            auth_headers("alice"),
            Bytes::new(),
        )
        .await;
        assert_eq!(pf_alice.status(), StatusCode::MULTI_STATUS);
        let body_alice = String::from_utf8(
            axum::body::to_bytes(pf_alice.into_body(), 65536).await.unwrap().to_vec(),
        )
        .unwrap();
        assert!(body_alice.contains("<d:href>/remote.php/dav/systemtags/</d:href><d:propstat><d:prop><oc:id/><oc:display-name/><nc:color/></d:prop><d:status>HTTP/1.1 404 Not Found</d:status>"));
        assert!(body_alice.contains("<oc:display-name>Work</oc:display-name>"));
        assert!(body_alice.contains("<nc:color>#ff0000</nc:color>"));

        let pf_bob = systemtags_collection(
            State(state.clone()),
            Method::from_bytes(b"PROPFIND").unwrap(),
            auth_headers("bob"),
            Bytes::new(),
        )
        .await;
        let body_bob = String::from_utf8(
            axum::body::to_bytes(pf_bob.into_body(), 65536).await.unwrap().to_vec(),
        )
        .unwrap();
        assert!(!body_bob.contains("Work"));

        // 3. Assign tag to alice's file via PUT /systemtags-relations/files/{fid}/{tag_id}
        let put_rel = systemtags_relations(
            State(state.clone()),
            Method::PUT,
            auth_headers("alice"),
            AxumPath(format!("{fid}/{tag_id}")),
        )
        .await;
        assert_eq!(put_rel.status(), StatusCode::CREATED);

        // 4. Bob cannot assign or view alice's file tag relation
        let bob_rel = systemtags_relations(
            State(state.clone()),
            Method::from_bytes(b"PROPFIND").unwrap(),
            auth_headers("bob"),
            AxumPath(format!("{fid}")),
        )
        .await;
        assert_eq!(bob_rel.status(), StatusCode::NOT_FOUND);

        // 5. PROPFIND relations for alice returns the tag
        let pf_rel = systemtags_relations(
            State(state.clone()),
            Method::from_bytes(b"PROPFIND").unwrap(),
            auth_headers("alice"),
            AxumPath(format!("{fid}")),
        )
        .await;
        assert_eq!(pf_rel.status(), StatusCode::MULTI_STATUS);
        let rel_xml = String::from_utf8(
            axum::body::to_bytes(pf_rel.into_body(), 65536).await.unwrap().to_vec(),
        )
        .unwrap();
        assert!(rel_xml.contains("<oc:display-name>Work</oc:display-name>"));

        // 6. REPORT <oc:systemtag> finds doc.txt
        let rep = report_by_systemtags(
            &state,
            "alice",
            &format!("<oc:filter-files><oc:filter-rules><oc:systemtag>{tag_id}</oc:systemtag></oc:filter-rules></oc:filter-files>"),
        );
        assert_eq!(rep.status(), StatusCode::MULTI_STATUS);
        let rep_xml = String::from_utf8(
            axum::body::to_bytes(rep.into_body(), 65536).await.unwrap().to_vec(),
        )
        .unwrap();
        assert!(rep_xml.contains("/remote.php/dav/files/alice/doc.txt"));

        // 7. DELETE relation removes it from file_tags
        let del_rel = systemtags_relations(
            State(state.clone()),
            Method::DELETE,
            auth_headers("alice"),
            AxumPath(format!("{fid}/{tag_id}")),
        )
        .await;
        assert_eq!(del_rel.status(), StatusCode::NO_CONTENT);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
