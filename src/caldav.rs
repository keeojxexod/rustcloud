//! CalDAV (Calendars VEVENT + Tasks VTODO) under /remote.php/dav/principals & /remote.php/dav/calendars.
use std::time::{SystemTime, UNIX_EPOCH};

use axum::body::Bytes;
use axum::extract::{Path as AxumPath, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use sha2::{Digest, Sha256};

use crate::auth::{check_basic_auth, unauthorized};
use crate::state::AppState;
use crate::util::xml_escape;

#[derive(Clone, Debug)]
struct CalendarRow {
    id: i64,
    owner: String,
    uri: String,
    displayname: String,
    color: String,
    components: String,
    cal_order: i64,
    ctag: i64,
}

#[derive(Clone, Debug)]
struct CalObjectRow {
    uri: String,
    ics_data: String,
    etag: String,
    component: String,
    dtstart: String,
    dtend: String,
    last_modified: i64,
}

pub(crate) fn ensure_calendars_schema(db: &rusqlite::Connection) {
    let _ = db.execute_batch(
        "CREATE TABLE IF NOT EXISTS calendars (
            id          INTEGER PRIMARY KEY AUTOINCREMENT,
            owner       TEXT NOT NULL,
            uri         TEXT NOT NULL,
            displayname TEXT NOT NULL,
            color       TEXT NOT NULL DEFAULT '#0082c9',
            components  TEXT NOT NULL DEFAULT 'VEVENT,VTODO',
            cal_order   INTEGER NOT NULL DEFAULT 0,
            ctag        INTEGER NOT NULL DEFAULT 1,
            UNIQUE(owner, uri)
        );
        CREATE TABLE IF NOT EXISTS cal_objects (
            id            INTEGER PRIMARY KEY AUTOINCREMENT,
            calendar_id   INTEGER NOT NULL,
            uri           TEXT NOT NULL,
            ics_data      TEXT NOT NULL,
            etag          TEXT NOT NULL,
            component     TEXT NOT NULL DEFAULT 'VEVENT',
            uid           TEXT NOT NULL DEFAULT '',
            summary       TEXT NOT NULL DEFAULT '',
            dtstart       TEXT NOT NULL DEFAULT '',
            dtend         TEXT NOT NULL DEFAULT '',
            status        TEXT NOT NULL DEFAULT '',
            last_modified INTEGER NOT NULL DEFAULT 0,
            UNIQUE(calendar_id, uri)
        );",
    );
}

pub(crate) fn db_init(state: &AppState) {
    let db = state.db.lock().unwrap();
    ensure_calendars_schema(&db);
}

fn ensure_default_calendar(db: &rusqlite::Connection, owner: &str) {
    ensure_calendars_schema(db);
    let count: i64 = db
        .query_row(
            "SELECT COUNT(*) FROM calendars WHERE owner = ?1",
            [owner],
            |r| r.get(0),
        )
        .unwrap_or(0);
    if count == 0 {
        let _ = db.execute(
            "INSERT OR IGNORE INTO calendars(owner, uri, displayname, color, components, cal_order, ctag)
             VALUES (?1, 'personal', 'Personal', '#0082c9', 'VEVENT,VTODO', 0, 1)",
            [owner],
        );
    }
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn compute_etag(data: &[u8]) -> String {
    let digest = Sha256::digest(data);
    let mut out = String::with_capacity(32);
    for b in &digest[..16] {
        use std::fmt::Write;
        let _ = write!(&mut out, "{:02x}", b);
    }
    out
}

fn dav_xml_resp(status: StatusCode, body: String) -> Response {
    let mut resp = (status, body).into_response();
    resp.headers_mut().insert(
        "Content-Type",
        HeaderValue::from_static("application/xml; charset=utf-8"),
    );
    resp.headers_mut().insert(
        "DAV",
        HeaderValue::from_static("1, 3, extended-mkcol, calendar-access"),
    );
    resp
}

fn caldav_multistatus(inner: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\
         <d:multistatus xmlns:d=\"DAV:\" xmlns:cal=\"urn:ietf:params:xml:ns:caldav\" \
         xmlns:cs=\"http://calendarserver.org/ns/\" xmlns:ic=\"http://apple.com/ns/ical/\" \
         xmlns:oc=\"http://owncloud.org/ns\">{inner}</d:multistatus>"
    )
}

fn depth_header(headers: &HeaderMap) -> &str {
    headers
        .get("depth")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("1")
}

fn extract_xml_tag_value(xml: &str, local_name: &str) -> Option<String> {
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

fn extract_all_hrefs(xml: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some(idx) = rest.find("href>") {
        let after = &rest[idx + "href>".len()..];
        if let Some(end) = after.find("</") {
            let href = after[..end].trim();
            if !href.is_empty() {
                out.push(href.to_string());
            }
            rest = &after[end..];
        } else {
            break;
        }
    }
    out
}

fn extract_comp_filters(xml: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some(idx) = rest.find("comp-filter") {
        let after = &rest[idx..];
        let tag_end = match after.find('>') {
            Some(i) => i,
            None => break,
        };
        let attrs = &after[..tag_end];
        if let Some(nidx) = attrs.find("name=") {
            let q = &attrs[nidx + 5..];
            let quote = q.chars().next().unwrap_or('"');
            if quote == '"' || quote == '\'' {
                if let Some(end_q) = q[1..].find(quote) {
                    let val = q[1..1 + end_q].to_ascii_uppercase();
                    if val != "VCALENDAR" {
                        out.push(val);
                    }
                }
            }
        }
        rest = &after[tag_end + 1..];
    }
    out
}

/// Unfold RFC 5545 iCalendar lines and extract component type (`VEVENT`/`VTODO`), `UID`,
/// `SUMMARY`, `DTSTART`, `DTEND`/`DUE`, `STATUS`.
fn parse_ics_metadata(ics: &str) -> (String, String, String, String, String, String) {
    let unfolded = ics.replace("\r\n ", "").replace("\r\n\t", "").replace("\n ", "").replace("\n\t", "");
    let mut component = String::new();
    let mut uid = String::new();
    let mut summary = String::new();
    let mut dtstart = String::new();
    let mut dtend = String::new();
    let mut status = String::new();

    for line in unfolded.lines() {
        let l = line.trim();
        if let Some(c) = l.strip_prefix("BEGIN:") {
            let c_up = c.trim().to_ascii_uppercase();
            if component.is_empty() && matches!(c_up.as_str(), "VEVENT" | "VTODO" | "VJOURNAL") {
                component = c_up;
            }
            continue;
        }
        let Some((key_part, val)) = l.split_once(':') else {
            continue;
        };
        let key = key_part.split(';').next().unwrap_or("").trim().to_ascii_uppercase();
        let val = val.trim().to_string();
        match key.as_str() {
            "UID" if uid.is_empty() => uid = val,
            "SUMMARY" if summary.is_empty() => summary = val,
            "DTSTART" if dtstart.is_empty() => dtstart = val,
            "DTEND" | "DUE" if dtend.is_empty() => dtend = val,
            "STATUS" if status.is_empty() => status = val,
            _ => {}
        }
    }
    if component.is_empty() {
        component = "VEVENT".to_string();
    }
    (component, uid, summary, dtstart, dtend, status)
}

/// `POST /apps/calendar/v1/autocompletion/attendee` — attendee search stub for Nextcloud Calendar app.
pub(crate) async fn attendee_autocomplete(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Response {
    if check_basic_auth(&headers, &state).is_none() {
        return unauthorized();
    }
    axum::Json(serde_json::json!([])).into_response()
}

/// `/.well-known/caldav` -> 301 redirect to `/remote.php/dav/`.
pub(crate) async fn well_known_caldav() -> Response {
    (
        StatusCode::MOVED_PERMANENTLY,
        [("Location", "/remote.php/dav/")],
    )
        .into_response()
}

/// `PROPFIND /remote.php/dav/` (service discovery).
pub(crate) fn propfind_dav_root(user: &str) -> Response {
    let u = xml_escape(user);
    let inner = format!(
        "<d:response><d:href>/remote.php/dav/</d:href>\
         <d:propstat><d:prop>\
         <d:resourcetype><d:collection/></d:resourcetype>\
         <d:current-user-principal><d:href>/remote.php/dav/principals/users/{u}/</d:href></d:current-user-principal>\
         <cal:calendar-home-set><d:href>/remote.php/dav/calendars/{u}/</d:href></cal:calendar-home-set>\
         </d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>"
    );
    dav_xml_resp(StatusCode::MULTI_STATUS, caldav_multistatus(&inner))
}

/// `/remote.php/dav/principals/users/{*rest}`
pub(crate) async fn principals_handler(
    State(state): State<AppState>,
    method: Method,
    headers: HeaderMap,
    AxumPath(rest): AxumPath<String>,
) -> Response {
    if method == Method::OPTIONS {
        let mut resp = StatusCode::OK.into_response();
        resp.headers_mut().insert(
            "Allow",
            HeaderValue::from_static("OPTIONS, PROPFIND"),
        );
        resp.headers_mut().insert(
            "DAV",
            HeaderValue::from_static("1, 3, extended-mkcol, calendar-access"),
        );
        return resp;
    }
    let Some(auth_user) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    let target_user = rest.trim_matches('/').split('/').next().unwrap_or("");
    if target_user != auth_user {
        return StatusCode::FORBIDDEN.into_response();
    }
    if method.as_str() != "PROPFIND" {
        return StatusCode::METHOD_NOT_ALLOWED.into_response();
    }
    let u = xml_escape(&auth_user);
    let inner = format!(
        "<d:response><d:href>/remote.php/dav/principals/users/{u}/</d:href>\
         <d:propstat><d:prop>\
         <d:resourcetype><d:principal/></d:resourcetype>\
         <d:displayname>{u}</d:displayname>\
         <cs:email-address>{u}@fake.local</cs:email-address>\
         <d:current-user-principal><d:href>/remote.php/dav/principals/users/{u}/</d:href></d:current-user-principal>\
         <cal:calendar-home-set><d:href>/remote.php/dav/calendars/{u}/</d:href></cal:calendar-home-set>\
         </d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>"
    );
    dav_xml_resp(StatusCode::MULTI_STATUS, caldav_multistatus(&inner))
}

fn calendar_prop_response(cal: &CalendarRow) -> String {
    let u = xml_escape(&cal.owner);
    let uri = xml_escape(&cal.uri);
    let name = xml_escape(&cal.displayname);
    let color = xml_escape(&cal.color);
    let comps: String = cal
        .components
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|c| format!("<cal:comp name=\"{}\"/>", xml_escape(c)))
        .collect();
    format!(
        "<d:response><d:href>/remote.php/dav/calendars/{u}/{uri}/</d:href>\
         <d:propstat><d:prop>\
         <d:resourcetype><d:collection/><cal:calendar/></d:resourcetype>\
         <d:displayname>{name}</d:displayname>\
         <cs:getctag>{}</cs:getctag>\
         <d:sync-token>http://sabre.io/ns/sync/{}</d:sync-token>\
         <ic:calendar-color>{color}</ic:calendar-color>\
         <ic:calendar-order>{}</ic:calendar-order>\
         <cal:supported-calendar-component-set>{comps}</cal:supported-calendar-component-set>\
         <d:current-user-privilege-set>\
           <d:privilege><d:read/></d:privilege>\
           <d:privilege><d:write/></d:privilege>\
           <d:privilege><d:write-content/></d:privilege>\
           <d:privilege><d:bind/></d:privilege>\
           <d:privilege><d:unbind/></d:privilege>\
         </d:current-user-privilege-set>\
         </d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>",
        cal.ctag, cal.ctag, cal.cal_order
    )
}

fn load_calendars(db: &rusqlite::Connection, owner: &str) -> Vec<CalendarRow> {
    ensure_default_calendar(db, owner);
    let mut out = Vec::new();
    if let Ok(mut stmt) = db.prepare(
        "SELECT id, owner, uri, displayname, color, components, cal_order, ctag
         FROM calendars WHERE owner = ?1 ORDER BY cal_order, id",
    ) {
        if let Ok(rows) = stmt.query_map([owner], |r| {
            Ok(CalendarRow {
                id: r.get(0)?,
                owner: r.get(1)?,
                uri: r.get(2)?,
                displayname: r.get(3)?,
                color: r.get(4)?,
                components: r.get(5)?,
                cal_order: r.get(6)?,
                ctag: r.get(7)?,
            })
        }) {
            out.extend(rows.flatten());
        }
    }
    out
}

fn load_calendar(db: &rusqlite::Connection, owner: &str, uri: &str) -> Option<CalendarRow> {
    ensure_default_calendar(db, owner);
    db.query_row(
        "SELECT id, owner, uri, displayname, color, components, cal_order, ctag
         FROM calendars WHERE owner = ?1 AND uri = ?2",
        rusqlite::params![owner, uri],
        |r| {
            Ok(CalendarRow {
                id: r.get(0)?,
                owner: r.get(1)?,
                uri: r.get(2)?,
                displayname: r.get(3)?,
                color: r.get(4)?,
                components: r.get(5)?,
                cal_order: r.get(6)?,
                ctag: r.get(7)?,
            })
        },
    )
    .ok()
}

fn load_cal_objects(db: &rusqlite::Connection, calendar_id: i64) -> Vec<CalObjectRow> {
    let mut out = Vec::new();
    if let Ok(mut stmt) = db.prepare(
        "SELECT uri, ics_data, etag, component, dtstart, dtend, last_modified
         FROM cal_objects WHERE calendar_id = ?1 ORDER BY id",
    ) {
        if let Ok(rows) = stmt.query_map([calendar_id], |r| {
            Ok(CalObjectRow {
                uri: r.get(0)?,
                ics_data: r.get(1)?,
                etag: r.get(2)?,
                component: r.get(3)?,
                dtstart: r.get(4)?,
                dtend: r.get(5)?,
                last_modified: r.get(6)?,
            })
        }) {
            out.extend(rows.flatten());
        }
    }
    out
}

fn safe_cal_segment(seg: &str) -> bool {
    !seg.is_empty() && !seg.contains('/') && !seg.contains('\\') && seg != "." && seg != ".."
}

/// `/remote.php/dav/calendars/{*rest}`
pub(crate) async fn calendars_handler(
    State(state): State<AppState>,
    method: Method,
    headers: HeaderMap,
    AxumPath(rest): AxumPath<String>,
    body: Bytes,
) -> Response {
    if method == Method::OPTIONS {
        let mut resp = StatusCode::OK.into_response();
        resp.headers_mut().insert(
            "Allow",
            HeaderValue::from_static("OPTIONS, GET, HEAD, PUT, DELETE, PROPFIND, PROPPATCH, MKCOL, MKCALENDAR, REPORT"),
        );
        resp.headers_mut().insert(
            "DAV",
            HeaderValue::from_static("1, 3, extended-mkcol, calendar-access"),
        );
        return resp;
    }

    let Some(auth_user) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };

    let parts: Vec<&str> = rest
        .trim_matches('/')
        .split('/')
        .filter(|s| !s.is_empty())
        .collect();
    let Some(&target_user) = parts.first() else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if target_user != auth_user {
        return StatusCode::FORBIDDEN.into_response();
    }

    let m = method.as_str();
    match parts.len() {
        // 1) Calendar home: /remote.php/dav/calendars/{user}/
        1 => {
            if m != "PROPFIND" {
                return StatusCode::METHOD_NOT_ALLOWED.into_response();
            }
            let db = state.db.lock().unwrap();
            let cals = load_calendars(&db, &auth_user);
            let u = xml_escape(&auth_user);
            let mut inner = format!(
                "<d:response><d:href>/remote.php/dav/calendars/{u}/</d:href>\
                 <d:propstat><d:prop>\
                 <d:resourcetype><d:collection/></d:resourcetype>\
                 <d:displayname>{u}</d:displayname>\
                 </d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>"
            );
            if depth_header(&headers) != "0" {
                for cal in &cals {
                    inner.push_str(&calendar_prop_response(cal));
                }
            }
            dav_xml_resp(StatusCode::MULTI_STATUS, caldav_multistatus(&inner))
        }

        // 2) Specific calendar collection: /remote.php/dav/calendars/{user}/{cal_uri}/
        2 => {
            let cal_uri = parts[1];
            if !safe_cal_segment(cal_uri) {
                return StatusCode::BAD_REQUEST.into_response();
            }
            match m {
                "MKCALENDAR" | "MKCOL" => {
                    let b = String::from_utf8_lossy(&body);
                    let displayname = extract_xml_tag_value(&b, "displayname")
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| cal_uri.to_string());
                    let color = extract_xml_tag_value(&b, "calendar-color")
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| "#0082c9".to_string());
                    let mut comps = Vec::new();
                    if b.contains("VEVENT") {
                        comps.push("VEVENT");
                    }
                    if b.contains("VTODO") {
                        comps.push("VTODO");
                    }
                    let components = if comps.is_empty() {
                        "VEVENT,VTODO".to_string()
                    } else {
                        comps.join(",")
                    };
                    let db = state.db.lock().unwrap();
                    ensure_default_calendar(&db, &auth_user);
                    let exists: bool = db
                        .query_row(
                            "SELECT 1 FROM calendars WHERE owner = ?1 AND uri = ?2",
                            rusqlite::params![&auth_user, cal_uri],
                            |_| Ok(true),
                        )
                        .unwrap_or(false);
                    if exists {
                        return StatusCode::METHOD_NOT_ALLOWED.into_response();
                    }
                    if db
                        .execute(
                            "INSERT INTO calendars(owner, uri, displayname, color, components, cal_order, ctag)
                             VALUES (?1, ?2, ?3, ?4, ?5, 1, 1)",
                            rusqlite::params![&auth_user, cal_uri, &displayname, &color, &components],
                        )
                        .is_err()
                    {
                        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
                    }
                    StatusCode::CREATED.into_response()
                }
                "PROPPATCH" => {
                    let b = String::from_utf8_lossy(&body);
                    let db = state.db.lock().unwrap();
                    let Some(cal) = load_calendar(&db, &auth_user, cal_uri) else {
                        return StatusCode::NOT_FOUND.into_response();
                    };
                    if let Some(dn) = extract_xml_tag_value(&b, "displayname").filter(|s| !s.is_empty()) {
                        let _ = db.execute(
                            "UPDATE calendars SET displayname = ?1, ctag = ctag + 1 WHERE id = ?2",
                            rusqlite::params![dn, cal.id],
                        );
                    }
                    if let Some(c) = extract_xml_tag_value(&b, "calendar-color").filter(|s| !s.is_empty()) {
                        let _ = db.execute(
                            "UPDATE calendars SET color = ?1, ctag = ctag + 1 WHERE id = ?2",
                            rusqlite::params![c, cal.id],
                        );
                    }
                    if let Some(ord) = extract_xml_tag_value(&b, "calendar-order").and_then(|s| s.parse::<i64>().ok()) {
                        let _ = db.execute(
                            "UPDATE calendars SET cal_order = ?1 WHERE id = ?2",
                            rusqlite::params![ord, cal.id],
                        );
                    }
                    let updated = load_calendar(&db, &auth_user, cal_uri).unwrap_or(cal);
                    dav_xml_resp(StatusCode::MULTI_STATUS, caldav_multistatus(&calendar_prop_response(&updated)))
                }
                "DELETE" => {
                    let db = state.db.lock().unwrap();
                    let Some(cal) = load_calendar(&db, &auth_user, cal_uri) else {
                        return StatusCode::NOT_FOUND.into_response();
                    };
                    let _ = db.execute("DELETE FROM cal_objects WHERE calendar_id = ?1", [cal.id]);
                    let _ = db.execute("DELETE FROM calendars WHERE id = ?1", [cal.id]);
                    StatusCode::NO_CONTENT.into_response()
                }
                "PROPFIND" => {
                    let db = state.db.lock().unwrap();
                    let Some(cal) = load_calendar(&db, &auth_user, cal_uri) else {
                        return StatusCode::NOT_FOUND.into_response();
                    };
                    let mut inner = calendar_prop_response(&cal);
                    if depth_header(&headers) != "0" {
                        let u = xml_escape(&auth_user);
                        let cu = xml_escape(&cal.uri);
                        for obj in load_cal_objects(&db, cal.id) {
                            let ou = xml_escape(&obj.uri);
                            inner.push_str(&format!(
                                "<d:response><d:href>/remote.php/dav/calendars/{u}/{cu}/{ou}</d:href>\
                                 <d:propstat><d:prop>\
                                 <d:getetag>\"{}</d:getetag>\
                                 <d:getcontenttype>text/calendar; charset=utf-8</d:getcontenttype>\
                                 <d:getcontentlength>{}</d:getcontentlength>\
                                 </d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>",
                                xml_escape(&obj.etag),
                                obj.ics_data.len()
                            ));
                        }
                    }
                    dav_xml_resp(StatusCode::MULTI_STATUS, caldav_multistatus(&inner))
                }
                "REPORT" => {
                    let db = state.db.lock().unwrap();
                    let Some(cal) = load_calendar(&db, &auth_user, cal_uri) else {
                        return StatusCode::NOT_FOUND.into_response();
                    };
                    let b = String::from_utf8_lossy(&body);
                    let objects = load_cal_objects(&db, cal.id);
                    let u = xml_escape(&auth_user);
                    let cu = xml_escape(&cal.uri);
                    let mut inner = String::new();

                    if b.contains("calendar-multiget") {
                        let hrefs = extract_all_hrefs(&b);
                        for obj in &objects {
                            let obj_href = format!("/remote.php/dav/calendars/{auth_user}/{}/{}", cal.uri, obj.uri);
                            let matched = hrefs.iter().any(|h| {
                                h == &obj_href || h.ends_with(&format!("/{}", obj.uri))
                            });
                            if matched {
                                inner.push_str(&format!(
                                    "<d:response><d:href>/remote.php/dav/calendars/{u}/{cu}/{}</d:href>\
                                     <d:propstat><d:prop>\
                                     <d:getetag>\"{}\"</d:getetag>\
                                     <cal:calendar-data>{}</cal:calendar-data>\
                                     </d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>",
                                    xml_escape(&obj.uri),
                                    xml_escape(&obj.etag),
                                    xml_escape(&obj.ics_data)
                                ));
                            }
                        }
                    } else if b.contains("sync-collection") {
                        for obj in &objects {
                            inner.push_str(&format!(
                                "<d:response><d:href>/remote.php/dav/calendars/{u}/{cu}/{}</d:href>\
                                 <d:propstat><d:prop>\
                                 <d:getetag>\"{}\"</d:getetag>\
                                 <d:getcontenttype>text/calendar; charset=utf-8</d:getcontenttype>\
                                 </d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>",
                                xml_escape(&obj.uri),
                                xml_escape(&obj.etag),
                            ));
                        }
                        inner.push_str(&format!(
                            "<d:sync-token>http://sabre.io/ns/sync/{}</d:sync-token>",
                            cal.ctag
                        ));
                    } else {
                        // calendar-query (optional comp-filter: VEVENT / VTODO)
                        let filters = extract_comp_filters(&b);
                        for obj in &objects {
                            let comp_ok = filters.is_empty()
                                || filters.iter().any(|f| f.eq_ignore_ascii_case(&obj.component));
                            if comp_ok {
                                let _ = (&obj.dtstart, &obj.dtend, obj.last_modified);
                                inner.push_str(&format!(
                                    "<d:response><d:href>/remote.php/dav/calendars/{u}/{cu}/{}</d:href>\
                                     <d:propstat><d:prop>\
                                     <d:getetag>\"{}\"</d:getetag>\
                                     <cal:calendar-data>{}</cal:calendar-data>\
                                     </d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>",
                                    xml_escape(&obj.uri),
                                    xml_escape(&obj.etag),
                                    xml_escape(&obj.ics_data)
                                ));
                            }
                        }
                    }
                    dav_xml_resp(StatusCode::MULTI_STATUS, caldav_multistatus(&inner))
                }
                _ => StatusCode::METHOD_NOT_ALLOWED.into_response(),
            }
        }

        // 3) Calendar/Task object (.ics): /remote.php/dav/calendars/{user}/{cal_uri}/{obj_uri}
        3 => {
            let cal_uri = parts[1];
            let obj_uri = parts[2];
            if !safe_cal_segment(cal_uri) || !safe_cal_segment(obj_uri) {
                return StatusCode::BAD_REQUEST.into_response();
            }
            let db = state.db.lock().unwrap();
            let Some(cal) = load_calendar(&db, &auth_user, cal_uri) else {
                return StatusCode::NOT_FOUND.into_response();
            };
            match m {
                "GET" | "HEAD" => {
                    let obj = db.query_row(
                        "SELECT ics_data, etag FROM cal_objects WHERE calendar_id = ?1 AND uri = ?2",
                        rusqlite::params![cal.id, obj_uri],
                        |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
                    );
                    let Ok((ics, etag)) = obj else {
                        return StatusCode::NOT_FOUND.into_response();
                    };
                    let mut resp = if m == "HEAD" {
                        StatusCode::OK.into_response()
                    } else {
                        (StatusCode::OK, ics).into_response()
                    };
                    resp.headers_mut().insert(
                        "Content-Type",
                        HeaderValue::from_static("text/calendar; charset=utf-8"),
                    );
                    if let Ok(v) = HeaderValue::from_str(&format!("\"{etag}\"")) {
                        resp.headers_mut().insert("ETag", v);
                    }
                    resp
                }
                "PUT" => {
                    let ics_str = match std::str::from_utf8(&body) {
                        Ok(s) if !s.trim().is_empty() => s.to_string(),
                        _ => return StatusCode::BAD_REQUEST.into_response(),
                    };
                    let etag = compute_etag(ics_str.as_bytes());
                    let (component, uid, summary, dtstart, dtend, status) = parse_ics_metadata(&ics_str);
                    let existed: bool = db
                        .query_row(
                            "SELECT 1 FROM cal_objects WHERE calendar_id = ?1 AND uri = ?2",
                            rusqlite::params![cal.id, obj_uri],
                            |_| Ok(true),
                        )
                        .unwrap_or(false);
                    if db
                        .execute(
                            "INSERT OR REPLACE INTO cal_objects
                             (calendar_id, uri, ics_data, etag, component, uid, summary, dtstart, dtend, status, last_modified)
                             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                            rusqlite::params![
                                cal.id,
                                obj_uri,
                                &ics_str,
                                &etag,
                                &component,
                                &uid,
                                &summary,
                                &dtstart,
                                &dtend,
                                &status,
                                now_secs()
                            ],
                        )
                        .is_err()
                    {
                        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
                    }
                    let _ = db.execute(
                        "UPDATE calendars SET ctag = ctag + 1 WHERE id = ?1",
                        [cal.id],
                    );
                    let mut resp = if existed {
                        StatusCode::NO_CONTENT.into_response()
                    } else {
                        StatusCode::CREATED.into_response()
                    };
                    if let Ok(v) = HeaderValue::from_str(&format!("\"{etag}\"")) {
                        resp.headers_mut().insert("ETag", v);
                    }
                    resp
                }
                "DELETE" => {
                    let deleted = db
                        .execute(
                            "DELETE FROM cal_objects WHERE calendar_id = ?1 AND uri = ?2",
                            rusqlite::params![cal.id, obj_uri],
                        )
                        .unwrap_or(0);
                    if deleted == 0 {
                        return StatusCode::NOT_FOUND.into_response();
                    }
                    let _ = db.execute(
                        "UPDATE calendars SET ctag = ctag + 1 WHERE id = ?1",
                        [cal.id],
                    );
                    StatusCode::NO_CONTENT.into_response()
                }
                _ => StatusCode::METHOD_NOT_ALLOWED.into_response(),
            }
        }
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::Arc;

    fn test_state(tag: &str) -> (AppState, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!(
            "rustcloud-caldav-{tag}-{}",
            now_secs()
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
        db_init(&state);
        (state, dir)
    }

    fn auth_hdr(user: &str) -> HeaderMap {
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
    async fn caldav_events_tasks_and_isolation() {
        let (state, dir) = test_state("crud");

        // 1. Principal discovery
        let p = principals_handler(
            State(state.clone()),
            Method::from_bytes(b"PROPFIND").unwrap(),
            auth_hdr("alice"),
            AxumPath("alice/".into()),
        )
        .await;
        assert_eq!(p.status(), StatusCode::MULTI_STATUS);
        let p_xml = String::from_utf8(axum::body::to_bytes(p.into_body(), 65536).await.unwrap().to_vec()).unwrap();
        assert!(p_xml.contains("/remote.php/dav/calendars/alice/"));

        // 2. Default calendar exists in calendar home
        let home = calendars_handler(
            State(state.clone()),
            Method::from_bytes(b"PROPFIND").unwrap(),
            auth_hdr("alice"),
            AxumPath("alice/".into()),
            Bytes::new(),
        )
        .await;
        assert_eq!(home.status(), StatusCode::MULTI_STATUS);
        let home_xml = String::from_utf8(axum::body::to_bytes(home.into_body(), 65536).await.unwrap().to_vec()).unwrap();
        assert!(home_xml.contains("/remote.php/dav/calendars/alice/personal/"));

        // 3. Cross-user access is forbidden
        let bob_try = calendars_handler(
            State(state.clone()),
            Method::from_bytes(b"PROPFIND").unwrap(),
            auth_hdr("bob"),
            AxumPath("alice/personal/".into()),
            Bytes::new(),
        )
        .await;
        assert_eq!(bob_try.status(), StatusCode::FORBIDDEN);

        // 4. PUT VEVENT and VTODO into personal calendar
        let vevent = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:ev-1\r\nSUMMARY:Team sync\r\nDTSTART:20261226T100000Z\r\nDTEND:20261226T110000Z\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
        let vtodo = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VTODO\r\nUID:todo-1\r\nSUMMARY:Buy milk\r\nSTATUS:NEEDS-ACTION\r\nEND:VTODO\r\nEND:VCALENDAR\r\n";
        let r_ev = calendars_handler(
            State(state.clone()),
            Method::PUT,
            auth_hdr("alice"),
            AxumPath("alice/personal/ev-1.ics".into()),
            Bytes::from_static(vevent.as_bytes()),
        )
        .await;
        assert_eq!(r_ev.status(), StatusCode::CREATED);

        let r_td = calendars_handler(
            State(state.clone()),
            Method::PUT,
            auth_hdr("alice"),
            AxumPath("alice/personal/todo-1.ics".into()),
            Bytes::from_static(vtodo.as_bytes()),
        )
        .await;
        assert_eq!(r_td.status(), StatusCode::CREATED);

        // 5. REPORT calendar-query filtering only VTODO
        let rep_todo = calendars_handler(
            State(state.clone()),
            Method::from_bytes(b"REPORT").unwrap(),
            auth_hdr("alice"),
            AxumPath("alice/personal/".into()),
            Bytes::from_static(br#"<cal:calendar-query xmlns:d="DAV:" xmlns:cal="urn:ietf:params:xml:ns:caldav"><cal:filter><cal:comp-filter name="VCALENDAR"><cal:comp-filter name="VTODO"/></cal:comp-filter></cal:filter></cal:calendar-query>"#),
        )
        .await;
        assert_eq!(rep_todo.status(), StatusCode::MULTI_STATUS);
        let rep_xml = String::from_utf8(axum::body::to_bytes(rep_todo.into_body(), 65536).await.unwrap().to_vec()).unwrap();
        assert!(rep_xml.contains("Buy milk"));
        assert!(!rep_xml.contains("Team sync"));

        // 6. GET VEVENT and DELETE VTODO
        let get_ev = calendars_handler(
            State(state.clone()),
            Method::GET,
            auth_hdr("alice"),
            AxumPath("alice/personal/ev-1.ics".into()),
            Bytes::new(),
        )
        .await;
        assert_eq!(get_ev.status(), StatusCode::OK);
        let del_td = calendars_handler(
            State(state.clone()),
            Method::DELETE,
            auth_hdr("alice"),
            AxumPath("alice/personal/todo-1.ics".into()),
            Bytes::new(),
        )
        .await;
        assert_eq!(del_td.status(), StatusCode::NO_CONTENT);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
