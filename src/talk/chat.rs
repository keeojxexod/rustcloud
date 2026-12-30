use super::*;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatReceiveQuery {
    #[serde(default)]
    pub look_into_future: i64,
    #[serde(default = "default_limit")]
    pub limit: i64,
    #[serde(default)]
    pub last_known_message_id: i64,
    #[serde(default)]
    pub include_last_known: i64,
    #[serde(default = "default_timeout")]
    pub timeout: u64,
    #[serde(default = "default_one")]
    pub set_read_marker: i64,
}


fn default_limit() -> i64 {
    100
}


fn default_timeout() -> u64 {
    30
}


fn default_one() -> i64 {
    1
}


fn query_messages_page(
    conn: &Connection,
    room_id: i64,
    token: &str,
    user: &str,
    look_into_future: i64,
    last_known: i64,
    include_last_known: i64,
    limit: i64,
    set_read_marker: i64,
) -> rusqlite::Result<(Vec<Value>, Option<i64>, i64)> {
    let lim = limit.clamp(1, 200);
    let ids: Vec<i64> = if look_into_future == 1 {
        let mut stmt = conn.prepare(
            "SELECT id FROM talk_messages WHERE room_id = ?1 AND id > ?2 ORDER BY id ASC LIMIT ?3",
        )?;
        let rows: Vec<i64> = stmt
            .query_map(params![room_id, last_known, lim], |r| r.get(0))?
            .filter_map(Result::ok)
            .collect();
        rows
    } else if last_known > 0 {
        let sql = if include_last_known == 1 {
            "SELECT id FROM talk_messages WHERE room_id = ?1 AND id <= ?2 ORDER BY id DESC LIMIT ?3"
        } else {
            "SELECT id FROM talk_messages WHERE room_id = ?1 AND id < ?2 ORDER BY id DESC LIMIT ?3"
        };
        let mut stmt = conn.prepare(sql)?;
        let rows: Vec<i64> = stmt
            .query_map(params![room_id, last_known, lim], |r| r.get(0))?
            .filter_map(Result::ok)
            .collect();
        rows
    } else {
        let mut stmt = conn.prepare(
            "SELECT id FROM talk_messages WHERE room_id = ?1 ORDER BY id DESC LIMIT ?2",
        )?;
        let rows: Vec<i64> = stmt
            .query_map(params![room_id, lim], |r| r.get(0))?
            .filter_map(Result::ok)
            .collect();
        rows
    };

    let mut out = Vec::with_capacity(ids.len());
    let mut max_id = 0i64;
    for id in &ids {
        if *id > max_id {
            max_id = *id;
        }
        if let Some(m) = load_message_by_id(conn, token, *id)? {
            out.push(format_message_for(conn, &m, true, Some(user)));
        }
    }

    if set_read_marker == 1 && max_id > 0 {
        conn.execute(
            "UPDATE talk_participants SET last_read_message = MAX(last_read_message, ?1)
             WHERE room_id = ?2 AND user_id = ?3",
            params![max_id, room_id, user],
        )?;
        let _ = conn.execute(
            "DELETE FROM talk_notifications WHERE user_id = ?1 AND room_token = ?2 AND message_id <= ?3",
            params![user, token, max_id],
        );
    }

    let last_given = ids.last().copied();
    let common_read = last_common_read_for_room(conn, room_id);
    Ok((out, last_given, common_read))
}


fn recent_reaction_map() -> &'static std::sync::Mutex<std::collections::HashMap<String, (i64, std::time::Instant)>> {
    static MAP: OnceLock<std::sync::Mutex<std::collections::HashMap<String, (i64, std::time::Instant)>>> = OnceLock::new();
    MAP.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

fn record_recent_reaction(token: &str, msg_id: i64) {
    if let Ok(mut m) = recent_reaction_map().lock() {
        m.insert(token.to_string(), (msg_id, std::time::Instant::now()));
    }
}

fn take_recent_reaction(token: &str) -> Option<i64> {
    let m = recent_reaction_map().lock().ok()?;
    let (mid, at) = m.get(token)?;
    if at.elapsed() <= Duration::from_secs(5) {
        Some(*mid)
    } else {
        None
    }
}

fn attach_chat_headers(resp: &mut Response, last_given: Option<i64>, common_read: i64) {
    if let Some(lg) = last_given {
        if let Ok(hv) = HeaderValue::from_str(&lg.to_string()) {
            resp.headers_mut().insert("X-Chat-Last-Given", hv);
        }
    }
    if let Ok(hv) = HeaderValue::from_str(&common_read.to_string()) {
        resp.headers_mut().insert("X-Chat-Last-Common-Read", hv);
    }
}


pub async fn chat_receive(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
    Path((_ver, token)): Path<(String, String)>,
    Query(q): Query<ChatReceiveQuery>,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };

    let mut rx = if q.look_into_future == 1 {
        Some(chat_notify_tx().subscribe())
    } else {
        None
    };

    let initial = with_db(&state, |conn| {
        let Some((rid, _, _)) = find_room_for_user(conn, &token, &user)? else {
            return Ok(Err(StatusCode::NOT_FOUND));
        };
        let page = query_messages_page(
            conn,
            rid,
            &token,
            &user,
            q.look_into_future,
            q.last_known_message_id,
            q.include_last_known,
            q.limit,
            q.set_read_marker,
        )?;
        Ok(Ok((rid, page)))
    });

    let (rid, (msgs, last_given, common_read)) = match initial {
        Ok(Ok(v)) => v,
        Ok(Err(StatusCode::FORBIDDEN)) => return ocs_error("Waiting in lobby", StatusCode::FORBIDDEN, &headers, &uri),
        Ok(Err(_)) => return ocs_error("Room not found", StatusCode::NOT_FOUND, &headers, &uri),
        Err(e) => return ocs_error(&e, StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
    };

    if q.look_into_future == 0 {
        if msgs.is_empty() {
            return StatusCode::NOT_MODIFIED.into_response();
        }
        let mut resp = ocs_response(Value::Array(msgs), &headers, &uri);
        attach_chat_headers(&mut resp, last_given, common_read);
        return resp;
    }

    if !msgs.is_empty() {
        if q.set_read_marker == 1 {
            crate::signaling::broadcast_user_conversations_refresh(&user);
        }
        let mut resp = ocs_response(Value::Array(msgs), &headers, &uri);
        attach_chat_headers(&mut resp, last_given, common_read);
        return resp;
    }

    if q.timeout == 0 {
        if let Some(rmid) = take_recent_reaction(&token) {
            let one = with_db(&state, |conn| {
                let cr = last_common_read_for_room(conn, rid);
                let m = load_message_by_id(conn, &token, rmid)?
                    .map(|m| format_message_for(conn, &m, true, Some(&user)));
                Ok((m, cr))
            });
            if let Ok((Some(mj), cr)) = one {
                let mut resp = ocs_response(Value::Array(vec![mj]), &headers, &uri);
                attach_chat_headers(&mut resp, Some(q.last_known_message_id), cr);
                return resp;
            }
        }
        return StatusCode::NOT_MODIFIED.into_response();
    }

    // Long-poll wait for new message in this room
    let wait_dur = Duration::from_secs(q.timeout.clamp(1, 60));
    let deadline = tokio::time::Instant::now() + wait_dur;
    let mut reacted_msg_id: Option<i64> = None;
    if let Some(ref mut rx) = rx {
        loop {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                return StatusCode::NOT_MODIFIED.into_response();
            }
            match tokio::time::timeout(remaining, rx.recv()).await {
                Ok(Ok((evt_token, evt_id))) => {
                    if evt_token == token && evt_id > q.last_known_message_id {
                        break;
                    }
                    if evt_token == token && evt_id < 0 {
                        reacted_msg_id = Some(-evt_id);
                        break;
                    }
                }
                Ok(Err(broadcast::error::RecvError::Lagged(_))) => break,
                Ok(Err(broadcast::error::RecvError::Closed)) | Err(_) => {
                    return StatusCode::NOT_MODIFIED.into_response();
                }
            }
        }
    }

    if let Some(rmid) = reacted_msg_id {
        let one = with_db(&state, |conn| {
            let cr = last_common_read_for_room(conn, rid);
            let m = load_message_by_id(conn, &token, rmid)?
                .map(|m| format_message_for(conn, &m, true, Some(&user)));
            Ok((m, cr))
        });
        if let Ok((Some(mj), cr)) = one {
            let mut resp = ocs_response(Value::Array(vec![mj]), &headers, &uri);
            attach_chat_headers(&mut resp, Some(q.last_known_message_id), cr);
            return resp;
        }
    }

    let after_wait = with_db(&state, |conn| {
        query_messages_page(
            conn,
            rid,
            &token,
            &user,
            1,
            q.last_known_message_id,
            0,
            q.limit,
            q.set_read_marker,
        )
    });

    match after_wait {
        Ok((msgs, lg, cr)) if !msgs.is_empty() => {
            let mut resp = ocs_response(Value::Array(msgs), &headers, &uri);
            attach_chat_headers(&mut resp, lg, cr);
            resp
        }
        Ok(_) => StatusCode::NOT_MODIFIED.into_response(),
        Err(e) => ocs_error(&e, StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
    }
}


fn parse_mentions(
    conn: &Connection,
    state: &AppState,
    rid: i64,
    token: &str,
    room_type: i64,
    sender_ptype: i64,
    base_url: &str,
    raw_message: &str,
) -> (String, String) {
    let mut users: Vec<String> = state.users.keys().cloned().collect();
    if let Ok(mut stmt) = conn.prepare("SELECT user_id FROM talk_participants WHERE room_id = ?1") {
        if let Ok(rows) = stmt.query_map(params![rid], |r| r.get::<_, String>(0)) {
            for uid in rows.filter_map(Result::ok) {
                if !users.contains(&uid) {
                    users.push(uid);
                }
            }
        }
    }
    users.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));

    let mention_perms: i64 = conn
        .query_row(
            "SELECT COALESCE(mention_permissions, 0) FROM talk_rooms WHERE id = ?1",
            params![rid],
            |r| r.get(0),
        )
        .unwrap_or(0);
    let allow_all = (room_type == ROOM_TYPE_GROUP || room_type == ROOM_TYPE_PUBLIC)
        && (mention_perms == 0 || is_moderator(sender_ptype));
    let room_name: String = conn
        .query_row("SELECT name FROM talk_rooms WHERE id = ?1", params![rid], |r| r.get(0))
        .unwrap_or_else(|_| token.to_string());

    let bytes = raw_message.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut in_code = false;
    let mut out = String::with_capacity(len);
    let mut mparams = serde_json::Map::new();
    let mut user_cnt = 0usize;
    let mut call_cnt = 0usize;

    let is_word_char = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b'.';

    while i < len {
        if bytes[i] == b'`' {
            in_code = !in_code;
            out.push('`');
            i += 1;
            continue;
        }
        if !in_code && bytes[i] == b'@' {
            let prev_ok = i == 0 || !is_word_char(bytes[i - 1]);
            if prev_ok {
                let rest = &raw_message[i + 1..];
                let mut matched: Option<(usize, String, bool)> = None; // (consumed_after_at, id, is_all)

                if let Some(after_q) = rest.strip_prefix('"') {
                    if let Some(end_q) = after_q.find('"') {
                        let cand = &after_q[..end_q];
                        if allow_all && cand == "all" {
                            matched = Some((1 + end_q + 1, "all".to_string(), true));
                        } else if users.iter().any(|u| u == cand) {
                            matched = Some((1 + end_q + 1, cand.to_string(), false));
                        }
                    }
                } else {
                    if allow_all && rest.starts_with("all") {
                        let after = rest.as_bytes().get(3).copied();
                        if after.map_or(true, |b| !is_word_char(b)) {
                            matched = Some((3, "all".to_string(), true));
                        }
                    }
                    if matched.is_none() {
                        for uid in &users {
                            if rest.starts_with(uid.as_str()) {
                                let after = rest.as_bytes().get(uid.len()).copied();
                                if after.map_or(true, |b| !is_word_char(b)) {
                                    matched = Some((uid.len(), uid.clone(), false));
                                    break;
                                }
                            }
                        }
                    }
                }

                if let Some((consumed, id, is_all)) = matched {
                    if is_all {
                        call_cnt += 1;
                        let pid = format!("mention-call{call_cnt}");
                        let call_type = match room_type {
                            ROOM_TYPE_ONE_TO_ONE => "one2one",
                            ROOM_TYPE_PUBLIC => "public",
                            _ => "group",
                        };
                        let icon_url = format!(
                            "{}/ocs/v2.php/apps/spreed/api/v1/room/{}/avatar",
                            base_url.trim_end_matches('/'),
                            token
                        );
                        mparams.insert(
                            pid.clone(),
                            json!({
                                "type": "call",
                                "id": token,
                                "name": if room_name.is_empty() { token } else { &room_name },
                                "call-type": call_type,
                                "icon-url": icon_url,
                                "mention-id": "all"
                            }),
                        );
                        out.push('{');
                        out.push_str(&pid);
                        out.push('}');
                    } else {
                        user_cnt += 1;
                        let pid = format!("mention-user{user_cnt}");
                        mparams.insert(
                            pid.clone(),
                            json!({
                                "type": "user",
                                "id": id,
                                "name": id,
                                "mention-id": id
                            }),
                        );
                        out.push('{');
                        out.push_str(&pid);
                        out.push('}');
                    }
                    i += 1 + consumed;
                    continue;
                }
            }
        }
        let ch = raw_message[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }

    let params_json = if mparams.is_empty() {
        "{}".to_string()
    } else {
        Value::Object(mparams).to_string()
    };
    (out, params_json)
}


pub async fn chat_send(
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
    let message = val_str(&params_val, "message").unwrap_or_default();
    if message.trim().is_empty() {
        return ocs_error("Message cannot be empty", StatusCode::BAD_REQUEST, &headers, &uri);
    }
    if message.len() > 32000 {
        return ocs_error("Message too long", StatusCode::PAYLOAD_TOO_LARGE, &headers, &uri);
    }
    let reply_to = val_i64(&params_val, "replyTo").filter(|&id| id > 0);
    let reference_id = val_str(&params_val, "referenceId").unwrap_or_default();
    let silent = val_bool(&params_val, "silent");

    let res = with_db(&state, |conn| {
        let Some((rid, rtype, ptype)) = find_room_for_user(conn, &token, &user)? else {
            return Ok(Err(StatusCode::NOT_FOUND));
        };
        let (eff_perms, _, _, read_only, _, _) =
            resolve_room_perms(conn, rid, &user, ptype)?;
        if !is_moderator(ptype) && (read_only != 0 || (eff_perms & PERM_CHAT) == 0) {
            return Ok(Err(StatusCode::FORBIDDEN));
        }
        let parent_id = if let Some(pid) = reply_to {
            let exists: Option<i64> = conn
                .query_row(
                    "SELECT id FROM talk_messages WHERE id = ?1 AND room_id = ?2",
                    params![pid, rid],
                    |r| r.get(0),
                )
                .optional()?;
            exists
        } else {
            None
        };
        let base_url = crate::util::public_base_url(&state, &headers, &uri);
        let (stored_message, message_parameters_json) =
            parse_mentions(conn, &state, rid, &token, rtype, ptype, &base_url, &message);
        let ts = now_ts();
        conn.execute(
            "INSERT INTO talk_messages (room_id, actor_type, actor_id, actor_display_name, timestamp, message, message_type, system_message, reference_id, parent_id, message_parameters)
             VALUES (?1, 'users', ?2, ?2, ?3, ?4, 'comment', '', ?5, ?6, ?7)",
            params![rid, user, ts, stored_message, reference_id, parent_id, message_parameters_json],
        )?;
        let msg_id = conn.last_insert_rowid();
        conn.execute(
            "UPDATE talk_rooms SET last_activity = ?1 WHERE id = ?2",
            params![ts, rid],
        )?;
        conn.execute(
            "UPDATE talk_participants SET last_read_message = MAX(last_read_message, ?1) WHERE room_id = ?2 AND user_id = ?3",
            params![msg_id, rid, user],
        )?;
        let msg_json = load_message_by_id(conn, &token, msg_id)?
            .map(|m| format_message_for(conn, &m, true, Some(&user)));
        let common_read = last_common_read_for_room(conn, rid);
        let recipients: Vec<String> = if silent {
            Vec::new()
        } else {
            let mut st = conn.prepare("SELECT user_id FROM talk_participants WHERE room_id = ?1 AND user_id != ?2")?;
            let rows: Vec<String> = st.query_map(params![rid, user], |r| r.get(0))?.filter_map(Result::ok).collect();
            let link = format!("{}/index.php/call/{}#message_{}", base_url.trim_end_matches('/'), token, msg_id);
            let subj = format!("{user}");
            for rec in &rows {
                let _ = conn.execute(
                    "INSERT INTO talk_notifications (user_id, room_token, message_id, subject, message, ts, link)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![rec, token, msg_id, subj, message, ts, link],
                );
            }
            rows
        };
        Ok(Ok(msg_json.map(|mj| (msg_id, mj, common_read, recipients))))
    });

    match res {
        Ok(Ok(Some((msg_id, mj, common_read, recipients)))) => {
            let _ = chat_notify_tx().send((token.clone(), msg_id));
            crate::signaling::broadcast_room_chat_comment(&token, mj.clone(), common_read);
            crate::signaling::broadcast_room_chat_refresh(&token);
            if !recipients.is_empty() {
                for rec in &recipients {
                    crate::signaling::broadcast_user_conversations_refresh(rec);
                }
                let push_subj = format!("{user}: {message}");
                crate::push_proxy::dispatch_talk_push(&state, &recipients, msg_id, &token, &push_subj);
                let _ = state.push_tx.send(std::sync::Arc::new(crate::state::PushPayload::Notification {
                    users: recipients,
                }));
            }
            let mut resp = ocs_response(mj, &headers, &uri);
            *resp.status_mut() = StatusCode::CREATED;
            attach_chat_headers(&mut resp, None, common_read);
            resp
        }
        Ok(Ok(None)) | Ok(Err(StatusCode::NOT_FOUND)) => ocs_error("Room not found", StatusCode::NOT_FOUND, &headers, &uri),
        Ok(Err(st)) => ocs_error("Forbidden", st, &headers, &uri),
        Err(e) => ocs_error(&e, StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
    }
}


pub async fn chat_edit(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
    Path((_ver, token, msg_id)): Path<(String, String, i64)>,
    body: Bytes,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    let params_val = parse_request_params(&headers, &uri, &body);
    let message = val_str(&params_val, "message").unwrap_or_default();
    if message.trim().is_empty() {
        return ocs_error("Message cannot be empty", StatusCode::BAD_REQUEST, &headers, &uri);
    }
    if message.len() > 32000 {
        return ocs_error("Message too long", StatusCode::PAYLOAD_TOO_LARGE, &headers, &uri);
    }

    enum EditErr {
        NotFound,
        Forbidden,
        Deleted,
    }

    let res = with_db(&state, |conn| {
        let Some((rid, rtype, ptype)) = find_room_for_user(conn, &token, &user)? else {
            return Ok(Err(EditErr::NotFound));
        };
        let row: Option<(String, i64)> = conn
            .query_row(
                "SELECT actor_id, deleted FROM talk_messages WHERE id = ?1 AND room_id = ?2",
                params![msg_id, rid],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((actor_id, deleted)) = row else {
            return Ok(Err(EditErr::NotFound));
        };
        if deleted != 0 {
            return Ok(Err(EditErr::Deleted));
        }
        if actor_id != user {
            return Ok(Err(EditErr::Forbidden));
        }
        let base_url = crate::util::public_base_url(&state, &headers, &uri);
        let (stored_message, message_parameters_json) =
            parse_mentions(conn, &state, rid, &token, rtype, ptype, &base_url, &message);
        let ts = now_ts();
        conn.execute(
            "UPDATE talk_messages SET message = ?1, message_parameters = ?2, last_edit_timestamp = ?3, last_edit_actor_id = ?4 WHERE id = ?5",
            params![stored_message, message_parameters_json, ts, user, msg_id],
        )?;
        let mj = load_message_by_id(conn, &token, msg_id)?
            .map(|m| format_message(conn, &m, true))
            .unwrap_or(Value::Null);
        let common_read = last_common_read_for_room(conn, rid);
        Ok(Ok((mj, common_read)))
    });

    match res {
        Ok(Ok((mj, common_read))) => {
            let _ = chat_notify_tx().send((token.clone(), msg_id));
            crate::signaling::broadcast_room_chat_comment(&token, mj.clone(), common_read);
            crate::signaling::broadcast_room_chat_refresh(&token);
            let mut resp = ocs_response(mj, &headers, &uri);
            attach_chat_headers(&mut resp, None, common_read);
            resp
        }
        Ok(Err(EditErr::NotFound)) => ocs_error("Message not found", StatusCode::NOT_FOUND, &headers, &uri),
        Ok(Err(EditErr::Forbidden)) => ocs_error("Forbidden", StatusCode::FORBIDDEN, &headers, &uri),
        Ok(Err(EditErr::Deleted)) => ocs_error("Cannot edit deleted message", StatusCode::METHOD_NOT_ALLOWED, &headers, &uri),
        Err(e) => ocs_error(&e, StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
    }
}


pub async fn chat_delete(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
    Path((_ver, token, msg_id)): Path<(String, String, i64)>,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };

    enum DelErr {
        NotFound,
        Forbidden,
    }

    let res = with_db(&state, |conn| {
        let Some((rid, _, ptype)) = find_room_for_user(conn, &token, &user)? else {
            return Ok(Err(DelErr::NotFound));
        };
        let actor_id: Option<String> = conn
            .query_row(
                "SELECT actor_id FROM talk_messages WHERE id = ?1 AND room_id = ?2",
                params![msg_id, rid],
                |r| r.get(0),
            )
            .optional()?;
        let Some(actor_id) = actor_id else {
            return Ok(Err(DelErr::NotFound));
        };
        if actor_id != user && !is_moderator(ptype) {
            return Ok(Err(DelErr::Forbidden));
        }
        let del_text = if actor_id == user {
            "Message deleted by author"
        } else {
            "Message deleted by moderator"
        };
        conn.execute(
            "UPDATE talk_messages SET deleted = 1, message = ?1, message_type = 'comment_deleted' WHERE id = ?2",
            params![del_text, msg_id],
        )?;
        let ts = now_ts();
        let sys_params = json!({ "message": { "type": "chat-message", "id": msg_id.to_string() } }).to_string();
        conn.execute(
            "INSERT INTO talk_messages (room_id, actor_type, actor_id, actor_display_name, timestamp, message, message_type, system_message, parent_id, message_parameters)
             VALUES (?1, 'users', ?2, ?2, ?3, '', 'system', 'message_deleted', ?4, ?5)",
            params![rid, user, ts, msg_id, sys_params],
        )?;
        let sys_id = conn.last_insert_rowid();
        let mj = load_message_by_id(conn, &token, sys_id)?
            .map(|m| format_message(conn, &m, true))
            .unwrap_or(Value::Null);
        let common_read = last_common_read_for_room(conn, rid);
        Ok(Ok((mj, common_read, sys_id)))
    });

    match res {
        Ok(Ok((mj, common_read, sys_id))) => {
            let _ = chat_notify_tx().send((token.clone(), sys_id));
            crate::signaling::broadcast_room_chat_refresh(&token);
            let mut resp = ocs_response(mj, &headers, &uri);
            attach_chat_headers(&mut resp, None, common_read);
            resp
        }
        Ok(Err(DelErr::NotFound)) => ocs_error("Message not found", StatusCode::NOT_FOUND, &headers, &uri),
        Ok(Err(DelErr::Forbidden)) => ocs_error("Forbidden", StatusCode::FORBIDDEN, &headers, &uri),
        Err(e) => ocs_error(&e, StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
    }
}


pub async fn chat_read(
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
    let last_read = val_i64(&params_val, "lastReadMessage").unwrap_or(0);

    let res = with_db(&state, |conn| {
        let Some((rid, _, _)) = find_room_for_user(conn, &token, &user)? else {
            return Ok(None);
        };
        let target_id = if last_read > 0 {
            last_read
        } else {
            conn.query_row(
                "SELECT COALESCE(MAX(id), 0) FROM talk_messages WHERE room_id = ?1",
                params![rid],
                |r| r.get(0),
            )
            .unwrap_or(0)
        };
        conn.execute(
            "UPDATE talk_participants SET last_read_message = MAX(last_read_message, ?1) WHERE room_id = ?2 AND user_id = ?3",
            params![target_id, rid, user],
        )?;
        let _ = conn.execute(
            "DELETE FROM talk_notifications WHERE user_id = ?1 AND room_token = ?2 AND message_id <= ?3",
            params![user, token, target_id],
        );
        let common_read = last_common_read_for_room(conn, rid);
        Ok(Some(common_read))
    });

    match res {
        Ok(Some(common_read)) => {
            crate::signaling::broadcast_user_conversations_refresh(&user);
            let mut resp = ocs_response(json!([]), &headers, &uri);
            attach_chat_headers(&mut resp, None, common_read);
            resp
        }
        Ok(None) => ocs_error("Room not found", StatusCode::NOT_FOUND, &headers, &uri),
        Err(e) => ocs_error(&e, StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
    }
}


pub async fn chat_schedule_empty(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
) -> Response {
    if check_basic_auth(&headers, &state).is_none() {
        return unauthorized();
    }
    ocs_response(json!([]), &headers, &uri)
}


pub async fn chat_subscribed_threads_empty(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
) -> Response {
    if check_basic_auth(&headers, &state).is_none() {
        return unauthorized();
    }
    ocs_response(json!([]), &headers, &uri)
}


fn room_user_ids(conn: &Connection, rid: i64) -> Vec<String> {
    conn.prepare("SELECT user_id FROM talk_participants WHERE room_id = ?1")
        .and_then(|mut s| {
            let rows = s
                .query_map(params![rid], |r| r.get(0))?
                .filter_map(Result::ok)
                .collect();
            Ok(rows)
        })
        .unwrap_or_default()
}

pub async fn chat_pin(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
    Path((_ver, token, msg_id)): Path<(String, String, i64)>,
    body: Bytes,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    let params_val = parse_request_params(&headers, &uri, &body);
    let pin_until = val_i64(&params_val, "pinUntil").filter(|&v| v > 0);

    enum PinErr {
        NotFound,
        Forbidden,
    }

    let res = with_db(&state, |conn| {
        let Some((rid, rtype, ptype)) = find_room_for_user(conn, &token, &user)? else {
            return Ok(Err(PinErr::NotFound));
        };
        if rtype != ROOM_TYPE_ONE_TO_ONE && rtype != ROOM_TYPE_NOTE_TO_SELF && !is_moderator(ptype) {
            return Ok(Err(PinErr::Forbidden));
        }
        let exists: Option<i64> = conn
            .query_row(
                "SELECT id FROM talk_messages WHERE id = ?1 AND room_id = ?2 AND deleted = 0",
                params![msg_id, rid],
                |r| r.get(0),
            )
            .optional()?;
        if exists.is_none() {
            return Ok(Err(PinErr::NotFound));
        }
        let ts = now_ts();
        conn.execute(
            "UPDATE talk_messages SET pinned_at = ?1, pinned_until = ?2, pinned_actor_id = ?3 WHERE id = ?4",
            params![ts, pin_until, user, msg_id],
        )?;
        conn.execute(
            "UPDATE talk_rooms SET last_pinned_id = ?1, last_activity = ?2 WHERE id = ?3",
            params![msg_id, ts, rid],
        )?;
        let sys_params = json!({
            "actor": { "type": "user", "id": user, "name": user }
        })
        .to_string();
        conn.execute(
            "INSERT INTO talk_messages (room_id, actor_type, actor_id, actor_display_name, timestamp, message, message_type, system_message, parent_id, message_parameters)
             VALUES (?1, 'users', ?2, ?2, ?3, '{actor} pinned a message', 'system', 'message_pinned', ?4, ?5)",
            params![rid, user, ts, msg_id, sys_params],
        )?;
        let sys_id = conn.last_insert_rowid();
        let sys_mj = load_message_by_id(conn, &token, sys_id)?
            .map(|m| format_message(conn, &m, true))
            .unwrap_or(Value::Null);
        let mj = load_message_by_id(conn, &token, msg_id)?
            .map(|m| format_message(conn, &m, true))
            .unwrap_or(Value::Null);
        let common_read = last_common_read_for_room(conn, rid);
        let room_users = room_user_ids(conn, rid);
        Ok(Ok((mj, sys_mj, common_read, sys_id, room_users)))
    });

    match res {
        Ok(Ok((_mj, sys_mj, common_read, sys_id, room_users))) => {
            let _ = chat_notify_tx().send((token.clone(), sys_id));
            crate::signaling::broadcast_room_chat_comment(&token, sys_mj.clone(), common_read);
            crate::signaling::broadcast_room_chat_refresh(&token);
            for u in &room_users {
                crate::signaling::broadcast_user_conversations_refresh(u);
            }
            let mut resp = ocs_response(sys_mj, &headers, &uri);
            attach_chat_headers(&mut resp, None, common_read);
            resp
        }
        Ok(Err(PinErr::NotFound)) => ocs_error("Message not found", StatusCode::NOT_FOUND, &headers, &uri),
        Ok(Err(PinErr::Forbidden)) => ocs_error("Forbidden", StatusCode::FORBIDDEN, &headers, &uri),
        Err(e) => ocs_error(&e, StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
    }
}


pub async fn chat_unpin(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
    Path((_ver, token, msg_id)): Path<(String, String, i64)>,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };

    enum PinErr {
        NotFound,
        Forbidden,
    }

    let res = with_db(&state, |conn| {
        let Some((rid, rtype, ptype)) = find_room_for_user(conn, &token, &user)? else {
            return Ok(Err(PinErr::NotFound));
        };
        if rtype != ROOM_TYPE_ONE_TO_ONE && rtype != ROOM_TYPE_NOTE_TO_SELF && !is_moderator(ptype) {
            return Ok(Err(PinErr::Forbidden));
        }
        let exists: Option<i64> = conn
            .query_row(
                "SELECT id FROM talk_messages WHERE id = ?1 AND room_id = ?2",
                params![msg_id, rid],
                |r| r.get(0),
            )
            .optional()?;
        if exists.is_none() {
            return Ok(Err(PinErr::NotFound));
        }
        let ts = now_ts();
        conn.execute(
            "UPDATE talk_messages SET pinned_at = NULL, pinned_until = NULL, pinned_actor_id = NULL WHERE id = ?1",
            params![msg_id],
        )?;
        let next_pinned: Option<i64> = conn
            .query_row(
                "SELECT id FROM talk_messages WHERE room_id = ?1 AND pinned_at IS NOT NULL ORDER BY pinned_at DESC, id DESC LIMIT 1",
                params![rid],
                |r| r.get(0),
            )
            .optional()?;
        conn.execute(
            "UPDATE talk_rooms SET last_pinned_id = ?1, last_activity = ?2 WHERE id = ?3",
            params![next_pinned, ts, rid],
        )?;
        let sys_params = json!({
            "actor": { "type": "user", "id": user, "name": user }
        })
        .to_string();
        conn.execute(
            "INSERT INTO talk_messages (room_id, actor_type, actor_id, actor_display_name, timestamp, message, message_type, system_message, parent_id, message_parameters)
             VALUES (?1, 'users', ?2, ?2, ?3, '{actor} unpinned a message', 'system', 'message_unpinned', ?4, ?5)",
            params![rid, user, ts, msg_id, sys_params],
        )?;
        let sys_id = conn.last_insert_rowid();
        let sys_mj = load_message_by_id(conn, &token, sys_id)?
            .map(|m| format_message(conn, &m, true))
            .unwrap_or(Value::Null);
        let mj = load_message_by_id(conn, &token, msg_id)?
            .map(|m| format_message(conn, &m, true))
            .unwrap_or(Value::Null);
        let common_read = last_common_read_for_room(conn, rid);
        let room_users = room_user_ids(conn, rid);
        Ok(Ok((mj, sys_mj, common_read, sys_id, room_users)))
    });

    match res {
        Ok(Ok((_mj, sys_mj, common_read, sys_id, room_users))) => {
            let _ = chat_notify_tx().send((token.clone(), sys_id));
            crate::signaling::broadcast_room_chat_comment(&token, sys_mj.clone(), common_read);
            crate::signaling::broadcast_room_chat_refresh(&token);
            for u in &room_users {
                crate::signaling::broadcast_user_conversations_refresh(u);
            }
            let mut resp = ocs_response(sys_mj, &headers, &uri);
            attach_chat_headers(&mut resp, None, common_read);
            resp
        }
        Ok(Err(PinErr::NotFound)) => ocs_error("Message not found", StatusCode::NOT_FOUND, &headers, &uri),
        Ok(Err(PinErr::Forbidden)) => ocs_error("Forbidden", StatusCode::FORBIDDEN, &headers, &uri),
        Err(e) => ocs_error(&e, StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
    }
}


pub async fn chat_unpin_self(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
    Path((_ver, token, msg_id)): Path<(String, String, i64)>,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    let res = with_db(&state, |conn| {
        let Some((rid, _, _)) = find_room_for_user(conn, &token, &user)? else {
            return Ok(None);
        };
        let next_pinned: Option<i64> = conn
            .query_row(
                "SELECT id FROM talk_messages WHERE room_id = ?1 AND id != ?2 AND pinned_at IS NOT NULL ORDER BY pinned_at DESC, id DESC LIMIT 1",
                params![rid, msg_id],
                |r| r.get(0),
            )
            .optional()?;
        let _ = conn.execute(
            "UPDATE talk_rooms SET last_pinned_id = ?1 WHERE id = ?2 AND last_pinned_id = ?3",
            params![next_pinned, rid, msg_id],
        );
        Ok(Some(load_message_by_id(conn, &token, msg_id)?.map(|m| format_message(conn, &m, true)).unwrap_or(Value::Null)))
    });
    match res {
        Ok(Some(mj)) => {
            crate::signaling::broadcast_user_conversations_refresh(&user);
            ocs_response(mj, &headers, &uri)
        }
        Ok(None) => ocs_error("Room not found", StatusCode::NOT_FOUND, &headers, &uri),
        Err(e) => ocs_error(&e, StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
    }
}


pub async fn chat_reminder_get(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
    Path((_ver, token, msg_id)): Path<(String, String, i64)>,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    let res = with_db(&state, |conn| {
        let Some((rid, _, _)) = find_room_for_user(conn, &token, &user)? else {
            return Ok(None);
        };
        let ts: Option<i64> = conn
            .query_row(
                "SELECT timestamp FROM talk_reminders WHERE room_id = ?1 AND message_id = ?2 AND user_id = ?3",
                params![rid, msg_id, user],
                |r| r.get(0),
            )
            .optional()?;
        Ok(ts.map(|t| json!({ "timestamp": t, "messageId": msg_id, "userId": user })))
    });
    match res {
        Ok(Some(v)) => ocs_response(v, &headers, &uri),
        Ok(None) => ocs_error("Reminder not found", StatusCode::NOT_FOUND, &headers, &uri),
        Err(e) => ocs_error(&e, StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
    }
}


pub async fn chat_reminder_set(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
    Path((_ver, token, msg_id)): Path<(String, String, i64)>,
    body: Bytes,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    let params_val = parse_request_params(&headers, &uri, &body);
    let Some(remind_ts) = val_i64(&params_val, "timestamp").filter(|&t| t > 0) else {
        return ocs_error("Invalid timestamp", StatusCode::BAD_REQUEST, &headers, &uri);
    };
    let res = with_db(&state, |conn| {
        let Some((rid, _, _)) = find_room_for_user(conn, &token, &user)? else {
            return Ok(None);
        };
        let exists: Option<i64> = conn
            .query_row(
                "SELECT id FROM talk_messages WHERE id = ?1 AND room_id = ?2 AND deleted = 0",
                params![msg_id, rid],
                |r| r.get(0),
            )
            .optional()?;
        if exists.is_none() {
            return Ok(None);
        }
        conn.execute(
            "INSERT INTO talk_reminders (room_id, message_id, user_id, timestamp)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(message_id, user_id) DO UPDATE SET timestamp = excluded.timestamp",
            params![rid, msg_id, user, remind_ts],
        )?;
        Ok(Some(json!({ "timestamp": remind_ts, "messageId": msg_id, "userId": user })))
    });
    match res {
        Ok(Some(v)) => ocs_response(v, &headers, &uri),
        Ok(None) => ocs_error("Message not found", StatusCode::NOT_FOUND, &headers, &uri),
        Err(e) => ocs_error(&e, StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
    }
}


pub async fn chat_reminder_delete(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
    Path((_ver, token, msg_id)): Path<(String, String, i64)>,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    let res = with_db(&state, |conn| {
        let Some((rid, _, _)) = find_room_for_user(conn, &token, &user)? else {
            return Ok(false);
        };
        conn.execute(
            "DELETE FROM talk_reminders WHERE room_id = ?1 AND message_id = ?2 AND user_id = ?3",
            params![rid, msg_id, user],
        )?;
        Ok(true)
    });
    match res {
        Ok(true) => ocs_response(json!([]), &headers, &uri),
        Ok(false) => ocs_error("Room not found", StatusCode::NOT_FOUND, &headers, &uri),
        Err(e) => ocs_error(&e, StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
    }
}


pub async fn chat_share_overview(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
) -> Response {
    if check_basic_auth(&headers, &state).is_none() {
        return unauthorized();
    }
    ocs_response(
        json!({
            "audio": [],
            "deckcard": [],
            "file": [],
            "location": [],
            "media": [],
            "pinned": []
        }),
        &headers,
        &uri,
    )
}


#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatShareQuery {
    #[serde(default)]
    pub object_type: String,
    #[serde(default = "default_share_limit")]
    pub limit: i64,
}

fn default_share_limit() -> i64 {
    20
}

pub async fn chat_share_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
    Path((_ver, token)): Path<(String, String)>,
    Query(q): Query<ChatShareQuery>,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    let lim = q.limit.clamp(1, 100);
    let res = with_db(&state, |conn| {
        let Some((rid, _, _)) = find_room_for_user(conn, &token, &user)? else {
            return Ok(None);
        };
        if q.object_type == "pinned" {
            let mut stmt = conn.prepare(
                "SELECT id FROM talk_messages
                 WHERE room_id = ?1 AND deleted = 0 AND pinned_at IS NOT NULL
                 ORDER BY pinned_at DESC, id DESC
                 LIMIT ?2",
            )?;
            let ids: Vec<i64> = stmt
                .query_map(params![rid, lim], |r| r.get(0))?
                .filter_map(Result::ok)
                .collect();
            let mut out = serde_json::Map::new();
            for mid in &ids {
                if let Some(m) = load_message_by_id(conn, &token, *mid)? {
                    out.insert(
                        mid.to_string(),
                        format_message_for(conn, &m, true, Some(&user)),
                    );
                }
            }
            let last_given = ids.last().copied();
            let common_read = last_common_read_for_room(conn, rid);
            Ok(Some((Value::Object(out), last_given, common_read)))
        } else {
            let common_read = last_common_read_for_room(conn, rid);
            Ok(Some((json!([]), None, common_read)))
        }
    });
    match res {
        Ok(Some((v, last_given, common_read))) => {
            let mut resp = ocs_response(v, &headers, &uri);
            attach_chat_headers(&mut resp, last_given, common_read);
            resp
        }
        Ok(None) => ocs_error("Room not found", StatusCode::NOT_FOUND, &headers, &uri),
        Err(e) => ocs_error(&e, StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
    }
}


pub fn start_reminder_worker(state: AppState) {
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(5));
        loop {
            interval.tick().await;
            let now = now_ts();
            let due = with_db(&state, |conn| {
                let mut stmt = conn.prepare(
                    "SELECT r.message_id, r.user_id, rm.token, m.message
                     FROM talk_reminders r
                     JOIN talk_rooms rm ON rm.id = r.room_id
                     JOIN talk_messages m ON m.id = r.message_id
                     WHERE r.timestamp <= ?1",
                )?;
                let rows: Vec<(i64, String, String, String)> = stmt
                    .query_map(params![now], |row| {
                        Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
                    })?
                    .filter_map(Result::ok)
                    .collect();
                for (mid, uid, tok, msg) in &rows {
                    let link = format!("/index.php/call/{tok}#message_{mid}");
                    let _ = conn.execute(
                        "INSERT INTO talk_notifications (user_id, room_token, message_id, subject, message, ts, link)
                         VALUES (?1, ?2, ?3, 'Reminder', ?4, ?5, ?6)",
                        params![uid, tok, mid, msg, now, link],
                    );
                    let _ = conn.execute(
                        "DELETE FROM talk_reminders WHERE message_id = ?1 AND user_id = ?2",
                        params![mid, uid],
                    );
                }
                Ok(rows)
            });
            if let Ok(rows) = due {
                for (mid, uid, tok, msg) in rows {
                    let push_subj = format!("Reminder: {msg}");
                    let rec = vec![uid.clone()];
                    crate::push_proxy::dispatch_talk_push(&state, &rec, mid, &tok, &push_subj);
                    let _ = state.push_tx.send(std::sync::Arc::new(
                        crate::state::PushPayload::Notification { users: rec },
                    ));
                    crate::signaling::broadcast_user_conversations_refresh(&uid);
                }
            }
        }
    });
}


pub async fn chat_attachment_folder(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
    Path((_ver, token)): Path<(String, String)>,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    let is_member = with_db(&state, |conn| {
        Ok(find_room_for_user(conn, &token, &user)?.is_some())
    });
    match is_member {
        Ok(true) => {
            let talk_dir = state.user_root(&user).join("Talk");
            let _ = std::fs::create_dir_all(&talk_dir);
            ocs_response(
                json!({
                    "folder": "Talk",
                    "renames": {}
                }),
                &headers,
                &uri,
            )
        }
        Ok(false) => ocs_error("Room not found", StatusCode::NOT_FOUND, &headers, &uri),
        Err(e) => ocs_error(&e, StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
    }
}


pub async fn chat_message_context(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
    Path((_ver, token, msg_id)): Path<(String, String, i64)>,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    let res = with_db(&state, |conn| {
        let Some((rid, _, _)) = find_room_for_user(conn, &token, &user)? else {
            return Ok(None);
        };
        let ids: Vec<i64> = if msg_id <= 0 {
            let mut stmt = conn.prepare(
                "SELECT id FROM talk_messages WHERE room_id = ?1 ORDER BY id DESC LIMIT 50",
            )?;
            let mut rows: Vec<i64> = stmt
                .query_map(params![rid], |r| r.get(0))?
                .filter_map(Result::ok)
                .collect();
            rows.reverse();
            rows
        } else {
            let mut stmt = conn.prepare(
                "SELECT id FROM talk_messages WHERE room_id = ?1 AND id >= ?2 - 25 AND id <= ?2 + 25 ORDER BY id ASC",
            )?;
            let rows: Vec<i64> = stmt
                .query_map(params![rid, msg_id], |r| r.get(0))?
                .filter_map(Result::ok)
                .collect();
            rows
        };
        let mut out = Vec::with_capacity(ids.len());
        for id in &ids {
            if let Some(m) = load_message_by_id(conn, &token, *id)? {
                out.push(format_message_for(conn, &m, true, Some(&user)));
            }
        }
        let last_given = ids.last().copied();
        let common_read = last_common_read_for_room(conn, rid);
        Ok(Some((Value::Array(out), last_given, common_read)))
    });
    match res {
        Ok(Some((data, last_given, common_read))) => {
            let mut resp = ocs_response(data, &headers, &uri);
            attach_chat_headers(&mut resp, last_given, common_read);
            resp
        }
        Ok(None) => ocs_error("Room not found", StatusCode::NOT_FOUND, &headers, &uri),
        Err(e) => ocs_error(&e, StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
    }
}


pub(crate) fn post_shared_file_message(
    state: &AppState,
    user: &str,
    token: &str,
    file_id: i64,
    name: &str,
    rel_path: &str,
    size: u64,
    mimetype: &str,
    base_url: &str,
    reference_id: &str,
) -> Result<i64, String> {
    let preview_avail = if mimetype.starts_with("image/") {
        "yes"
    } else {
        "no"
    };
    let mparams = json!({
        "file": {
            "type": "file",
            "id": file_id.to_string(),
            "name": name,
            "path": format!("/{rel_path}"),
            "size": size.to_string(),
            "mimetype": mimetype,
            "preview-available": preview_avail,
            "link": format!("{}/index.php/f/{}", base_url.trim_end_matches('/'), file_id)
        }
    })
    .to_string();
    let msg_id = with_db(state, |conn| {
        let Some((rid, _, _)) = find_room_for_user(conn, token, user)? else {
            return Ok(None);
        };
        let ts = now_ts();
        conn.execute(
            "INSERT INTO talk_messages (room_id, actor_type, actor_id, actor_display_name, timestamp, message, message_type, system_message, reference_id, message_parameters)
             VALUES (?1, 'users', ?2, ?2, ?3, '{file}', 'comment', '', ?4, ?5)",
            params![rid, user, ts, reference_id, mparams],
        )?;
        let mid = conn.last_insert_rowid();
        conn.execute(
            "INSERT INTO talk_room_files (room_id, owner, rel_path, file_id) VALUES (?1, ?2, ?3, ?4)",
            params![rid, user, rel_path, file_id],
        )?;
        conn.execute("UPDATE talk_rooms SET last_activity = ?1 WHERE id = ?2", params![ts, rid])?;
        conn.execute(
            "UPDATE talk_participants SET last_read_message = MAX(last_read_message, ?1) WHERE room_id = ?2 AND user_id = ?3",
            params![mid, rid, user],
        )?;
        let recipients: Vec<String> = {
            let mut st = conn.prepare("SELECT user_id FROM talk_participants WHERE room_id = ?1 AND user_id != ?2")?;
            let rows: Vec<String> = st.query_map(params![rid, user], |r| r.get(0))?.filter_map(Result::ok).collect();
            rows
        };
        let link = format!("{}/index.php/call/{}#message_{}", base_url.trim_end_matches('/'), token, mid);
        let preview_msg = format!("Shared file: {name}");
        for rec in &recipients {
            let _ = conn.execute(
                "INSERT INTO talk_notifications (user_id, room_token, message_id, subject, message, ts, link)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![rec, token, mid, user, preview_msg, ts, link],
            );
        }
        Ok(Some((mid, recipients)))
    })?;
    let Some((mid, recipients)) = msg_id else {
        return Err("Not a participant of this conversation".to_string());
    };
    let _ = chat_notify_tx().send((token.to_string(), mid));
    crate::signaling::broadcast_room_chat_refresh(token);
    if !recipients.is_empty() {
        let push_subj = format!("{user} shared {name}");
        crate::push_proxy::dispatch_talk_push(&state, &recipients, mid, token, &push_subj);
        let _ = state.push_tx.send(std::sync::Arc::new(crate::state::PushPayload::Notification {
            users: recipients,
        }));
    }
    Ok(mid)
}


pub(crate) fn resolve_room_file_for_user(
    state: &AppState,
    user: &str,
    rel_path: &str,
) -> Option<std::path::PathBuf> {
    let clean = rel_path.trim_start_matches('/');
    let owner: Option<String> = with_db(state, |conn| {
        conn.query_row(
            "SELECT f.owner FROM talk_room_files f
             JOIN talk_participants p ON p.room_id = f.room_id AND p.user_id = ?1
             WHERE f.rel_path = ?2
             ORDER BY f.id DESC LIMIT 1",
            params![user, clean],
            |r| r.get(0),
        )
        .optional()
    })
    .ok()
    .flatten();
    owner.map(|o| state.user_root(&o).join(clean))
}


pub(crate) fn user_can_access_path(state: &AppState, user: &str, path: &std::path::Path) -> bool {
    let owner = state.users.keys().find(|u| path.starts_with(state.user_root(u)));
    let Some(owner) = owner else {
        return false;
    };
    let Ok(rel_os) = path.strip_prefix(state.user_root(owner)) else {
        return false;
    };
    let rel = rel_os.to_string_lossy().replace('\\', "/");
    with_db(state, |conn| {
        let hit: Option<i64> = conn
            .query_row(
                "SELECT 1 FROM talk_room_files f
                 JOIN talk_participants p ON p.room_id = f.room_id AND p.user_id = ?1
                 WHERE f.owner = ?2 AND f.rel_path = ?3
                 LIMIT 1",
                params![user, owner, rel],
                |r| r.get(0),
            )
            .optional()?;
        Ok(hit.is_some())
    })
    .unwrap_or(false)
}


pub async fn chat_unread(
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
        let max_id: i64 = conn
            .query_row(
                "SELECT COALESCE(MAX(id), 0) FROM talk_messages WHERE room_id = ?1",
                params![rid],
                |r| r.get(0),
            )
            .unwrap_or(0);
        let new_read = (max_id - 1).max(0);
        conn.execute(
            "UPDATE talk_participants SET last_read_message = ?1 WHERE room_id = ?2 AND user_id = ?3",
            params![new_read, rid, user],
        )?;
        build_room_json(conn, rid, &user, true, "0")
    });
    match res {
        Ok(Some(data)) => ocs_response(data, &headers, &uri),
        Ok(None) => ocs_error("Room not found", StatusCode::NOT_FOUND, &headers, &uri),
        Err(e) => ocs_error(&e, StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
    }
}


pub async fn chat_attachment_post(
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
    let raw_path = val_str(&params_val, "filePath").unwrap_or_default();
    let clean_path = raw_path
        .split('/')
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("/");
    let mut reference_id = val_str(&params_val, "referenceId").unwrap_or_default();
    if reference_id.is_empty() {
        if let Some(meta_raw) = val_str(&params_val, "talkMetaData") {
            if let Ok(mv) = serde_json::from_str::<Value>(&meta_raw) {
                if let Some(rid_s) = mv.get("referenceId").and_then(|v| v.as_str()) {
                    reference_id = rid_s.to_string();
                }
            }
        }
    }
    let desired_name = val_str(&params_val, "fileName")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty() && !s.contains('/') && !s.contains('\\') && s != "." && s != "..");
    let rel = match crate::security::normalize_client_path(&clean_path) {
        Some(r) => r,
        None => return ocs_error("File not found", StatusCode::NOT_FOUND, &headers, &uri),
    };
    let root = state.user_root(&user);
    let Some(mut target) = crate::security::safe_join(&root, &rel) else {
        return ocs_error("Unsafe path", StatusCode::BAD_REQUEST, &headers, &uri);
    };
    let mut final_rel = rel.clone();
    if let Some(dn) = desired_name {
        if let Some(parent) = target.parent() {
            let cur_name = target.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if cur_name != dn && target.exists() {
                let mut cand = parent.join(&dn);
                if cand.exists() {
                    let stem = std::path::Path::new(&dn)
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or(&dn);
                    let ext = std::path::Path::new(&dn)
                        .extension()
                        .and_then(|e| e.to_str())
                        .unwrap_or("");
                    for idx in 1..1000 {
                        let alt = if ext.is_empty() {
                            format!("{stem} ({idx})")
                        } else {
                            format!("{stem} ({idx}).{ext}")
                        };
                        let p = parent.join(&alt);
                        if !p.exists() {
                            cand = p;
                            break;
                        }
                    }
                }
                if std::fs::rename(&target, &cand).is_ok() {
                    crate::index::fileid_move(&state, &target, &cand);
                    crate::index::db_remove_prefix(&state, &target);
                    crate::index::update_file(&state, &cand);
                    target = cand;
                    if let Ok(r) = target.strip_prefix(&root) {
                        final_rel = r.to_string_lossy().replace('\\', "/");
                    }
                }
            }
        }
    }
    let Ok(md) = std::fs::metadata(&target) else {
        return ocs_error("File not found", StatusCode::NOT_FOUND, &headers, &uri);
    };
    let name = target
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let fid = crate::util::file_id_of(&state, &target) as i64;
    let mime = crate::util::guess_mime(&name);
    let base_url = crate::util::public_base_url(&state, &headers, &uri);

    let mid = match post_shared_file_message(&state, &user, &token, fid, &name, &final_rel, md.len(), mime, &base_url, &reference_id) {
        Ok(id) => id,
        Err(e) => return ocs_error(&e, StatusCode::FORBIDDEN, &headers, &uri),
    };
    let msg_json = with_db(&state, |conn| {
        Ok(load_message_by_id(conn, &token, mid)?.map(|m| format_message_for(conn, &m, true, Some(&user))))
    });
    match msg_json {
        Ok(Some(mj)) => {
            let mut resp = ocs_response(mj, &headers, &uri);
            *resp.status_mut() = StatusCode::CREATED;
            resp
        }
        Ok(None) => ocs_error("Message not found", StatusCode::NOT_FOUND, &headers, &uri),
        Err(e) => ocs_error(&e, StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
    }
}


fn load_reactions_map(conn: &Connection, msg_id: i64) -> rusqlite::Result<Value> {
    let mut stmt = conn.prepare(
        "SELECT reaction, user_id, timestamp FROM talk_reactions WHERE message_id = ?1 ORDER BY id ASC",
    )?;
    let mut map = serde_json::Map::new();
    let rows = stmt.query_map(params![msg_id], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?))
    })?;
    for row in rows.filter_map(Result::ok) {
        let (emoji, uid, ts) = row;
        let entry = map.entry(emoji).or_insert_with(|| Value::Array(Vec::new()));
        if let Value::Array(arr) = entry {
            arr.push(json!({
                "actorType": "users",
                "actorId": uid,
                "actorDisplayName": uid,
                "timestamp": ts
            }));
        }
    }
    Ok(Value::Object(map))
}


pub async fn reaction_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
    Path((_ver, token, msg_id)): Path<(String, String, i64)>,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    let res = with_db(&state, |conn| {
        if find_room_for_user(conn, &token, &user)?.is_none() {
            return Ok(None);
        }
        Ok(Some(load_reactions_map(conn, msg_id)?))
    });
    match res {
        Ok(Some(data)) => ocs_response(data, &headers, &uri),
        Ok(None) => ocs_error("Room not found", StatusCode::NOT_FOUND, &headers, &uri),
        Err(e) => ocs_error(&e, StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
    }
}


pub async fn reaction_add(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
    Path((_ver, token, msg_id)): Path<(String, String, i64)>,
    body: Bytes,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    let params_val = parse_request_params(&headers, &uri, &body);
    let reaction = val_str(&params_val, "reaction").unwrap_or_default();
    if reaction.trim().is_empty() {
        return ocs_error("Missing reaction", StatusCode::BAD_REQUEST, &headers, &uri);
    }
    let res = with_db(&state, |conn| {
        let Some((rid, _, ptype)) = find_room_for_user(conn, &token, &user)? else {
            return Ok(Err(StatusCode::NOT_FOUND));
        };
        let (eff_perms, _, _, read_only, _, _) =
            resolve_room_perms(conn, rid, &user, ptype)?;
        if !is_moderator(ptype) && (read_only != 0 || (eff_perms & PERM_REACT) == 0) {
            return Ok(Err(StatusCode::FORBIDDEN));
        }
        let exists: Option<i64> = conn
            .query_row("SELECT id FROM talk_messages WHERE id = ?1 AND room_id = ?2", params![msg_id, rid], |r| r.get(0))
            .optional()?;
        if exists.is_none() {
            return Ok(Err(StatusCode::NOT_FOUND));
        }
        let ts = now_ts();
        conn.execute(
            "INSERT OR IGNORE INTO talk_reactions (message_id, user_id, reaction, timestamp) VALUES (?1, ?2, ?3, ?4)",
            params![msg_id, user, reaction, ts],
        )?;
        let mj = load_message_by_id(conn, &token, msg_id)?
            .map(|m| {
                let parent = format_message_for(conn, &m, true, None);
                json!({
                    "id": -msg_id,
                    "token": token,
                    "actorType": "users",
                    "actorId": user,
                    "actorDisplayName": user,
                    "timestamp": ts,
                    "message": reaction,
                    "messageParameters": {},
                    "systemMessage": "reaction",
                    "messageType": "system",
                    "isReplyable": false,
                    "referenceId": "",
                    "reactions": {},
                    "markdown": false,
                    "parent": parent
                })
            });
        let cr = last_common_read_for_room(conn, rid);
        Ok(Ok((load_reactions_map(conn, msg_id)?, mj, cr)))
    });
    match res {
        Ok(Ok((data, mj, cr))) => {
            record_recent_reaction(&token, msg_id);
            let _ = chat_notify_tx().send((token.clone(), -msg_id));
            if let Some(m) = mj {
                crate::signaling::broadcast_room_chat_comment(&token, m, cr);
            } else {
                crate::signaling::broadcast_room_chat_refresh(&token);
            }
            let mut resp = ocs_response(data, &headers, &uri);
            *resp.status_mut() = StatusCode::CREATED;
            resp
        }
        Ok(Err(StatusCode::FORBIDDEN)) => ocs_error("Forbidden", StatusCode::FORBIDDEN, &headers, &uri),
        Ok(Err(_)) => ocs_error("Not found", StatusCode::NOT_FOUND, &headers, &uri),
        Err(e) => ocs_error(&e, StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
    }
}


pub async fn reaction_delete(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
    Path((_ver, token, msg_id)): Path<(String, String, i64)>,
    body: Bytes,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    let params_val = parse_request_params(&headers, &uri, &body);
    let reaction = val_str(&params_val, "reaction").unwrap_or_default();
    let res = with_db(&state, |conn| {
        let Some((rid, _, ptype)) = find_room_for_user(conn, &token, &user)? else {
            return Ok(Err(StatusCode::NOT_FOUND));
        };
        let (eff_perms, _, _, read_only, _, _) =
            resolve_room_perms(conn, rid, &user, ptype)?;
        if !is_moderator(ptype) && (read_only != 0 || (eff_perms & PERM_REACT) == 0) {
            return Ok(Err(StatusCode::FORBIDDEN));
        }
        conn.execute(
            "DELETE FROM talk_reactions WHERE message_id = ?1 AND user_id = ?2 AND reaction = ?3",
            params![msg_id, user, reaction],
        )?;
        let ts = now_ts();
        let mj = load_message_by_id(conn, &token, msg_id)?
            .map(|m| {
                let parent = format_message_for(conn, &m, true, None);
                json!({
                    "id": -msg_id,
                    "token": token,
                    "actorType": "users",
                    "actorId": user,
                    "actorDisplayName": user,
                    "timestamp": ts,
                    "message": reaction,
                    "messageParameters": {},
                    "systemMessage": "reaction_revoked",
                    "messageType": "system",
                    "isReplyable": false,
                    "referenceId": "",
                    "reactions": {},
                    "markdown": false,
                    "parent": parent
                })
            });
        let cr = last_common_read_for_room(conn, rid);
        Ok(Ok((load_reactions_map(conn, msg_id)?, mj, cr)))
    });
    match res {
        Ok(Ok((data, mj, cr))) => {
            record_recent_reaction(&token, msg_id);
            let _ = chat_notify_tx().send((token.clone(), -msg_id));
            if let Some(m) = mj {
                crate::signaling::broadcast_room_chat_comment(&token, m, cr);
            } else {
                crate::signaling::broadcast_room_chat_refresh(&token);
            }
            ocs_response(data, &headers, &uri)
        }
        Ok(Err(StatusCode::FORBIDDEN)) => ocs_error("Forbidden", StatusCode::FORBIDDEN, &headers, &uri),
        Ok(Err(_)) => ocs_error("Not found", StatusCode::NOT_FOUND, &headers, &uri),
        Err(e) => ocs_error(&e, StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
    }
}


pub(crate) fn unified_search_messages(
    state: &AppState,
    user: &str,
    provider: &str,
    term_lc: &str,
    from_param: &str,
    limit: usize,
    offset: usize,
    base_url: &str,
) -> Value {
    let base = base_url.trim_end_matches('/');
    let mut room_filter = String::new();
    if provider == "talk-message-current" && !from_param.is_empty() {
        // e.g. /call/<token> or /index.php/call/<token>
        if let Some(tok) = from_param.trim_end_matches('/').rsplit('/').next() {
            room_filter = tok.to_string();
        }
    }

    if provider == "talk-conversations" {
        let entries = with_db(state, |conn| {
            let mut stmt = conn.prepare(
                "SELECT r.id, r.token, r.room_type, r.name
                 FROM talk_rooms r
                 JOIN talk_participants p ON p.room_id = r.id AND p.user_id = ?1
                 ORDER BY r.last_activity DESC",
            )?;
            let rows: Vec<(i64, String, i64, String)> = stmt
                .query_map(params![user], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
                .filter_map(Result::ok)
                .collect();
            let mut out = Vec::new();
            for (rid, token, rtype, name) in rows {
                let (disp, _) = resolve_room_display_name(conn, rid, rtype, &name, user);
                if !term_lc.is_empty() && !disp.to_lowercase().contains(term_lc) {
                    continue;
                }
                out.push(json!({
                    "thumbnailUrl": format!("{base}/ocs/v2.php/apps/spreed/api/v1/room/{token}/avatar"),
                    "title": disp,
                    "subline": "",
                    "resourceUrl": format!("{base}/index.php/call/{token}"),
                    "icon": "icon-talk",
                    "rounded": true,
                    "attributes": { "conversation": token }
                }));
            }
            Ok(out)
        })
        .unwrap_or_default();
        let slice: Vec<Value> = entries.into_iter().skip(offset).take(limit).collect();
        return json!({
            "name": "Conversations",
            "isPaginated": false,
            "entries": slice,
            "cursor": Value::Null
        });
    }

    let entries = with_db(state, |conn| {
        let mut stmt = conn.prepare(
            "SELECT m.id, r.id, r.token, r.room_type, r.name, m.actor_id, m.actor_display_name, m.timestamp, m.message
             FROM talk_messages m
             JOIN talk_rooms r ON r.id = m.room_id
             JOIN talk_participants p ON p.room_id = r.id AND p.user_id = ?1
             WHERE m.deleted = 0 AND m.message_type = 'comment'
             ORDER BY m.id DESC",
        )?;
        let rows: Vec<(i64, i64, String, i64, String, String, String, i64, String)> = stmt
            .query_map(params![user], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                    r.get(8)?,
                ))
            })?
            .filter_map(Result::ok)
            .collect();

        let mut out = Vec::new();
        for (mid, rid, token, rtype, rname, actor_id, actor_disp, ts, msg) in rows {
            if !room_filter.is_empty() && token != room_filter {
                continue;
            }
            if !term_lc.is_empty() && !msg.to_lowercase().contains(term_lc) {
                continue;
            }
            let (room_disp, _) = resolve_room_display_name(conn, rid, rtype, &rname, user);
            let title = if rtype == ROOM_TYPE_ONE_TO_ONE {
                actor_disp.clone()
            } else {
                format!("{actor_disp} in {room_disp}")
            };
            out.push(json!({
                "thumbnailUrl": format!("{base}/index.php/avatar/{actor_id}/512"),
                "title": title,
                "subline": msg,
                "resourceUrl": format!("{base}/index.php/call/{token}#message_{mid}"),
                "icon": "icon-talk",
                "rounded": true,
                "attributes": {
                    "conversation": token,
                    "messageId": mid.to_string(),
                    "actorType": "users",
                    "actorId": actor_id,
                    "timestamp": ts.to_string()
                }
            }));
            if out.len() >= offset + limit {
                break;
            }
        }
        Ok(out)
    })
    .unwrap_or_default();

    let slice: Vec<Value> = entries.into_iter().skip(offset).take(limit).collect();
    json!({
        "name": "Messages",
        "isPaginated": false,
        "entries": slice,
        "cursor": Value::Null
    })
}


pub async fn chat_mentions(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
    Path((_ver, token)): Path<(String, String)>,
    Query(q): Query<AutocompleteQuery>,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    let needle = q.search.trim().to_ascii_lowercase();
    let lim = q.limit.clamp(1, 50);
    let res = with_db(&state, |conn| {
        let Some((rid, rtype, ptype)) = find_room_for_user(conn, &token, &user)? else {
            return Ok(None);
        };
        let mention_perms: i64 = conn
            .query_row(
                "SELECT COALESCE(mention_permissions, 0) FROM talk_rooms WHERE id = ?1",
                params![rid],
                |r| r.get(0),
            )
            .unwrap_or(0);
        let allow_all = (rtype == ROOM_TYPE_GROUP || rtype == ROOM_TYPE_PUBLIC)
            && (mention_perms == 0 || is_moderator(ptype));
        let mut stmt = conn.prepare(
            "SELECT user_id FROM talk_participants WHERE room_id = ?1 ORDER BY user_id ASC",
        )?;
        let uids: Vec<String> = stmt
            .query_map(params![rid], |r| r.get(0))?
            .filter_map(Result::ok)
            .collect();
        let mut out = Vec::new();
        if allow_all && (needle.is_empty() || "all".contains(&needle)) {
            out.push(json!({
                "id": "all",
                "label": "all",
                "source": "calls",
                "mentionId": "all"
            }));
        }
        for uid in uids {
            if uid == user {
                continue;
            }
            if !needle.is_empty() && !uid.to_ascii_lowercase().contains(&needle) {
                continue;
            }
            let ust = crate::user_status::load_status_for_conn(conn, &uid);
            out.push(json!({
                "id": uid,
                "label": uid,
                "source": "users",
                "mentionId": uid,
                "status": ust["status"],
                "statusIcon": ust["icon"],
                "statusMessage": ust["message"],
                "statusClearAt": ust["clearAt"]
            }));
            if out.len() >= lim {
                break;
            }
        }
        Ok(Some(Value::Array(out)))
    });
    match res {
        Ok(Some(data)) => ocs_response(data, &headers, &uri),
        Ok(None) => ocs_error("Room not found", StatusCode::NOT_FOUND, &headers, &uri),
        Err(e) => ocs_error(&e, StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
    }
}


