//! Activity feed (analog of apps/activity): file events are written to the
//! activity table and served via the OCS Activity API v2
//! (/ocs/v2.php/apps/activity/api/v2/activity/{filter}).
use std::path::Path;

use axum::extract::{Query, State};
use axum::http::{HeaderMap, Uri};
use axum::response::Response;

use crate::index::path_str;
use crate::ocs::ocs_response;
use crate::state::AppState;

/// Log an event. object_path — FS path; object_id — fileid.
pub(crate) fn log(
    state: &AppState,
    user: &str,
    r#type: &str,
    subject: &str,
    object_path: &Path,
    object_id: u64,
) {
    let conn = state.db.lock().unwrap();
    let _ = conn.execute(
        "INSERT INTO activity(user, type, subject, object_name, object_path, object_id, ts)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        rusqlite::params![
            user,
            r#type,
            subject,
            object_path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            path_str(object_path),
            object_id as i64,
            chrono_now_secs(),
        ],
    );
    // Keep the feed from growing forever: keep the latest 5000 events per user.
    let _ = conn.execute(
        "DELETE FROM activity WHERE user = ?1 AND id NOT IN
         (SELECT id FROM activity WHERE user = ?1 ORDER BY id DESC LIMIT 5000)",
        [user],
    );
}

fn chrono_now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// RFC3339 UTC from unix seconds: "2026-12-17T06:00:00+00:00".
fn rfc3339(secs: i64) -> String {
    // Simple converter (days since epoch -> date, Howard Hinnant's algorithm).
    let days = secs.div_euclid(86400);
    let sod = secs.rem_euclid(86400);
    let (h, m, s) = (sod / 3600, (sod % 3600) / 60, sod % 60);
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mth = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if mth <= 2 { y + 1 } else { y };
    format!("{y:04}-{mth:02}-{d:02}T{h:02}:{m:02}:{s:02}+00:00")
}

/// GET /activity/api/v2/activity/{filter}?since=&limit=&object_id=&object_type=
/// Returns a JSON array of events; the X-Activity-Last-Given header carries the
/// id of the oldest served event (the client passes it as the next since).
pub(crate) async fn handler(
    State(state): State<AppState>,
    Query(q): Query<std::collections::HashMap<String, String>>,
    headers: HeaderMap,
    uri: Uri,
) -> Response {
    // The filter segment may be missing (plain GET /activity), so the path
    // is taken from the URI instead of a Path extractor.
    let rest = uri.path().rsplit('/').next().unwrap_or("all");
    let Some(user) = crate::auth::check_basic_auth(&headers, &state) else {
        return crate::auth::unauthorized();
    };
    // filter: all/by/self/files/... — we only have file events, no distinction.
    let _filter = rest.split('?').next().unwrap_or("all");
    let since: i64 = q.get("since").and_then(|v| v.parse().ok()).unwrap_or(0);
    let limit: i64 = q.get("limit").and_then(|v| v.parse().ok()).unwrap_or(50).clamp(1, 200);
    let object_filter = q.get("object_id").and_then(|v| v.parse::<i64>().ok());

    let conn = state.db.lock().unwrap();
    let mut sql = String::from(
        "SELECT id, type, subject, object_name, object_path, object_id, ts
         FROM activity WHERE user = ?1",
    );
    let mut params: Vec<Box<dyn rusqlite::ToSql>> = vec![Box::new(user.clone())];
    if since > 0 {
        // since = id of the last event served earlier; serve older ones.
        sql.push_str(" AND id < ?2");
        params.push(Box::new(since));
    }
    if let Some(oid) = object_filter {
        sql.push_str(&format!(" AND object_id = ?{}", params.len() + 1));
        params.push(Box::new(oid));
    }
    sql.push_str(&format!(
        " ORDER BY id DESC LIMIT ?{}",
        params.len() + 1
    ));
    params.push(Box::new(limit));

    let mut stmt = match conn.prepare(&sql) {
        Ok(s) => s,
        Err(_) => return ocs_response(serde_json::json!([]), &headers, &uri),
    };
    let refs: Vec<&dyn rusqlite::ToSql> = params.iter().map(|p| p.as_ref()).collect();
    let rows: Vec<(i64, String, String, String, String, i64, i64)> = stmt
        .query_map(refs.as_slice(), |r| {
            Ok((
                r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?,
            ))
        })
        .ok()
        .and_then(|it| it.collect::<Result<Vec<_>, _>>().ok())
        .unwrap_or_default();

    let last_given = rows.last().map(|r| r.0).unwrap_or(0);
    let items: Vec<serde_json::Value> = rows
        .iter()
        .filter_map(|(id, r#type, subject, name, path, oid, ts)| {
            // object_path is an internal FS path; the client gets a relative "/...".
            // Corrupt or cross-user records are skipped instead of being
            // returned as a successful event with an empty/misleading path.
            let rel = match crate::security::relative_user_path(&state, &user, Path::new(path)) {
                Some(rel) => rel,
                None => {
                    eprintln!("activity: refusing to return non-relative path for user={user}");
                    return None;
                }
            };
            let client_path = if rel.is_empty() { String::new() } else { format!("/{rel}")};
            Some(serde_json::json!({
                "activity_id": id,
                "type": r#type,
                "user": user,
                "subject": subject,
                "subject_rich": [subject, []],
                "message": "",
                "object_name": name,
                "object_type": "files",
                "objects": [{"id": oid, "type": "file", "name": name, "path": client_path}],
                "link": "",
                "icon": format!("/apps/files/img/{}", match r#type.as_str() {
                    "file_created" => "add-color.svg",
                    "file_deleted" => "delete-color.svg",
                    _ => "change.svg",
                }),
                "datetime": rfc3339(*ts),
            }))
        })
        .collect();

    let mut resp = ocs_response(serde_json::json!(items), &headers, &uri);
    resp.headers_mut()
        .insert("X-Activity-Last-Given", last_given.to_string().parse().unwrap());
    resp
}
