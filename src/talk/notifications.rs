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
                let (obj_type, obj_id, full_subj, subj_rich, subj_params, actions) = if mid == 0 {
                    let caller = subj.strip_suffix(" is calling").unwrap_or(&subj);
                    let call_url = format!("{base}/index.php/call/{tok}");
                    let icon_url = format!("{base}/ocs/v2.php/apps/spreed/api/v1/room/{tok}/avatar");
                    let (rtype, rdisp): (i64, String) = conn
                        .query_row(
                            "SELECT room_type, display_name FROM talk_rooms WHERE token = ?1",
                            params![tok],
                            |r| Ok((r.get(0)?, r.get(1)?)),
                        )
                        .unwrap_or((ROOM_TYPE_ONE_TO_ONE, caller.to_string()));
                    let (call_type, call_name) = if rtype == ROOM_TYPE_ONE_TO_ONE {
                        ("one2one", caller.to_string())
                    } else if rtype == ROOM_TYPE_PUBLIC {
                        ("public", if rdisp.is_empty() { caller.to_string() } else { rdisp })
                    } else {
                        ("group", if rdisp.is_empty() { caller.to_string() } else { rdisp })
                    };
                    (
                        "call".to_string(),
                        tok.clone(),
                        format!("{caller} would like to talk with you"),
                        "{user} would like to talk with you".to_string(),
                        json!({
                            "user": { "type": "user", "id": caller, "name": caller },
                            "call": {
                                "type": "call",
                                "id": tok,
                                "name": call_name,
                                "call-type": call_type,
                                "icon-url": icon_url
                            }
                        }),
                        json!([{
                            "label": "Answer call",
                            "link": call_url,
                            "type": "WEB",
                            "primary": true
                        }]),
                    )
                } else {
                    (
                        "chat".to_string(),
                        format!("{tok}/{mid}"),
                        format!("{subj} sent a message"),
                        format!("{subj} sent a message"),
                        json!({}),
                        json!([]),
                    )
                };
                Ok(json!({
                    "notification_id": id,
                    "app": "spreed",
                    "user": user,
                    "datetime": dt,
                    "object_type": obj_type,
                    "object_id": obj_id,
                    "subject": full_subj,
                    "subjectRich": subj_rich,
                    "subjectRichParameters": subj_params,
                    "message": msg,
                    "messageRich": msg,
                    "messageRichParameters": {},
                    "link": link,
                    "icon": format!("{base}/apps/files/img/app.svg"),
                    "shouldNotify": true,
                    "actions": actions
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


pub async fn notifications_get_one(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
    Path(nid): Path<i64>,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    let base = crate::util::public_base_url(&state, &headers, &uri);
    let res = with_db(&state, |conn| {
        let row = if nid == 0 {
            conn.query_row(
                "SELECT id, room_token, message_id, subject, message, ts, link
                 FROM talk_notifications
                 WHERE user_id = ?1 AND message_id = 0
                 ORDER BY id DESC LIMIT 1",
                params![user],
                |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, i64>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, String>(4)?,
                        r.get::<_, i64>(5)?,
                        r.get::<_, String>(6)?,
                    ))
                },
            )
            .optional()?
        } else {
            conn.query_row(
                "SELECT id, room_token, message_id, subject, message, ts, link
                 FROM talk_notifications
                 WHERE id = ?1 AND user_id = ?2",
                params![nid, user],
                |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, i64>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, String>(4)?,
                        r.get::<_, i64>(5)?,
                        r.get::<_, String>(6)?,
                    ))
                },
            )
            .optional()?
        };
        Ok(row.map(|(id, tok, mid, subj, msg, ts, link)| {
            let dt = iso8601_utc(ts);
            let (obj_type, obj_id, full_subj, subj_rich, subj_params, actions) = if mid == 0 {
                let caller = subj.strip_suffix(" is calling").unwrap_or(&subj);
                let call_url = format!("{base}/index.php/call/{tok}");
                let icon_url = format!("{base}/ocs/v2.php/apps/spreed/api/v1/room/{tok}/avatar");
                let (rtype, rdisp): (i64, String) = conn
                    .query_row(
                        "SELECT room_type, display_name FROM talk_rooms WHERE token = ?1",
                        params![tok],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .unwrap_or((ROOM_TYPE_ONE_TO_ONE, caller.to_string()));
                let (call_type, call_name) = if rtype == ROOM_TYPE_ONE_TO_ONE {
                    ("one2one", caller.to_string())
                } else if rtype == ROOM_TYPE_PUBLIC {
                    ("public", if rdisp.is_empty() { caller.to_string() } else { rdisp })
                } else {
                    ("group", if rdisp.is_empty() { caller.to_string() } else { rdisp })
                };
                (
                    "call".to_string(),
                    tok.clone(),
                    format!("{caller} would like to talk with you"),
                    "{user} would like to talk with you".to_string(),
                    json!({
                        "user": { "type": "user", "id": caller, "name": caller },
                        "call": {
                            "type": "call",
                            "id": tok,
                            "name": call_name,
                            "call-type": call_type,
                            "icon-url": icon_url
                        }
                    }),
                    json!([{
                        "label": "Answer call",
                        "link": call_url,
                        "type": "WEB",
                        "primary": true
                    }]),
                )
            } else {
                (
                    "chat".to_string(),
                    format!("{tok}/{mid}"),
                    format!("{subj} sent a message"),
                    format!("{subj} sent a message"),
                    json!({}),
                    json!([]),
                )
            };
            json!({
                "notification_id": id,
                "app": "spreed",
                "user": user,
                "datetime": dt,
                "object_type": obj_type,
                "object_id": obj_id,
                "subject": full_subj,
                "subjectRich": subj_rich,
                "subjectRichParameters": subj_params,
                "message": msg,
                "messageRich": msg,
                "messageRichParameters": {},
                "link": link,
                "icon": format!("{base}/apps/files/img/app.svg"),
                "actions": actions
            })
        }))
    });
    match res {
        Ok(Some(data)) => ocs_response(data, &headers, &uri),
        Ok(None) => ocs_error("Notification not found", StatusCode::NOT_FOUND, &headers, &uri),
        Err(e) => ocs_error(&e, StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
    }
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


