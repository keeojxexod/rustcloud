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
        let mut newly_joined = false;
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
                let inserted = conn.execute(
                    "INSERT OR IGNORE INTO talk_participants (room_id, user_id, participant_type) VALUES (?1, ?2, ?3)",
                    params![rid, user, PARTICIPANT_USER],
                )?;
                newly_joined = inserted > 0;
                rid
            }
        };
        let ts = now_ts();
        conn.execute(
            "UPDATE talk_participants SET last_ping = ?1 WHERE room_id = ?2 AND user_id = ?3",
            params![ts, rid, user],
        )?;
        let sid = format!("sess-{}-{}", user, rid);
        Ok(build_room_json(conn, rid, &user, true, &sid)?.map(|d| (d, newly_joined)))
    });
    match res {
        Ok(Some((data, newly_joined))) => {
            if newly_joined {
                crate::signaling::broadcast_user_conversations_refresh(&user);
            }
            ocs_response(data, &headers, &uri)
        }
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
                "SELECT COALESCE(default_permissions, 502) FROM talk_rooms WHERE id = ?1",
                params![rid],
                |r| r.get(0),
            )
            .unwrap_or(DEFAULT_PERMISSIONS);
        let mut stmt = conn.prepare(
            "SELECT id, user_id, participant_type, last_ping, COALESCE(permissions, -1), in_call
             FROM talk_participants WHERE room_id = ?1 ORDER BY id ASC",
        )?;
        let rows: Vec<(i64, String, i64, i64, i64, i64)> = stmt
            .query_map(params![rid], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?))
            })?
            .filter_map(Result::ok)
            .collect();
        let rows: Vec<Value> = rows
            .into_iter()
            .map(|(id, uid, ptype, last_ping, raw_p, in_call)| {
                let att_p = if raw_p < 0 { 0 } else { raw_p };
                let eff_p = if is_moderator(ptype) {
                    DEFAULT_PERMISSIONS
                } else if raw_p < 0 {
                    def_p
                } else {
                    raw_p
                };
                let ust = crate::user_status::load_status_for_conn(conn, &uid);
                let session_ids = crate::signaling::room_user_sessions(&token, &uid);
                json!({
                    "actorType": "users",
                    "actorId": uid,
                    "attendeeId": id,
                    "attendeePermissions": att_p,
                    "attendeePin": "",
                    "displayName": uid,
                    "inCall": in_call,
                    "lastPing": last_ping,
                    "participantType": ptype,
                    "permissions": eff_p,
                    "roomToken": token,
                    "sessionIds": session_ids,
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
    let ticket = crate::signaling::issue_ticket(&state, &user);
    let base = crate::util::public_base_url(&state, &headers, &uri);
    let ws_base = if let Some(rest) = base.strip_prefix("https://") {
        format!("wss://{rest}")
    } else if let Some(rest) = base.strip_prefix("http://") {
        format!("ws://{rest}")
    } else {
        base
    };
    let server_url = format!("{ws_base}/standalone-signaling");
    ocs_response(
        json!({
            "signalingMode": "external",
            "userId": user,
            "server": server_url,
            "ticket": ticket,
            "helloAuthParams": {
                "1.0": {
                    "userid": user,
                    "ticket": ticket
                },
                "2.0": {
                    "token": ticket
                }
            },
            "stunservers": [
                {
                    "url": "stun:stun.nextcloud.com:443",
                    "urls": ["stun:stun.nextcloud.com:443"]
                },
                {
                    "url": "stun:stun.l.google.com:19302",
                    "urls": ["stun:stun.l.google.com:19302"]
                }
            ],
            "turnservers": [],
            "sip": { "enabled": false },
            "hideWarning": true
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


pub async fn call_get_peers(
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
        let mut stmt = conn.prepare(
            "SELECT id, user_id, participant_type, last_ping, in_call
             FROM talk_participants WHERE room_id = ?1 AND in_call > 0 ORDER BY id ASC",
        )?;
        let rows: Vec<Value> = stmt
            .query_map(params![rid], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, i64>(4)?,
                ))
            })?
            .filter_map(Result::ok)
            .map(|(id, uid, ptype, last_ping, in_call)| {
                let session_ids = crate::signaling::room_user_sessions(&token, &uid);
                let session_id = session_ids.first().cloned().unwrap_or_default();
                json!({
                    "actorType": "users",
                    "actorId": uid,
                    "attendeeId": id,
                    "displayName": uid,
                    "inCall": in_call,
                    "lastPing": last_ping,
                    "participantType": ptype,
                    "token": token,
                    "sessionId": session_id,
                    "sessionIds": session_ids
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


fn insert_call_sys_msg(
    conn: &Connection,
    rid: i64,
    token: &str,
    user: &str,
    ts: i64,
    sys_msg: &str,
    text: &str,
    mparams_json: &str,
) -> rusqlite::Result<(i64, Value, i64)> {
    conn.execute(
        "INSERT INTO talk_messages (room_id, actor_type, actor_id, actor_display_name, timestamp, message, message_type, system_message, reference_id, message_parameters)
         VALUES (?1, 'users', ?2, ?2, ?3, ?4, 'system', ?5, '', ?6)",
        params![rid, user, ts, text, sys_msg, mparams_json],
    )?;
    let mid = conn.last_insert_rowid();
    let _ = conn.execute(
        "UPDATE talk_rooms SET last_activity = ?1 WHERE id = ?2",
        params![ts, rid],
    );
    let cr = last_common_read_for_room(conn, rid);
    let mj = load_message_by_id(conn, token, mid)?
        .map(|m| format_message_for(conn, &m, false, None))
        .unwrap_or_else(|| json!({}));
    Ok((mid, mj, cr))
}

fn format_call_duration(secs: i64) -> String {
    let s = secs.max(0);
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, (s % 3600) / 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

pub async fn call_join(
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
    let flags = val_i64(&params_val, "flags").filter(|&f| f > 0).unwrap_or(1);
    let silent = val_bool(&params_val, "silent");
    let res = with_db(&state, |conn| {
        let Some((rid, _, _)) = find_room_for_user(conn, &token, &user)? else {
            return Ok(None);
        };
        let ts = now_ts();
        let (self_was_in_call, other_in_call): (i64, i64) = (
            conn.query_row(
                "SELECT COALESCE(in_call, 0) FROM talk_participants WHERE room_id = ?1 AND user_id = ?2",
                params![rid, user],
                |r| r.get(0),
            )
            .unwrap_or(0),
            conn.query_row(
                "SELECT COUNT(*) FROM talk_participants WHERE room_id = ?1 AND user_id != ?2 AND in_call > 0",
                params![rid, user],
                |r| r.get(0),
            )
            .unwrap_or(0),
        );
        let rtype: i64 = conn
            .query_row("SELECT room_type FROM talk_rooms WHERE id = ?1", params![rid], |r| r.get(0))
            .unwrap_or(ROOM_TYPE_GROUP);
        conn.execute(
            "UPDATE talk_participants SET in_call = 0 WHERE user_id = ?1 AND room_id != ?2",
            params![user, rid],
        )?;
        conn.execute(
            "UPDATE talk_participants SET in_call = ?1, last_ping = ?2 WHERE room_id = ?3 AND user_id = ?4",
            params![flags, ts, rid, user],
        )?;
        let sys_evt = if self_was_in_call == 0 {
            let actor_params = json!({
                "actor": { "type": "user", "id": user, "name": user }
            })
            .to_string();
            if other_in_call == 0 {
                let _ = conn.execute(
                    "UPDATE talk_rooms SET call_started_ts = ?1, call_joined_count = 1 WHERE id = ?2",
                    params![ts, rid],
                );
                let text = if rtype == ROOM_TYPE_ONE_TO_ONE {
                    "Outgoing call".to_string()
                } else {
                    format!("{user} started a call")
                };
                Some(insert_call_sys_msg(conn, rid, &token, &user, ts, "call_started", &text, &actor_params)?)
            } else {
                let _ = conn.execute(
                    "UPDATE talk_rooms SET call_joined_count = COALESCE(call_joined_count, 0) + 1 WHERE id = ?1",
                    params![rid],
                );
                let text = format!("{user} joined the call");
                Some(insert_call_sys_msg(conn, rid, &token, &user, ts, "call_joined", &text, &actor_params)?)
            }
        } else {
            None
        };
        let _ = conn.execute(
            "DELETE FROM talk_notifications WHERE user_id = ?1 AND room_token = ?2 AND message_id = 0",
            params![user, token],
        );
        let recipients: Vec<(String, i64)> = if !silent {
            let mut stmt = conn.prepare(
                "SELECT user_id FROM talk_participants WHERE room_id = ?1 AND user_id != ?2 AND in_call = 0",
            )?;
            let r: Vec<String> = stmt
                .query_map(params![rid, user], |r| r.get(0))?
                .filter_map(Result::ok)
                .collect();
            let call_link = format!("/call/{token}");
            let mut out = Vec::with_capacity(r.len());
            for rec in r {
                let _ = conn.execute(
                    "INSERT INTO talk_notifications (user_id, room_token, message_id, subject, message, ts, link)
                     VALUES (?1, ?2, 0, ?3, ?4, ?5, ?6)",
                    params![rec, token, user, format!("{user} started a call"), ts, call_link],
                );
                let nid = conn.last_insert_rowid();
                out.push((rec, nid));
            }
            out
        } else {
            Vec::new()
        };
        let sid = crate::signaling::room_user_sessions(&token, &user)
            .into_iter()
            .next()
            .unwrap_or_else(|| format!("sess-{}-{}", user, rid));
        let room_json = build_room_json(conn, rid, &user, true, &sid)?;
        Ok(room_json.map(|rj| (rj, recipients, sys_evt)))
    });
    match res {
        Ok(Some((data, recipients, sys_evt))) => {
            crate::signaling::set_user_call_flags(&token, &user, flags);
            if let Some((mid, mj, cr)) = sys_evt {
                let _ = chat_notify_tx().send((token.clone(), mid));
                crate::signaling::broadcast_room_chat_comment(&token, mj, cr);
            }
            if !recipients.is_empty() {
                let rec_users: Vec<String> = recipients.iter().map(|(u, _)| u.clone()).collect();
                for rec in &rec_users {
                    crate::signaling::broadcast_user_conversations_refresh(rec);
                }
                let push_subj = format!("{user} started a call");
                crate::push_proxy::dispatch_talk_call_push(&state, &recipients, &token, &push_subj);
                let _ = state.push_tx.send(std::sync::Arc::new(crate::state::PushPayload::Notification {
                    users: rec_users,
                }));
            }
            ocs_response(data, &headers, &uri)
        }
        Ok(None) => ocs_error("Room not found", StatusCode::NOT_FOUND, &headers, &uri),
        Err(e) => ocs_error(&e, StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
    }
}


pub async fn call_update_flags(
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
    let flags = val_i64(&params_val, "flags").unwrap_or(0);
    let res = with_db(&state, |conn| {
        let Some((rid, _, _)) = find_room_for_user(conn, &token, &user)? else {
            return Ok(false);
        };
        conn.execute(
            "UPDATE talk_participants SET in_call = ?1 WHERE room_id = ?2 AND user_id = ?3",
            params![flags, rid, user],
        )?;
        Ok(true)
    });
    match res {
        Ok(true) => {
            crate::signaling::set_user_call_flags(&token, &user, flags);
            ocs_response(json!([]), &headers, &uri)
        }
        Ok(false) => ocs_error("Room not found", StatusCode::NOT_FOUND, &headers, &uri),
        Err(e) => ocs_error(&e, StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
    }
}


pub async fn call_leave(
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
            return Ok(None);
        };
        let was_in_call: i64 = conn
            .query_row(
                "SELECT COALESCE(in_call, 0) FROM talk_participants WHERE room_id = ?1 AND user_id = ?2",
                params![rid, user],
                |r| r.get(0),
            )
            .unwrap_or(0);
        conn.execute(
            "UPDATE talk_participants SET in_call = 0 WHERE room_id = ?1 AND user_id = ?2",
            params![rid, user],
        )?;
        let sys_evt = if was_in_call > 0 {
            let ts = now_ts();
            let remaining: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM talk_participants WHERE room_id = ?1 AND in_call > 0",
                    params![rid],
                    |r| r.get(0),
                )
                .unwrap_or(0);
            if remaining == 0 {
                let (started_ts, joined_cnt): (i64, i64) = conn
                    .query_row(
                        "SELECT COALESCE(call_started_ts, 0), COALESCE(call_joined_count, 0) FROM talk_rooms WHERE id = ?1",
                        params![rid],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .unwrap_or((0, 0));
                let _ = conn.execute(
                    "UPDATE talk_rooms SET call_started_ts = 0, call_joined_count = 0 WHERE id = ?1",
                    params![rid],
                );
                if rtype == ROOM_TYPE_ONE_TO_ONE && joined_cnt <= 1 {
                    let actor_params = json!({
                        "actor": { "type": "user", "id": user, "name": user }
                    })
                    .to_string();
                    Some(insert_call_sys_msg(conn, rid, &token, &user, ts, "call_missed", "Missed call", &actor_params)?)
                } else {
                    let dur_str = if started_ts > 0 {
                        format_call_duration(ts - started_ts)
                    } else {
                        "0:00".to_string()
                    };
                    let text = format!("Call ended (duration {dur_str})");
                    let params_j = json!({
                        "duration": { "type": "duration", "id": dur_str, "name": dur_str }
                    })
                    .to_string();
                    Some(insert_call_sys_msg(conn, rid, &token, &user, ts, "call_ended", &text, &params_j)?)
                }
            } else {
                let text = format!("{user} left the call");
                let actor_params = json!({
                    "actor": { "type": "user", "id": user, "name": user }
                })
                .to_string();
                Some(insert_call_sys_msg(conn, rid, &token, &user, ts, "call_left", &text, &actor_params)?)
            }
        } else {
            None
        };
        let room_users: Vec<String> = conn
            .prepare("SELECT user_id FROM talk_participants WHERE room_id = ?1")
            .and_then(|mut s| {
                let rows = s
                    .query_map(params![rid], |r| r.get(0))?
                    .filter_map(Result::ok)
                    .collect();
                Ok(rows)
            })
            .unwrap_or_default();
        Ok(Some((sys_evt, room_users)))
    });
    match res {
        Ok(Some((sys_evt, room_users))) => {
            for sid in crate::signaling::room_user_sessions(&token, &user) {
                crate::sfu::remove_session(sid);
            }
            crate::signaling::set_user_call_flags(&token, &user, 0);
            if let Some((mid, mj, cr)) = sys_evt {
                let _ = chat_notify_tx().send((token.clone(), mid));
                crate::signaling::broadcast_room_chat_comment(&token, mj, cr);
            }
            for u in &room_users {
                crate::signaling::broadcast_user_conversations_refresh(u);
            }
            ocs_response(json!([]), &headers, &uri)
        }
        Ok(None) => ocs_error("Room not found", StatusCode::NOT_FOUND, &headers, &uri),
        Err(e) => ocs_error(&e, StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
    }
}


pub async fn call_ring(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
    Path((_ver, token, attendee_id)): Path<(String, String, i64)>,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    let res = with_db(&state, |conn| {
        let Some((rid, _, _)) = find_room_for_user(conn, &token, &user)? else {
            return Ok(None);
        };
        let target: Option<String> = conn
            .query_row(
                "SELECT user_id FROM talk_participants WHERE id = ?1 AND room_id = ?2",
                params![attendee_id, rid],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(ref target_uid) = target {
            let ts = now_ts();
            let call_link = format!("/call/{token}");
            let _ = conn.execute(
                "INSERT INTO talk_notifications (user_id, room_token, message_id, subject, message, ts, link)
                 VALUES (?1, ?2, 0, ?3, ?4, ?5, ?6)",
                params![target_uid, token, user, format!("{user} is calling you"), ts, call_link],
            );
            let nid = conn.last_insert_rowid();
            return Ok(Some(Some((target_uid.clone(), nid))));
        }
        Ok(Some(None))
    });
    match res {
        Ok(Some(Some((target_uid, nid)))) => {
            let push_subj = format!("{user} is calling you");
            crate::push_proxy::dispatch_talk_call_push(&state, &[(target_uid.clone(), nid)], &token, &push_subj);
            let _ = state.push_tx.send(std::sync::Arc::new(
                crate::state::PushPayload::Notification {
                    users: vec![target_uid.clone()],
                },
            ));
            crate::signaling::broadcast_user_conversations_refresh(&target_uid);
            ocs_response(json!([]), &headers, &uri)
        }
        Ok(Some(None)) | Ok(None) => ocs_error("Not found", StatusCode::NOT_FOUND, &headers, &uri),
        Err(e) => ocs_error(&e, StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
    }
}


