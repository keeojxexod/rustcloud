use super::*;

fn iso8601_utc(ts: i64) -> String {
    let secs = ts.max(0);
    let days = secs / 86400;
    let rem = secs % 86400;
    let h = rem / 3600;
    let m = (rem % 3600) / 60;
    let s = rem % 60;
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mo = mp + if mp < 10 { 3 } else { -9 };
    let yr = y + if mo <= 2 { 1 } else { 0 };
    format!("{yr:04}-{mo:02}-{d:02}T{h:02}:{m:02}:{s:02}+00:00")
}


pub async fn notifications_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    let base = crate::util::public_base_url(&state, &headers, &uri);
    let base = base.trim_end_matches('/');
    let res = with_db(&state, |conn| {
        let mut stmt = conn.prepare(
            "SELECT id, room_token, message_id, subject, message, ts, link
             FROM talk_notifications
             WHERE user_id = ?1
             ORDER BY id DESC
             LIMIT 50",
        )?;
        let rows: Vec<Value> = stmt
            .query_map(params![user], |r| {
                let id: i64 = r.get(0)?;
                let tok: String = r.get(1)?;
                let mid: i64 = r.get(2)?;
                let subj: String = r.get(3)?;
                let msg: String = r.get(4)?;
                let ts: i64 = r.get(5)?;
                let link: String = r.get(6)?;
                let dt = iso8601_utc(ts);
                Ok(json!({
                    "notification_id": id,
                    "app": "spreed",
                    "user": user,
                    "datetime": dt,
                    "object_type": "chat",
                    "object_id": format!("{tok}/{mid}"),
                    "subject": format!("{subj} sent a message"),
                    "message": msg,
                    "link": link,
                    "icon": format!("{base}/apps/files/img/app.svg"),
                    "actions": []
                }))
            })?
            .filter_map(Result::ok)
            .collect();
        Ok(Value::Array(rows))
    });
    match res {
        Ok(data) => ocs_response(data, &headers, &uri),
        Err(e) => ocs_error(&e, StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
    }
}


pub async fn notifications_delete_all(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    let _ = with_db(&state, |conn| {
        conn.execute("DELETE FROM talk_notifications WHERE user_id = ?1", params![user])?;
        Ok(())
    });
    ocs_response(json!([]), &headers, &uri)
}


pub async fn notifications_delete_one(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
    Path(nid): Path<i64>,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    let _ = with_db(&state, |conn| {
        conn.execute(
            "DELETE FROM talk_notifications WHERE id = ?1 AND user_id = ?2",
            params![nid, user],
        )?;
        Ok(())
    });
    ocs_response(json!([]), &headers, &uri)
}


