use super::*;

pub async fn room_join_active(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
    Path((_ver, token)): Path<(String, String)>,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    let res = with_db(&state, |conn| {
        let rid = match find_room_for_user(conn, &token, &user)? {
            Some((rid, _, _)) => rid,
            None => {
                // Allow joining public or listable rooms by token
                let pub_id: Option<i64> = conn
                    .query_row(
                        "SELECT id FROM talk_rooms WHERE token = ?1 AND (room_type = ?2 OR listable > 0)",
                        params![token, ROOM_TYPE_PUBLIC],
                        |r| r.get(0),
                    )
                    .optional()?;
                let Some(rid) = pub_id else {
                    return Ok(None);
                };
                conn.execute(
                    "INSERT OR IGNORE INTO talk_participants (room_id, user_id, participant_type) VALUES (?1, ?2, ?3)",
                    params![rid, user, PARTICIPANT_USER],
                )?;
                rid
            }
        };
        let ts = now_ts();
        conn.execute(
            "UPDATE talk_participants SET last_ping = ?1 WHERE room_id = ?2 AND user_id = ?3",
            params![ts, rid, user],
        )?;
        let sid = format!("sess-{}-{}", user, rid);
        build_room_json(conn, rid, &user, true, &sid)
    });
    match res {
        Ok(Some(data)) => ocs_response(data, &headers, &uri),
        Ok(None) => ocs_error("Room not found", StatusCode::NOT_FOUND, &headers, &uri),
        Err(e) => ocs_error(&e, StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
    }
}


pub async fn room_leave_active(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
    Path((_ver, token)): Path<(String, String)>,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    let res = with_db(&state, |conn| {
        let Some((rid, _, _)) = find_room_for_user(conn, &token, &user)? else {
            return Ok(false);
        };
        conn.execute(
            "UPDATE talk_participants SET last_ping = 0 WHERE room_id = ?1 AND user_id = ?2",
            params![rid, user],
        )?;
        Ok(true)
    });
    match res {
        Ok(true) => ocs_response(json!([]), &headers, &uri),
        Ok(false) => ocs_error("Room not found", StatusCode::NOT_FOUND, &headers, &uri),
        Err(e) => ocs_error(&e, StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
    }
}


pub async fn room_participants(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
    Path((_ver, token)): Path<(String, String)>,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    let res = with_db(&state, |conn| {
        let Some((rid, _, _)) = find_room_for_user(conn, &token, &user)? else {
            return Ok(None);
        };
        let def_p: i64 = conn
            .query_row(
                "SELECT COALESCE(default_permissions, 392) FROM talk_rooms WHERE id = ?1",
                params![rid],
                |r| r.get(0),
            )
            .unwrap_or(DEFAULT_PERMISSIONS);
        let mut stmt = conn.prepare(
            "SELECT id, user_id, participant_type, last_ping, COALESCE(permissions, -1)
             FROM talk_participants WHERE room_id = ?1 ORDER BY id ASC",
        )?;
        let rows: Vec<(i64, String, i64, i64, i64)> = stmt
            .query_map(params![rid], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })?
            .filter_map(Result::ok)
            .collect();
        let rows: Vec<Value> = rows
            .into_iter()
            .map(|(id, uid, ptype, last_ping, raw_p)| {
                let att_p = if raw_p < 0 { 0 } else { raw_p };
                let eff_p = if is_moderator(ptype) {
                    DEFAULT_PERMISSIONS
                } else if raw_p < 0 {
                    def_p
                } else {
                    raw_p
                };
                let ust = crate::user_status::load_status_for_conn(conn, &uid);
                json!({
                    "actorType": "users",
                    "actorId": uid,
                    "attendeeId": id,
                    "attendeePermissions": att_p,
                    "attendeePin": "",
                    "displayName": uid,
                    "inCall": 0,
                    "lastPing": last_ping,
                    "participantType": ptype,
                    "permissions": eff_p,
                    "roomToken": token,
                    "sessionIds": [],
                    "status": ust["status"],
                    "statusIcon": ust["icon"],
                    "statusMessage": ust["message"],
                    "statusClearAt": ust["clearAt"]
                })
            })
            .collect();
        Ok(Some(Value::Array(rows)))
    });
    match res {
        Ok(Some(data)) => ocs_response(data, &headers, &uri),
        Ok(None) => ocs_error("Room not found", StatusCode::NOT_FOUND, &headers, &uri),
        Err(e) => ocs_error(&e, StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
    }
}


pub async fn room_add_participant(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
    Path((_ver, token)): Path<(String, String)>,
    body: Bytes,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    let params_val = parse_request_params(&headers, &uri, &body);
    let new_user = val_str(&params_val, "newParticipant").unwrap_or_default();
    if new_user.is_empty() || !user_exists(&state, &new_user) {
        return ocs_error("User not found", StatusCode::NOT_FOUND, &headers, &uri);
    }
    let res = with_db(&state, |conn| {
        let Some((rid, rtype, _)) = find_room_for_user(conn, &token, &user)? else {
            return Ok(None);
        };
        if rtype == ROOM_TYPE_ONE_TO_ONE || rtype == ROOM_TYPE_NOTE_TO_SELF {
            return Ok(Some(Err("Cannot add participant to this room")));
        }
        conn.execute(
            "INSERT OR IGNORE INTO talk_participants (room_id, user_id, participant_type) VALUES (?1, ?2, ?3)",
            params![rid, new_user, PARTICIPANT_USER],
        )?;
        Ok(Some(Ok(json!({ "type": "users" }))))
    });
    match res {
        Ok(Some(Ok(data))) => ocs_response(data, &headers, &uri),
        Ok(Some(Err(msg))) => ocs_error(msg, StatusCode::BAD_REQUEST, &headers, &uri),
        Ok(None) => ocs_error("Room not found", StatusCode::NOT_FOUND, &headers, &uri),
        Err(e) => ocs_error(&e, StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
    }
}


pub async fn room_leave_self(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
    Path((_ver, token)): Path<(String, String)>,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    let res = with_db(&state, |conn| {
        let Some((rid, rtype, _)) = find_room_for_user(conn, &token, &user)? else {
            return Ok(Err(StatusCode::NOT_FOUND));
        };
        if rtype == ROOM_TYPE_ONE_TO_ONE || rtype == ROOM_TYPE_NOTE_TO_SELF {
            return Ok(Err(StatusCode::BAD_REQUEST));
        }
        conn.execute(
            "DELETE FROM talk_participants WHERE room_id = ?1 AND user_id = ?2",
            params![rid, user],
        )?;
        Ok(Ok(json!([])))
    });
    match res {
        Ok(Ok(data)) => ocs_response(data, &headers, &uri),
        Ok(Err(st)) => ocs_error("Cannot leave room", st, &headers, &uri),
        Err(e) => ocs_error(&e, StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
    }
}


pub async fn room_promote_moderator(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
    Path((_ver, token)): Path<(String, String)>,
    body: Bytes,
) -> Response {
    change_moderator_inner(state, headers, uri, token, body, true).await
}


pub async fn room_demote_moderator(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
    Path((_ver, token)): Path<(String, String)>,
    body: Bytes,
) -> Response {
    change_moderator_inner(state, headers, uri, token, body, false).await
}


async fn change_moderator_inner(
    state: AppState,
    headers: HeaderMap,
    uri: Uri,
    token: String,
    body: Bytes,
    promote: bool,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    let params_val = parse_request_params(&headers, &uri, &body);
    let Some(attendee_id) = val_i64(&params_val, "attendeeId").filter(|&id| id > 0) else {
        return ocs_error("Missing attendeeId", StatusCode::BAD_REQUEST, &headers, &uri);
    };
    let req_ptype = val_i64(&params_val, "participantType").unwrap_or(0);
    let new_ptype = if req_ptype == PARTICIPANT_OWNER || req_ptype == PARTICIPANT_MODERATOR || req_ptype == PARTICIPANT_USER {
        req_ptype
    } else if promote {
        PARTICIPANT_MODERATOR
    } else {
        PARTICIPANT_USER
    };
    let res = with_db(&state, |conn| {
        let Some((rid, rtype, ptype)) = find_room_for_user(conn, &token, &user)? else {
            return Ok(Err(StatusCode::NOT_FOUND));
        };
        if !is_moderator(ptype) {
            return Ok(Err(StatusCode::FORBIDDEN));
        }
        if rtype == ROOM_TYPE_ONE_TO_ONE || rtype == ROOM_TYPE_NOTE_TO_SELF {
            return Ok(Err(StatusCode::BAD_REQUEST));
        }
        let target: Option<(String, i64)> = conn
            .query_row(
                "SELECT user_id, participant_type FROM talk_participants WHERE id = ?1 AND room_id = ?2",
                params![attendee_id, rid],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((target_uid, target_ptype)) = target else {
            return Ok(Err(StatusCode::NOT_FOUND));
        };
        if target_ptype == PARTICIPANT_OWNER && ptype != PARTICIPANT_OWNER && target_uid != user {
            return Ok(Err(StatusCode::FORBIDDEN));
        }
        conn.execute(
            "UPDATE talk_participants SET participant_type = ?1 WHERE id = ?2 AND room_id = ?3",
            params![new_ptype, attendee_id, rid],
        )?;
        Ok(Ok(json!([])))
    });
    match res {
        Ok(Ok(data)) => ocs_response(data, &headers, &uri),
        Ok(Err(st)) => ocs_error("Cannot update moderator", st, &headers, &uri),
        Err(e) => ocs_error(&e, StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
    }
}


pub async fn signaling_settings(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    ocs_response(
        json!({
            "signalingMode": "internal",
            "userId": user,
            "server": "",
            "ticket": "",
            "helloAuthParams": { "1.0": {} },
            "stunservers": [],
            "turnservers": [],
            "sip": { "enabled": false }
        }),
        &headers,
        &uri,
    )
}


pub async fn signaling_room(
    State(state): State<AppState>,
    method: axum::http::Method,
    headers: HeaderMap,
    uri: Uri,
) -> Response {
    if check_basic_auth(&headers, &state).is_none() {
        return unauthorized();
    }
    if method == axum::http::Method::GET {
        // Hold GET pull briefly so Desktop client does not spin in a tight loop.
        tokio::time::sleep(Duration::from_secs(20)).await;
    }
    ocs_response(json!([]), &headers, &uri)
}


pub async fn room_remove_participant(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
    Path((_ver, token)): Path<(String, String)>,
    body: Bytes,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    let params_val = parse_request_params(&headers, &uri, &body);
    let attendee_id = val_i64(&params_val, "attendeeId");
    let participant = val_str(&params_val, "participant");
    let res = with_db(&state, |conn| {
        let Some((rid, _, ptype)) = find_room_for_user(conn, &token, &user)? else {
            return Ok(Err(StatusCode::NOT_FOUND));
        };
        if ptype != PARTICIPANT_OWNER {
            return Ok(Err(StatusCode::FORBIDDEN));
        }
        if let Some(aid) = attendee_id {
            conn.execute("DELETE FROM talk_participants WHERE id = ?1 AND room_id = ?2", params![aid, rid])?;
        } else if let Some(uid) = participant {
            conn.execute("DELETE FROM talk_participants WHERE user_id = ?1 AND room_id = ?2", params![uid, rid])?;
        }
        Ok(Ok(()))
    });
    match res {
        Ok(Ok(())) => ocs_response(json!([]), &headers, &uri),
        Ok(Err(StatusCode::NOT_FOUND)) => ocs_error("Room not found", StatusCode::NOT_FOUND, &headers, &uri),
        Ok(Err(st)) => ocs_error("Forbidden", st, &headers, &uri),
        Err(e) => ocs_error(&e, StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
    }
}


pub async fn participants_state_ok(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
) -> Response {
    if check_basic_auth(&headers, &state).is_none() {
        return unauthorized();
    }
    ocs_response(json!([]), &headers, &uri)
}


