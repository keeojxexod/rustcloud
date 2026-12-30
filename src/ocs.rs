//! OCS endpoints: capabilities, user, search, navigation.
use std::fs;
use std::path::{Path, PathBuf};

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::response::{IntoResponse, Response};

use crate::state::{AppState, VERSION_STRING};
use crate::util::*;
use crate::auth::*;
use crate::index::*;
pub(crate) fn ocs_response(data: serde_json::Value, headers: &HeaderMap, uri: &Uri) -> Response {
    let meta = serde_json::json!({
        "status": "ok", "statuscode": 200, "message": "",
        "totalitems": "", "itemsperpage": ""
    });
    ocs_response_with_meta(data, meta, headers, uri, StatusCode::OK)
}

/// Build an OCS error envelope whose metadata matches the HTTP status.
pub(crate) fn ocs_error(
    message: &str,
    status: StatusCode,
    headers: &HeaderMap,
    uri: &Uri,
) -> Response {
    let meta = serde_json::json!({
        "status": "error", "statuscode": status.as_u16(), "message": message,
        "totalitems": "", "itemsperpage": ""
    });
    ocs_response_with_meta(serde_json::json!([]), meta, headers, uri, status)
}

fn ocs_response_with_meta(
    data: serde_json::Value,
    meta: serde_json::Value,
    headers: &HeaderMap,
    uri: &Uri,
    status: StatusCode,
) -> Response {
    let body = serde_json::json!({
        "ocs": { "meta": meta, "data": data }
    });
    // The real server responds XML by default; JSON only with format=json in
    // the query or Accept: json. The Android client sends shares/sharees
    // requests without format=json and parses XML.
    let accept = headers
        .get("accept")
        .and_then(|v| v.to_str().ok())
        .map(|a| a.to_lowercase())
        .unwrap_or_default();
    let wants_json = accept.contains("json")
        || uri.query().map(|q| q.contains("format=json")).unwrap_or(false);
    if wants_json {
        let mut response = axum::Json(body).into_response();
        *response.status_mut() = status;
        return response;
    }
    let mut xml = String::from("<?xml version=\"1.0\"?>\n<ocs>\n");
    json_to_xml("meta", &meta, 1, &mut xml);
    json_to_xml("data", &data, 1, &mut xml);
    xml.push_str("</ocs>\n");
    let mut response = (
        [("content-type", "text/xml; charset=utf-8")],
        xml,
    )
        .into_response();
    *response.status_mut() = status;
    response
}

/// Render an OCS value to XML: objects as nested tags, arrays as <element>.

pub(crate) fn json_to_xml(tag: &str, value: &serde_json::Value, indent: usize, out: &mut String) {
    let pad = "  ".repeat(indent);
    match value {
        serde_json::Value::Object(map) => {
            out.push_str(&format!("{pad}<{tag}>\n"));
            for (k, v) in map {
                json_to_xml(k, v, indent + 1, out);
            }
            out.push_str(&format!("{pad}</{tag}>\n"));
        }
        serde_json::Value::Array(items) => {
            out.push_str(&format!("{pad}<{tag}>\n"));
            for v in items {
                json_to_xml("element", v, indent + 1, out);
            }
            out.push_str(&format!("{pad}</{tag}>\n"));
        }
        serde_json::Value::Null => {
            out.push_str(&format!("{pad}<{tag}/>\n"));
        }
        serde_json::Value::String(s) => {
            out.push_str(&format!("{pad}<{tag}>{}</{tag}>\n", xml_escape(s)));
        }
        other => {
            out.push_str(&format!("{pad}<{tag}>{other}</{tag}>\n"));
        }
    }
}

pub(crate) async fn capabilities(State(state): State<AppState>, headers: HeaderMap, uri: Uri) -> Response {
    let public_base = public_base_url(&state, &headers, &uri);
    let websocket_base = if let Some(rest) = public_base.strip_prefix("https://") {
        format!("wss://{rest}")
    } else if let Some(rest) = public_base.strip_prefix("http://") {
        format!("ws://{rest}")
    } else {
        public_base
    };
    ocs_response(serde_json::json!({
        "version": {"major": 32, "minor": 0, "micro": 0,
                    "string": VERSION_STRING, "edition": "", "extendedSupport": false},
        "capabilities": {
            "core": {
                "pollinterval": 5,
                "webdav-root": "remote.php/webdav",
                "status": {"version": VERSION_STRING, "edition": ""}
            },
            // We do NOT advertise bulkupload: the client then uploads files with plain PUT.
            // (We don't implement POST /remote.php/dav/bulk.)
            "dav": {"chunking": "1.0", "trashbin": "1.0"},
            // Notes API: the client picks the maximum supported version.
            "notes": {"api_version": ["1.3", "1.4"]},
            // undelete=true — files_trashbin enabled, the client shows "Deleted files".
            // versioning=true — files_versions enabled (the client shows versions).
            "files": {"bigfilechunking": false, "versioning": true,
                      "undelete": true, "favorites": true},
            "activity": {"apiv2": ["filters", "filters-api", "previews", "rich-strings"]},
            "files_sharing": {
                "api_enabled": true,
                "public": {
                    "enabled": true,
                    "password": {"enforced": false, "askForOptionalPassword": false},
                    "expire_date": {"enabled": false},
                    "send_mail": false,
                    "upload": true,
                    "supports_upload_only": false,
                    "multiple_links": false
                },
                "resharing": true,
                "user": {"send_mail": false, "expire_date": {"enabled": false}},
                "group_sharing": true,
                "group": {"enabled": true, "expire_date": {"enabled": false}},
                "default_permissions": 31,
                "federation": {
                    "outgoing": false,
                    "incoming": false,
                    "expire_date": {"enabled": false},
                    "expire_date_supported": {"enabled": false}
                },
                "sharee": {"query_lookup_default": false, "always_show_unique": true}
            },
            "calendar": {
                "formats": {"text/calendar": "2.0"},
                "version": "4.7.0",
                "send_invitations": false,
                "supports_sharing": false,
                "supports_public_sharing": false
            },
            "tasks": {"version": "0.16.0"},
            "spreed": {
                "version": "20.1.0",
                "features": [
                    "chat-v2",
                    "conversation-v4",
                    "chat-read-status",
                    "chat-read-marker",
                    "chat-reference-id",
                    "chat-replies",
                    "edit-messages",
                    "delete-messages",
                    "last-room-activity",
                    "favorites",
                    "note-to-self",
                    "listable-rooms",
                    "notification-levels",
                    "notification-calls",
                    "room-description",
                    "read-only-rooms",
                    "attachments",
                    "rich-object-sharing",
                    "rich-object-list-media",
                    "rich-object-delete",
                    "conversation-permissions",
                    "chat-permission",
                    "react-permission",
                    "publishing-permissions",
                    "single-conversation-status",
                    "chat-unread",
                    "chat-read-last",
                    "chat-get-context",
                    "markdown-messages",
                    "no-ping",
                    "system-messages",
                    "reactions",
                    "avatar",
                    "archived-conversations-v2",
                    "unified-search",
                    "talk-polls",
                    "pinned-messages",
                    "remind-me-later"
                ],
                "config": {
                    "attachments": {
                        "allowed": true,
                        "folder": "/Talk",
                        "conversation-subfolders": true
                    },
                    "chat": {
                        "max-length": 32000,
                        "read-privacy": 0,
                        "has-translation-providers": false
                    },
                    "call": {
                        "enabled": true,
                        "breakout-rooms": false,
                        "recording": false,
                        "recording-consent": 0,
                        "supported-reactions": ["❤️", "🎉", "👏", "👋", "👍", "👎", "🔥", "😂", "🤩", "🤔", "😲", "😥"],
                        "start-without-media": false
                    },
                    "conversations": {
                        "can-create": true,
                        "description-length": 2000,
                        "list-style": "two-lines",
                        "sort-order": "activity"
                    },
                    "permissions": {
                        "max-default": 510,
                        "max-custom": 511,
                        "default": 502
                    },
                    "signaling": {
                        "mode": "external",
                        "session-ping-limit": 200
                    }
                }
            },
            "notifications": {"ocs-endpoints": ["list", "get", "delete"]},
            "user_status": {
                "enabled": true,
                "supports_emoji": true,
                "restore": true
            },
            "notify_push": {
                // Scheme from X-Forwarded-Proto (behind a reverse proxy) or from the request scheme;
                // otherwise https clients would get ws:// and hit the proxy's 301 redirect.
                "endpoints": {"websocket": format!("{}/ws", websocket_base.trim_end_matches('/'))},
                "type": ["files", "notifications"]
            }
        }
    }), &headers, &uri)
}

pub(crate) async fn ocs_user(State(state): State<AppState>, headers: HeaderMap, uri: Uri) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        // Debugging the Yaga 401: log the header scheme (without the secret).
        match headers.get("Authorization").and_then(|v| v.to_str().ok()) {
            Some(a) => {
                let scheme = a.split(' ').next().unwrap_or("");
                println!("ocs/user 401: auth-scheme={scheme} len={}", a.len());
            }
            None => println!("ocs/user 401: no Authorization header"),
        }
        return unauthorized();
    };
    // Real quota: used by the user's files / free on disk.
    let (used, free) = quota(&state, &user);
    let total = used + free;
    let relative = if total > 0 { (used as f64 / total as f64 * 100.0).round() as u64 } else { 0 };
    ocs_response(serde_json::json!({
        "id": user,
        "display-name": user,
        "email": format!("{user}@fake.local"),
        // "quota" — the user's limit (like on the real server; clients
        // such as Android expect this field in the cloud/user response).
        "quota": {"free": free, "used": used, "total": total,
                  "relative": relative, "quota": total, "definition": "default"},
        "displayname": user,
        "firstLoginTimestamp": 0,
        "lastLoginTimestamp": 0,
        "enabled": true,
        "groups": [],
        "language": "ru",
        "two_factor_auth_enabled": false,
        // Full UserDetails set (provisioning_api): clients like Yaga/Neon
        // parse the response with a strict model and fail without required fields.
        // Note: some keys use snake_case in the wire format (additional_mail,
        // notify_email, profile_enabled); displayName is read from "display-name".
        "additional_mail": [],
        "address": "",
        "backend": "Database",
        "backendCapabilities": {"setDisplayName": false, "setPassword": false},
        "biography": "",
        "fediverse": "",
        "headline": "",
        "lastLogin": 0,
        "locale": "ru",
        "manager": "",
        "notify_email": null,
        "organisation": "",
        "phone": "",
        "profile_enabled": "1",
        "pronouns": null,
        "role": "",
        "storageLocation": null,
        "subadmin": [],
        "twitter": "",
        "website": ""
    }), &headers, &uri)
}

/// GET /ocs/v*.php/apps/notifications/api/v2/notifications — empty list (advertised in capabilities).

pub(crate) async fn notifications_empty(headers: HeaderMap, uri: Uri) -> Response {
    ocs_response(serde_json::json!([]), &headers, &uri)
}

/// predefined_statuses stub for the Android client.

pub(crate) async fn predefined_statuses(headers: HeaderMap, uri: Uri) -> Response {
    ocs_response(serde_json::json!([]), &headers, &uri)
}

/// Simple SVG icon for /apps/files/img/app.svg.

/// GET /ocs/v2.php/core/navigation/apps — navigation of a bare server: only Files.
pub(crate) async fn navigation_apps(State(state): State<AppState>, headers: HeaderMap, uri: Uri) -> Response {
    let base = public_base_url(&state, &headers, &uri);
    // NavigationEntry format (core.openapi): the type/active/classes/unread
    // fields are mandatory — without them Neon/Yaga clients can't parse the list.
    ocs_response(serde_json::json!([
        {
            "id": "files",
            "name": "Files",
            "href": format!("{base}/apps/files/"),
            "icon": format!("{base}/apps/files/img/app.svg"),
            "order": 1,
            "type": "link",
            "app": "files",
            "default": true,
            "active": true,
            "classes": "",
            "unread": 0
        },
        {
            "id": "photos",
            "name": "Photos",
            "href": format!("{base}/apps/photos/"),
            "icon": format!("{base}/apps/photos/img/app.svg"),
            "order": 2,
            "type": "link",
            "app": "photos",
            "default": false,
            "active": true,
            "classes": "",
            "unread": 0
        }
    ]), &headers, &uri)
}

/// GET /ocs/v2.php/search/providers — list of search providers (only Files).

pub(crate) async fn search_providers(headers: HeaderMap, uri: Uri) -> Response {
    ocs_response(serde_json::json!([
        {
            "id": "files",
            "appId": "files",
            "name": "Files",
            "icon": "",
            "order": 1,
            "isExternalProvider": false,
            "triggersOptionalSearchParameters": [],
            "inAppSearch": false
        },
        {
            "id": "talk-message",
            "appId": "spreed",
            "name": "Messages",
            "icon": "",
            "order": 2,
            "isExternalProvider": false,
            "triggersOptionalSearchParameters": [],
            "inAppSearch": true
        },
        {
            "id": "talk-message-current",
            "appId": "spreed",
            "name": "Messages in current conversation",
            "icon": "",
            "order": 3,
            "isExternalProvider": false,
            "triggersOptionalSearchParameters": [],
            "inAppSearch": true
        },
        {
            "id": "talk-conversations",
            "appId": "spreed",
            "name": "Conversations",
            "icon": "",
            "order": 4,
            "isExternalProvider": false,
            "triggersOptionalSearchParameters": [],
            "inAppSearch": true
        }
    ]), &headers, &uri)
}

/// Returns true if any relative path component starts with '.' (excludes `.rustcloud`, etc.).
fn is_hidden_rel(rel: &str) -> bool {
    rel.split(['/', '\\']).any(|seg| seg.starts_with('.'))
}

/// Windows Explorer-style wildcard match over the whole name, case-insensitive
/// (both inputs are expected to be lowercased already):
/// `*` matches any sequence (including empty), `?` matches exactly one character.
fn wildcard_match(pattern: &str, name: &str) -> bool {
    let pat: Vec<char> = pattern.chars().collect();
    let nam: Vec<char> = name.chars().collect();
    let mut dp = vec![vec![false; nam.len() + 1]; pat.len() + 1];
    dp[0][0] = true;
    for i in 0..pat.len() {
        for j in 0..=nam.len() {
            if !dp[i][j] {
                continue;
            }
            match pat[i] {
                '*' => {
                    dp[i + 1][j] = true;
                    if j < nam.len() {
                        dp[i][j + 1] = true;
                    }
                }
                '?' => {
                    if j < nam.len() {
                        dp[i + 1][j + 1] = true;
                    }
                }
                c => {
                    if j < nam.len() && nam[j] == c {
                        dp[i + 1][j + 1] = true;
                    }
                }
            }
        }
    }
    dp[pat.len()][nam.len()]
}

/// Search term semantics: a term containing `*` or `?` is a mask matched
/// against the whole file/folder name; otherwise it is a substring match.
fn term_matches(term_lc: &str, name_lc: &str) -> bool {
    if term_lc.contains(['*', '?']) {
        wildcard_match(term_lc, name_lc)
    } else {
        name_lc.contains(term_lc)
    }
}

/// Search result ordering. Folders are always returned first; the order
/// applies to the entries inside each group.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum SearchSortKey {
    Name,
    Date,
    Size,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct SearchOrder {
    pub(crate) key: SearchSortKey,
    pub(crate) desc: bool,
}

impl Default for SearchOrder {
    fn default() -> Self {
        Self { key: SearchSortKey::Name, desc: false }
    }
}

/// Parse sorting parameters like the Nextcloud unified search API:
/// `sortOrder=1` means SORT_DATE_DESC (newest first). Additionally we accept
/// `sort=name|date|size` and `direction=asc|desc` for name/date/size ordering.
fn parse_search_order(
    sort_order: Option<i64>,
    sort: Option<String>,
    direction: Option<String>,
) -> SearchOrder {
    if sort_order == Some(1) {
        return SearchOrder { key: SearchSortKey::Date, desc: true };
    }
    let key = match sort.as_deref() {
        Some("date") | Some("modified") => SearchSortKey::Date,
        Some("size") => SearchSortKey::Size,
        Some("name") => SearchSortKey::Name,
        _ => SearchSortKey::Name,
    };
    let desc = matches!(direction.as_deref(), Some("desc") | Some("descending"));
    SearchOrder { key, desc }
}

/// MIME filtering for file search (option A: by file name extension).
/// `exact` comes from `mime=...`, `prefix` from `type=...` (NC: `mimetype LIKE 'type/%'`).
/// Repeated parameters and comma-separated values are OR-ed inside each group;
/// the two groups are AND-ed. Folders have the NC directory MIME type.
#[derive(Default, Clone, Debug, PartialEq, Eq)]
pub(crate) struct MimeFilter {
    pub(crate) exact: Vec<String>,
    pub(crate) prefix: Vec<String>,
}

impl MimeFilter {
    fn is_empty(&self) -> bool {
        self.exact.is_empty() && self.prefix.is_empty()
    }

    fn matches(&self, is_dir: bool, name: &str) -> bool {
        if self.is_empty() {
            return true;
        }
        let mime = if is_dir {
            "httpd/unix-directory".to_lowercase()
        } else {
            crate::util::guess_mime(name).to_lowercase()
        };
        let exact_ok = self.exact.is_empty()
            || self.exact.iter().any(|m| m.eq_ignore_ascii_case(&mime));
        let prefix_ok = self.prefix.is_empty()
            || self.prefix.iter().any(|p| {
                let prefix = p.trim_end_matches('/').to_lowercase();
                mime.starts_with(&format!("{prefix}/"))
            });
        exact_ok && prefix_ok
    }
}

#[cfg(test)]
fn search_index_db(
    db: &rusqlite::Connection,
    user: &str,
    user_root: &Path,
    term_lc: &str,
    limit: usize,
    offset: usize,
    order: SearchOrder,
    mime: &MimeFilter,
) -> (Vec<serde_json::Value>, bool, Option<usize>) {
    let (entries, has_more, cursor, _, _) = search_index_db_page(
        db, user, user_root, term_lc, limit, offset, order, mime,
    );
    (entries, has_more, cursor)
}

fn search_index_db_page(
    db: &rusqlite::Connection,
    user: &str,
    user_root: &Path,
    term_lc: &str,
    limit: usize,
    offset: usize,
    order: SearchOrder,
    mime: &MimeFilter,
) -> (Vec<serde_json::Value>, bool, Option<usize>, usize, usize) {
    search_index_roots_page(db, user, user_root, &[], term_lc, limit, offset, order, mime)
}

fn search_index_roots_page(
    db: &rusqlite::Connection,
    user: &str,
    user_root: &Path,
    extra_roots: &[(PathBuf, String)],
    term_lc: &str,
    limit: usize,
    offset: usize,
    order: SearchOrder,
    mime: &MimeFilter,
) -> (Vec<serde_json::Value>, bool, Option<usize>, usize, usize) {
    let mut roots_to_scan: Vec<(&Path, String)> = vec![(user_root, String::new())];
    for (base, mount) in extra_roots {
        roots_to_scan.push((base.as_path(), mount.clone()));
    }
    // (is_dir, name_lc, name, rel, size, mtime, raw_path)
    let mut matches: Vec<(bool, String, String, String, i64, i64, String)> = Vec::new();
    let mut seen_rel: std::collections::HashSet<String> = std::collections::HashSet::new();
    if let Ok(mut stmt) = db.prepare(
        "SELECT path, 0 AS is_dir, size, mtime FROM files WHERE path LIKE ?1
         UNION ALL
         SELECT path, 1 AS is_dir, size, maxmtime FROM dirs WHERE path LIKE ?1",
    ) {
        for (scan_root, mount_prefix) in roots_to_scan {
            let root_str = scan_root.to_string_lossy();
            let prefix = if root_str.ends_with(['/', '\\']) {
                format!("{root_str}%")
            } else {
                format!("{root_str}%")
            };
            if let Ok(rows) = stmt.query_map([&prefix], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)? != 0,
                    r.get::<_, i64>(2)?,
                    r.get::<_, i64>(3)?,
                ))
            }) {
                for (raw_path, is_dir, size, mtime) in rows.flatten() {
                    let p = Path::new(&raw_path);
                    let Ok(rel_p) = p.strip_prefix(scan_root) else { continue };
                    let sub_rel = rel_p.to_string_lossy().replace('\\', "/");
                    let rel = if mount_prefix.is_empty() {
                        sub_rel
                    } else if sub_rel.is_empty() {
                        mount_prefix.clone()
                    } else {
                        format!("{mount_prefix}/{sub_rel}")
                    };
                    if rel.is_empty() || is_hidden_rel(&rel) || !seen_rel.insert(rel.clone()) {
                        continue;
                    }
                    let name = p
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    let name_lc = name.to_lowercase();
                    if term_matches(term_lc, &name_lc) && mime.matches(is_dir, &name) {
                        matches.push((is_dir, name_lc, name, rel, size, mtime, raw_path));
                    }
                }
            }
        }
    }
    // Folders first, then the requested key and direction (name as tie-breaker).
    matches.sort_by(|a, b| {
        let dirs = b.0.cmp(&a.0);
        if dirs != std::cmp::Ordering::Equal {
            return dirs;
        }
        let ord = match order.key {
            SearchSortKey::Name => a.1.cmp(&b.1),
            SearchSortKey::Date => a.5.cmp(&b.5),
            SearchSortKey::Size => a.4.cmp(&b.4),
        };
        let ord = if order.desc { ord.reverse() } else { ord };
        ord.then_with(|| a.1.cmp(&b.1))
    });
    let total = matches.len();
    let file_total = matches.iter().filter(|entry| !entry.0).count();
    let has_more = total > offset + limit;
    let next_cursor = if has_more { Some(offset + limit) } else { None };
    let mut fileid_stmt = db.prepare("SELECT fid FROM fileids WHERE path = ?1").ok();
    let entries = matches
        .into_iter()
        .skip(offset)
        .take(limit)
        .map(|(is_dir, _nlc, name, rel, size, mtime, raw_path)| {
            let file_id = fileid_stmt
                .as_mut()
                .and_then(|stmt| stmt.query_row([raw_path.as_str()], |row| row.get::<_, i64>(0)).ok())
                .map(|id| id as u64)
                .unwrap_or_else(|| crate::util::file_id_fallback(Path::new(&raw_path), user_root));
            let subline = match rel.rsplit_once('/') {
                Some((parent, _)) => parent.to_string(),
                None => String::new(),
            };
            let encoded = rel
                .split('/')
                .map(|s| s.replace('%', "%25").replace(' ', "%20").replace('#', "%23").replace('?', "%3F"))
                .collect::<Vec<_>>()
                .join("/");
            serde_json::json!({
                "title": name,
                "subline": subline,
                "resourceUrl": format!("/remote.php/dav/files/{user}/{encoded}"),
                "resourceType": if is_dir { "collection" } else { "file" },
                "size": size,
                "mtime": mtime,
                "mime": if is_dir { "httpd/unix-directory" } else { crate::util::guess_mime(&name) },
                "fileId": file_id.to_string(),
                "icon": "",
                "thumbnailUrl": "",
                "rounded": false
            })
        })
        .collect();
    (entries, has_more, next_cursor, total, file_total)
}

/// GET /ocs/v2.php/search/providers/files/search?term=...&limit=30&cursor=0 — turbo SQLite search.
pub(crate) async fn search_files(
    State(state): State<AppState>,
    axum::extract::Path(provider): axum::extract::Path<String>,
    headers: HeaderMap,
    uri: Uri,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    let query = uri.query().unwrap_or("");
    let get_param = |key: &str| {
        query
            .split('&')
            .find_map(|p| p.strip_prefix(&format!("{key}=")).map(url_decode))
    };
    // Repeated parameters and comma-separated values: mime=a&mime=b or mime=a,b.
    let get_params = |key: &str| -> Vec<String> {
        query
            .split('&')
            .filter_map(|p| p.strip_prefix(&format!("{key}=")).map(url_decode))
            .flat_map(|v| {
                v.split(',')
                    .map(|s| s.trim().to_lowercase())
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
            })
            .collect()
    };
    let term_lc = get_param("term").unwrap_or_default().to_lowercase();
    let limit = get_param("limit")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(30)
        .clamp(1, 100);
    let offset = get_param("cursor")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(0);
    if provider.starts_with("talk-") {
        let base_url = public_base_url(&state, &headers, &uri);
        let from_param = get_param("from").unwrap_or_default();
        let data = crate::talk::unified_search_messages(
            &state,
            &user,
            &provider,
            &term_lc,
            &from_param,
            limit,
            offset,
            &base_url,
        );
        return ocs_response(data, &headers, &uri);
    }
    let order = parse_search_order(
        get_param("sortOrder").and_then(|v| v.parse::<i64>().ok()),
        get_param("sort"),
        get_param("direction").or_else(|| get_param("dir")),
    );
    let mime = MimeFilter {
        exact: get_params("mime"),
        prefix: get_params("type"),
    };
    let user_root = state.user_root(&user);

    let (entries, is_paginated, cursor, total, file_total) = if term_lc.is_empty() {
        (Vec::new(), false, None, 0, 0)
    } else {
        let extra_roots: Vec<(PathBuf, String)> = crate::shares::shares_for_user(&state, &user)
            .into_iter()
            .filter_map(|s| {
                let base = crate::shares::share_fs_path(&state, &s, None)?;
                let mount = s.file_target.trim_matches('/').to_string();
                if mount.is_empty() { None } else { Some((base, mount)) }
            })
            .collect();
        let db = state.db.lock().unwrap();
        search_index_roots_page(&db, &user, &user_root, &extra_roots, &term_lc, limit, offset, order, &mime)
    };
    ocs_response(
        serde_json::json!({
            "entries": entries,
            "isPaginated": is_paginated,
            "cursor": cursor,
            "total": total,
            "fileTotal": file_total
        }),
        &headers,
        &uri,
    )
}

pub(crate) fn search_collect(
    state: &AppState,
    user_root: &Path,
    dir: &Path,
    term_lc: &str,
    out: &mut Vec<serde_json::Value>,
    limit: usize,
) {
    if out.len() >= limit {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else { return };
    let mut kids: Vec<PathBuf> = rd.filter_map(|e| e.ok()).map(|e| e.path()).collect();
    kids.sort_by_key(|p| (p.is_file(), p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default()));
    for p in kids {
        if out.len() >= limit {
            return;
        }
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if name.starts_with('.') {
            continue;
        }
        if term_matches(term_lc, &name.to_lowercase()) {
            let subline = p
                .parent()
                .and_then(|pp| pp.strip_prefix(user_root).ok())
                .map(|r| r.to_string_lossy().replace('\\', "/"))
                .unwrap_or_default();
            out.push(serde_json::json!({
                "title": name,
                "subline": subline,
                "resourceUrl": "",
                "icon": "",
                "thumbnailUrl": "",
                "rounded": false
            }));
        }
        if p.is_dir() {
            search_collect(state, user_root, &p, term_lc, out, limit);
        }
    }
}

#[cfg(test)]
mod search_tests {
    use super::*;

    #[test]
    fn test_search_index_excludes_rustcloud_and_paginates() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE files(path TEXT PRIMARY KEY, size INTEGER NOT NULL, mtime INTEGER NOT NULL);
             CREATE TABLE dirs(path TEXT PRIMARY KEY, size INTEGER NOT NULL, nfiles INTEGER NOT NULL, maxmtime INTEGER NOT NULL);",
        )
        .unwrap();
        let root = Path::new("/data/demo");
        conn.execute("INSERT INTO files VALUES('/data/demo/report-1.txt', 10, 1)", []).unwrap();
        conn.execute("INSERT INTO files VALUES('/data/demo/docs/report-2.txt', 10, 2)", []).unwrap();
        conn.execute("INSERT INTO files VALUES('/data/demo/.rustcloud/report-secret.txt', 10, 3)", []).unwrap();
        conn.execute("INSERT INTO files VALUES('/data/demo/\u{041e}\u{0442}\u{0447}\u{0435}\u{0442}.pdf', 10, 4)", []).unwrap();
        conn.execute("INSERT INTO dirs VALUES('/data/demo/reports', 0, 1, 5)", []).unwrap();

        let (page1, more1, cur1) = search_index_db(&conn, "demo", root, "report", 2, 0, SearchOrder::default(), &MimeFilter::default());
        assert_eq!(page1.len(), 2);
        assert!(more1);
        assert_eq!(cur1, Some(2));
        // Folder comes first, `.rustcloud` is excluded
        assert_eq!(page1[0]["title"], "reports");
        assert_eq!(page1[0]["resourceType"], "collection");
        assert_eq!(page1[1]["title"], "report-1.txt");
        assert_eq!(page1[1]["resourceUrl"], "/remote.php/dav/files/demo/report-1.txt");
        assert_eq!(page1[1]["size"], 10);
        assert_eq!(page1[1]["mtime"], 1);
        assert!(page1[1]["fileId"].as_str().unwrap().parse::<u64>().is_ok());
        let (_, _, _, total, file_total) = search_index_db_page(
            &conn, "demo", root, "report", 2, 0, SearchOrder::default(), &MimeFilter::default(),
        );
        assert_eq!(total, 3);
        assert_eq!(file_total, 2);

        let (page2, more2, cur2) = search_index_db(&conn, "demo", root, "report", 2, 2, SearchOrder::default(), &MimeFilter::default());
        assert_eq!(page2.len(), 1);
        assert!(!more2);
        assert_eq!(cur2, None);
        assert_eq!(page2[0]["title"], "report-2.txt");

        // Cyrillic case-insensitive match
        let (cyr, _, _) = search_index_db(&conn, "demo", root, "\u{043e}\u{0442}\u{0447}\u{0435}\u{0442}", 10, 0, SearchOrder::default(), &MimeFilter::default());
        assert_eq!(cyr.len(), 1);
        assert_eq!(cyr[0]["title"], "\u{041e}\u{0442}\u{0447}\u{0435}\u{0442}.pdf");
    }

    #[test]
    fn test_wildcard_match_semantics() {
        assert!(wildcard_match("report*.txt", "report-1.txt"));
        assert!(wildcard_match("report*.txt", "report.txt"));
        assert!(wildcard_match("report-?.txt", "report-1.txt"));
        assert!(!wildcard_match("report-?.txt", "report-12.txt"));
        assert!(!wildcard_match("report-?.txt", "report-.txt"));
        assert!(wildcard_match("*.pdf", "\u{043e}\u{0442}\u{0447}\u{0435}\u{0442}.pdf"));
        assert!(wildcard_match("re?orts", "reports"));
        assert!(wildcard_match("*", "anything.at.all"));
        assert!(!wildcard_match("?", "ab"));
        assert!(wildcard_match("?", "\u{044f}"));
        // Mask matches the whole name, not a substring
        assert!(!wildcard_match("report", "my-report.txt"));
        assert!(wildcard_match("*report*", "my-report.txt"));
    }

    #[test]
    fn test_search_mask_and_plain_search_do_not_interfere() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE files(path TEXT PRIMARY KEY, size INTEGER NOT NULL, mtime INTEGER NOT NULL);
             CREATE TABLE dirs(path TEXT PRIMARY KEY, size INTEGER NOT NULL, nfiles INTEGER NOT NULL, maxmtime INTEGER NOT NULL);",
        )
        .unwrap();
        let root = Path::new("/data/demo");
        for p in [
            "/data/demo/report-1.txt",
            "/data/demo/report-12.txt",
            "/data/demo/report.txt",
            "/data/demo/docs/report-2.txt",
            "/data/demo/\u{041e}\u{0442}\u{0447}\u{0435}\u{0442}.pdf",
            "/data/demo/notes.txt",
            "/data/demo/.rustcloud/report-secret.txt",
        ] {
            conn.execute("INSERT INTO files VALUES(?1, 10, 1)", [p]).unwrap();
        }
        conn.execute("INSERT INTO dirs VALUES('/data/demo/reports', 0, 1, 5)", []).unwrap();
        let titles = |term: &str| -> Vec<String> {
            let (entries, _, _) = search_index_db(&conn, "demo", root, term, 100, 0, SearchOrder::default(), &MimeFilter::default());
            let mut t: Vec<String> = entries
                .iter()
                .map(|e| e["title"].as_str().unwrap().to_string())
                .collect();
            t.sort();
            t
        };

        // Plain substring search still works and is case-insensitive
        assert_eq!(titles("report"), vec!["report-1.txt", "report-12.txt", "report-2.txt", "report.txt", "reports"]);
        assert_eq!(titles("\u{043e}\u{0442}\u{0447}\u{0435}\u{0442}"), vec!["\u{041e}\u{0442}\u{0447}\u{0435}\u{0442}.pdf"]);

        // Masks match the whole name
        assert_eq!(titles("report*.txt"), vec!["report-1.txt", "report-12.txt", "report-2.txt", "report.txt"]);
        assert_eq!(titles("report-?.txt"), vec!["report-1.txt", "report-2.txt"]);
        assert_eq!(titles("report-??.txt"), vec!["report-12.txt"]);
        assert_eq!(titles("*.pdf"), vec!["\u{041e}\u{0442}\u{0447}\u{0435}\u{0442}.pdf"]);
        assert_eq!(titles("re?orts"), vec!["reports"]);
        assert_eq!(titles("notes.?xt"), vec!["notes.txt"]);
        assert_eq!(titles("notes.??xt"), Vec::<String>::new());
        // Hidden entries stay excluded even for a match-all mask
        let all = titles("*");
        assert!(!all.iter().any(|t| t.contains("secret")));
        assert!(all.contains(&"notes.txt".to_string()));
    }

    #[test]
    fn test_parse_search_order() {
        use super::{parse_search_order, SearchSortKey};
        // Nextcloud compatible: sortOrder=1 is SORT_DATE_DESC.
        let o = parse_search_order(Some(1), None, None);
        assert_eq!(o.key, SearchSortKey::Date);
        assert!(o.desc);
        // Extended parameters.
        let o = parse_search_order(None, Some("size".into()), Some("desc".into()));
        assert_eq!(o.key, SearchSortKey::Size);
        assert!(o.desc);
        let o = parse_search_order(None, Some("name".into()), None);
        assert_eq!(o.key, SearchSortKey::Name);
        assert!(!o.desc);
        let o = parse_search_order(None, Some("date".into()), Some("asc".into()));
        assert_eq!(o.key, SearchSortKey::Date);
        assert!(!o.desc);
        // Unknown values fall back to the default (name ascending).
        let o = parse_search_order(None, Some("bogus".into()), None);
        assert_eq!(o, SearchOrder::default());
        let o = parse_search_order(Some(2), None, None);
        assert_eq!(o, SearchOrder::default());
    }

    #[test]
    fn test_search_sorting_by_name_date_size_with_folders_first() {
        use super::{parse_search_order, SearchOrder, SearchSortKey};
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE files(path TEXT PRIMARY KEY, size INTEGER NOT NULL, mtime INTEGER NOT NULL);
             CREATE TABLE dirs(path TEXT PRIMARY KEY, size INTEGER NOT NULL, nfiles INTEGER NOT NULL, maxmtime INTEGER NOT NULL);",
        )
        .unwrap();
        let root = Path::new("/data/demo");
        conn.execute("INSERT INTO files VALUES('/data/demo/b.txt', 300, 100)", []).unwrap();
        conn.execute("INSERT INTO files VALUES('/data/demo/a.txt', 100, 300)", []).unwrap();
        conn.execute("INSERT INTO files VALUES('/data/demo/c.txt', 200, 200)", []).unwrap();
        conn.execute("INSERT INTO dirs VALUES('/data/demo/dir', 50, 1, 150)", []).unwrap();

        let titles = |order: SearchOrder| -> Vec<String> {
            let (entries, _, _) = search_index_db(&conn, "demo", root, "*", 100, 0, order, &MimeFilter::default());
            entries.iter().map(|e| e["title"].as_str().unwrap().to_string()).collect()
        };

        // Default: folder first, then name ascending.
        assert_eq!(titles(SearchOrder::default()), vec!["dir", "a.txt", "b.txt", "c.txt"]);
        // Name descending, folder still first.
        assert_eq!(
            titles(SearchOrder { key: SearchSortKey::Name, desc: true }),
            vec!["dir", "c.txt", "b.txt", "a.txt"]
        );
        // Nextcloud sortOrder=1: date descending.
        assert_eq!(
            titles(parse_search_order(Some(1), None, None)),
            vec!["dir", "a.txt", "c.txt", "b.txt"]
        );
        // Size ascending / descending.
        assert_eq!(
            titles(SearchOrder { key: SearchSortKey::Size, desc: false }),
            vec!["dir", "a.txt", "c.txt", "b.txt"]
        );
        assert_eq!(
            titles(SearchOrder { key: SearchSortKey::Size, desc: true }),
            vec!["dir", "b.txt", "c.txt", "a.txt"]
        );
        // Date ascending.
        assert_eq!(
            titles(SearchOrder { key: SearchSortKey::Date, desc: false }),
            vec!["dir", "b.txt", "c.txt", "a.txt"]
        );
    }

    #[test]
    fn test_search_mime_and_type_filters() {
        use super::MimeFilter;
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE files(path TEXT PRIMARY KEY, size INTEGER NOT NULL, mtime INTEGER NOT NULL);
             CREATE TABLE dirs(path TEXT PRIMARY KEY, size INTEGER NOT NULL, nfiles INTEGER NOT NULL, maxmtime INTEGER NOT NULL);",
        )
        .unwrap();
        let root = Path::new("/data/demo");
        for p in [
            "/data/demo/a.png",
            "/data/demo/b.pdf",
            "/data/demo/c.txt",
            "/data/demo/d.jpg",
            "/data/demo/noext",
        ] {
            conn.execute("INSERT INTO files VALUES(?1, 10, 1)", [p]).unwrap();
        }
        conn.execute("INSERT INTO dirs VALUES('/data/demo/dir', 0, 0, 1)", []).unwrap();

        let titles = |mime: MimeFilter| -> Vec<String> {
            let (entries, _, _) =
                search_index_db(&conn, "demo", root, "*", 100, 0, SearchOrder::default(), &mime);
            entries.iter().map(|e| e["title"].as_str().unwrap().to_string()).collect()
        };

        // Exact MIME, several values are OR-ed; folders do not match.
        assert_eq!(
            titles(MimeFilter { exact: vec!["image/png".into()], prefix: vec![] }),
            vec!["a.png"]
        );
        assert_eq!(
            titles(MimeFilter { exact: vec!["IMAGE/PNG".into()], prefix: vec![] }),
            vec!["a.png"]
        );
        assert_eq!(
            titles(MimeFilter {
                exact: vec!["image/png".into(), "application/pdf".into()],
                prefix: vec![],
            }),
            vec!["a.png", "b.pdf"]
        );
        // MIME prefix filter (NC type=...).
        assert_eq!(
            titles(MimeFilter { exact: vec![], prefix: vec!["image".into()] }),
            vec!["a.png", "d.jpg"]
        );
        assert_eq!(
            titles(MimeFilter { exact: vec![], prefix: vec!["text".into()] }),
            vec!["c.txt"]
        );
        // Unknown extensions fall back to application/octet-stream.
        assert_eq!(
            titles(MimeFilter { exact: vec![], prefix: vec!["application".into()] }),
            vec!["b.pdf", "noext"]
        );
        // Exact and prefix groups are AND-ed.
        assert_eq!(
            titles(MimeFilter { exact: vec!["image/png".into()], prefix: vec!["text".into()] }),
            Vec::<String>::new()
        );
        // Empty filter keeps everything, including the folder.
        assert_eq!(
            titles(MimeFilter::default()),
            vec!["dir", "a.png", "b.pdf", "c.txt", "d.jpg", "noext"]
        );
    }
}


/// GET /ocs/v{1,2}.php/apps/files_sharing/api/v1/shares — the user's share list (empty).

pub(crate) async fn shares_empty(State(state): State<AppState>, headers: HeaderMap, uri: Uri) -> Response {
    let Some(_) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    ocs_response(serde_json::json!([]), &headers, &uri)
}

/// GET .../apps/files_sharing/api/v1/sharees — search for share recipients (empty).

pub(crate) async fn sharees_empty(State(state): State<AppState>, headers: HeaderMap, uri: Uri) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    ocs_response(
        serde_json::json!({
            // Full set of keys as on the real server: clients
            // parse all arrays and fail on missing ones.
            "exact": {"users": [], "groups": [], "remotes": [],
                      "remote_groups": [], "emails": [], "circles": [], "rooms": []},
            "users": [{
                "label": user,
                "subline": "",
                "icon": "icon-user",
                "value": {"shareType": 0, "shareWith": user},
                "shareWithDisplayNameUnique": user,
                "status": {"status": "online", "message": null, "icon": null, "clearAt": null}
            }],
            "groups": [], "remotes": [], "remote_groups": [], "emails": [],
            "circles": [], "rooms": [], "lookup": []
        }),
        &headers,
        &uri,
    )
}

/// GET /ocs/v2.php/apps/user_status/api/v1/user_status — the user's current status.

pub(crate) async fn user_status(State(state): State<AppState>, headers: HeaderMap, uri: Uri) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    ocs_response(
        serde_json::json!({
            "userId": user,
            "message": null,
            "messageIsPredefined": false,
            "icon": null,
            "clearAt": null,
            "status": "online",
            "statusIsUserDefined": false
        }),
        &headers,
        &uri,
    )
}

/// GET/POST /ocs/v2.php/apps/activity/api/v2/activity/filter — activity feed.
/// We have no events, so we return an empty list (the client's "Favorites" screen).

pub(crate) async fn activity_empty(State(state): State<AppState>, headers: HeaderMap, uri: Uri) -> Response {
    let Some(_) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    ocs_response(serde_json::json!([]), &headers, &uri)
}

/// DELETE /ocs/v2.php/core/apppassword — the client revokes its app password on logout.

pub(crate) async fn apppassword_delete(State(state): State<AppState>, headers: HeaderMap, uri: Uri) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    crate::auth::revoke_app_password_by_header(&state, &user, &headers);
    ocs_response(serde_json::json!({}), &headers, &uri)
}

#[cfg(test)]
mod contract_tests {
    use super::*;

    #[tokio::test]
    async fn ocs_error_metadata_matches_http_status() {
        let headers = HeaderMap::new();
        let uri: Uri = "/ocs/v2.php/apps/files_sharing/api/v1/shares/99?format=json"
            .parse()
            .unwrap();
        let response = ocs_error("share not found", StatusCode::NOT_FOUND, &headers, &uri);
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["ocs"]["meta"]["status"], "error");
        assert_eq!(body["ocs"]["meta"]["statuscode"], 404);
        assert_eq!(body["ocs"]["meta"]["message"], "share not found");
    }

    #[tokio::test]
    async fn ocs_xml_error_also_matches_http_status() {
        let mut headers = HeaderMap::new();
        headers.insert("accept", "text/xml".parse().unwrap());
        let uri: Uri = "/ocs/v2.php/apps/files_sharing/api/v1/shares/99".parse().unwrap();
        let response = ocs_error("bad request", StatusCode::BAD_REQUEST, &headers, &uri);
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let body = String::from_utf8(body.to_vec()).unwrap();
        assert!(body.contains("<status>error</status>"));
        assert!(body.contains("<statuscode>400</statuscode>"));
    }
}

/// POST /ocs/v2.php/apps/notifications/api/v2/push — push token registration.
/// We can't send push, but a successful 200 stops the client's endless retries
/// (which it shows as a popup error).

pub(crate) async fn push_register(State(state): State<AppState>, headers: HeaderMap, uri: Uri) -> Response {
    let Some(_) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    ocs_response(serde_json::json!({}), &headers, &uri)
}
