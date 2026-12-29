use super::*;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomsListQuery {
    #[serde(default = "default_true")]
    pub include_last_message: bool,
}


pub async fn rooms_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
    Query(q): Query<RoomsListQuery>,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    let res = with_db(&state, |conn| {
        let mut stmt = conn.prepare(
            "SELECT r.id FROM talk_rooms r
             JOIN talk_participants p ON p.room_id = r.id AND p.user_id = ?1
             ORDER BY r.last_activity DESC, r.id DESC",
        )?;
        let ids: Vec<i64> = stmt
            .query_map(params![user], |r| r.get(0))?
            .filter_map(Result::ok)
            .collect();
        let mut rooms = Vec::with_capacity(ids.len());
        for rid in ids {
            if let Some(rjson) = build_room_json(conn, rid, &user, q.include_last_message, "0")? {
                rooms.push(rjson);
            }
        }
        Ok(Value::Array(rooms))
    });
    match res {
        Ok(data) => ocs_response(data, &headers, &uri),
        Err(e) => ocs_error(&e, StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
    }
}


pub async fn room_note_to_self(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    let res = with_db(&state, |conn| {
        let rid = ensure_note_to_self_room(conn, &user)?;
        build_room_json(conn, rid, &user, true, "0")
    });
    match res {
        Ok(Some(data)) => ocs_response(data, &headers, &uri),
        Ok(None) => ocs_error("Room not found", StatusCode::NOT_FOUND, &headers, &uri),
        Err(e) => ocs_error(&e, StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
    }
}


pub async fn room_create(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
    body: Bytes,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    let params_val = parse_request_params(&headers, &uri, &body);
    let room_type = val_i64(&params_val, "roomType").unwrap_or(ROOM_TYPE_GROUP);
    let invite = val_str(&params_val, "invite").unwrap_or_default();
    let room_name = val_str(&params_val, "roomName").unwrap_or_default();

    if room_type == ROOM_TYPE_NOTE_TO_SELF {
        return room_note_to_self(State(state), headers, uri).await;
    }

    if room_type == ROOM_TYPE_ONE_TO_ONE {
        if invite.is_empty() || !user_exists(&state, &invite) {
            return ocs_error("Invited user not found", StatusCode::NOT_FOUND, &headers, &uri);
        }
        if invite == user {
            return room_note_to_self(State(state), headers, uri).await;
        }
        let res = with_db(&state, |conn| {
            let existing: Option<i64> = conn
                .query_row(
                    "SELECT r.id FROM talk_rooms r
                     JOIN talk_participants p1 ON p1.room_id = r.id AND p1.user_id = ?1
                     JOIN talk_participants p2 ON p2.room_id = r.id AND p2.user_id = ?2
                     WHERE r.room_type = ?3
                     LIMIT 1",
                    params![user, invite, ROOM_TYPE_ONE_TO_ONE],
                    |r| r.get(0),
                )
                .optional()?;
            if let Some(rid) = existing {
                let rjson = build_room_json(conn, rid, &user, true, "0")?;
                return Ok((false, rjson));
            }
            let token = gen_token();
            let ts = now_ts();
            conn.execute(
                "INSERT INTO talk_rooms (token, room_type, name, display_name, created_by, last_activity)
                 VALUES (?1, ?2, '', '', ?3, ?4)",
                params![token, ROOM_TYPE_ONE_TO_ONE, user, ts],
            )?;
            let rid = conn.last_insert_rowid();
            conn.execute(
                "INSERT INTO talk_participants (room_id, user_id, participant_type) VALUES (?1, ?2, ?3)",
                params![rid, user, PARTICIPANT_OWNER],
            )?;
            conn.execute(
                "INSERT INTO talk_participants (room_id, user_id, participant_type) VALUES (?1, ?2, ?3)",
                params![rid, invite, PARTICIPANT_OWNER],
            )?;
            let rjson = build_room_json(conn, rid, &user, true, "0")?;
            Ok((true, rjson))
        });
        return match res {
            Ok((created, Some(data))) => {
                if created {
                    crate::signaling::broadcast_user_conversations_refresh(&invite);
                }
                let mut resp = ocs_response(data, &headers, &uri);
                if created {
                    *resp.status_mut() = StatusCode::CREATED;
                }
                resp
            }
            Ok((_, None)) => ocs_error("Failed to create room", StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
            Err(e) => ocs_error(&e, StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
        };
    }

    if room_type != ROOM_TYPE_GROUP && room_type != ROOM_TYPE_PUBLIC {
        return ocs_error("Unsupported room type", StatusCode::BAD_REQUEST, &headers, &uri);
    }

    let mut extra_users: Vec<String> = Vec::new();
    if !invite.is_empty() && invite != user && user_exists(&state, &invite) {
        extra_users.push(invite);
    }
    if let Some(Value::Array(arr)) = params_val.get("participants") {
        for item in arr {
            if let Some(u) = item.as_str() {
                if !u.is_empty() && u != user && user_exists(&state, u) && !extra_users.contains(&u.to_string()) {
                    extra_users.push(u.to_string());
                }
            }
        }
    }

    let res = with_db(&state, |conn| {
        let token = gen_token();
        let ts = now_ts();
        conn.execute(
            "INSERT INTO talk_rooms (token, room_type, name, display_name, created_by, last_activity)
             VALUES (?1, ?2, ?3, ?3, ?4, ?5)",
            params![token, room_type, room_name, user, ts],
        )?;
        let rid = conn.last_insert_rowid();
        conn.execute(
            "INSERT INTO talk_participants (room_id, user_id, participant_type) VALUES (?1, ?2, ?3)",
            params![rid, user, PARTICIPANT_OWNER],
        )?;
        for u in &extra_users {
            conn.execute(
                "INSERT OR IGNORE INTO talk_participants (room_id, user_id, participant_type) VALUES (?1, ?2, ?3)",
                params![rid, u, PARTICIPANT_USER],
            )?;
        }
        build_room_json(conn, rid, &user, true, "0")
    });

    match res {
        Ok(Some(data)) => {
            for u in &extra_users {
                crate::signaling::broadcast_user_conversations_refresh(u);
            }
            let mut resp = ocs_response(data, &headers, &uri);
            *resp.status_mut() = StatusCode::CREATED;
            resp
        }
        Ok(None) => ocs_error("Failed to create room", StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
        Err(e) => ocs_error(&e, StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
    }
}


pub async fn room_get(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
    Path((_ver, token)): Path<(String, String)>,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    let res = with_db(&state, |conn| {
        if let Some((rid, _, _)) = find_room_for_user(conn, &token, &user)? {
            return build_room_json(conn, rid, &user, true, "0");
        }
        let pub_row = conn
            .query_row(
                "SELECT id, token, room_type, name, display_name, object_type, object_id, last_activity, read_only
                 FROM talk_rooms
                 WHERE token = ?1 AND (room_type = ?2 OR listable > 0)",
                params![token, ROOM_TYPE_PUBLIC],
                |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, i64>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, String>(4)?,
                        r.get::<_, String>(5)?,
                        r.get::<_, String>(6)?,
                        r.get::<_, i64>(7)?,
                        r.get::<_, i64>(8)?,
                    ))
                },
            )
            .optional()?;
        if let Some((id, tok, rtype, name, disp, otype, oid, last_act, ro)) = pub_row {
            let dname = if !disp.is_empty() {
                disp
            } else if !name.is_empty() {
                name.clone()
            } else {
                "Public room".to_string()
            };
            let mut obj = serde_json::Map::new();
            obj.insert("id".into(), json!(id));
            obj.insert("token".into(), json!(tok));
            obj.insert("type".into(), json!(rtype));
            obj.insert("name".into(), json!(name));
            obj.insert("displayName".into(), json!(dname));
            obj.insert("objectType".into(), json!(otype));
            obj.insert("objectId".into(), json!(oid));
            obj.insert("participantType".into(), json!(0));
            obj.insert("participantFlags".into(), json!(0));
            obj.insert("readOnly".into(), json!(ro));
            obj.insert("hasPassword".into(), json!(false));
            obj.insert("hasCall".into(), json!(false));
            obj.insert("canStartCall".into(), json!(false));
            obj.insert("lastActivity".into(), json!(last_act));
            obj.insert("isFavorite".into(), json!(false));
            obj.insert("notificationLevel".into(), json!(0));
            obj.insert("notificationCalls".into(), json!(0));
            obj.insert("lobbyState".into(), json!(0));
            obj.insert("lobbyTimer".into(), json!(0));
            obj.insert("sipEnabled".into(), json!(0));
            obj.insert("canEnableSIP".into(), json!(false));
            obj.insert("actorType".into(), json!("users"));
            obj.insert("actorId".into(), json!(user));
            obj.insert("attendeeId".into(), json!(0));
            obj.insert("attendeePin".into(), Value::Null);
            obj.insert("attendeePermissions".into(), json!(0));
            obj.insert("defaultPermissions".into(), json!(DEFAULT_PERMISSIONS));
            obj.insert("callPermissions".into(), json!(0));
            obj.insert("permissions".into(), json!(DEFAULT_PERMISSIONS));
            obj.insert("sessionId".into(), json!("0"));
            obj.insert("lastPing".into(), json!(0));
            obj.insert("lastReadMessage".into(), json!(0));
            obj.insert("lastCommonReadMessage".into(), json!(0));
            obj.insert("unreadMessages".into(), json!(0));
            obj.insert("unreadMention".into(), json!(false));
            obj.insert("unreadMentionDirect".into(), json!(false));
            obj.insert("canLeaveConversation".into(), json!(true));
            obj.insert("canDeleteConversation".into(), json!(false));
            obj.insert("description".into(), json!(""));
            obj.insert("avatarVersion".into(), json!(""));
            obj.insert("isCustomAvatar".into(), json!(false));
            obj.insert("callFlag".into(), json!(0));
            obj.insert("callRecording".into(), json!(0));
            obj.insert("callStartTime".into(), json!(0));
            obj.insert("recordingConsent".into(), json!(0));
            obj.insert("listable".into(), json!(1));
            obj.insert("messageExpiration".into(), json!(0));
            obj.insert("isArchived".into(), json!(false));
            obj.insert("mentionPermissions".into(), json!(0));
            return Ok(Some(Value::Object(obj)));
        }
        Ok(None)
    });
    match res {
        Ok(Some(data)) => ocs_response(data, &headers, &uri),
        Ok(None) => ocs_error("Room not found", StatusCode::NOT_FOUND, &headers, &uri),
        Err(e) => ocs_error(&e, StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
    }
}


pub async fn room_delete(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
    Path((_ver, token)): Path<(String, String)>,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    let res = with_db(&state, |conn| {
        let Some((rid, rtype, ptype)) = find_room_for_user(conn, &token, &user)? else {
            return Ok(false);
        };
        if rtype == ROOM_TYPE_ONE_TO_ONE || ptype != PARTICIPANT_OWNER {
            conn.execute(
                "DELETE FROM talk_participants WHERE room_id = ?1 AND user_id = ?2",
                params![rid, user],
            )?;
        } else {
            conn.execute("DELETE FROM talk_rooms WHERE id = ?1", params![rid])?;
        }
        Ok(true)
    });
    match res {
        Ok(true) => ocs_response(json!([]), &headers, &uri),
        Ok(false) => ocs_error("Room not found", StatusCode::NOT_FOUND, &headers, &uri),
        Err(e) => ocs_error(&e, StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
    }
}


pub async fn room_favorite_set(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
    Path((_ver, token)): Path<(String, String)>,
) -> Response {
    set_favorite_inner(state, headers, uri, token, true).await
}


pub async fn room_favorite_unset(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
    Path((_ver, token)): Path<(String, String)>,
) -> Response {
    set_favorite_inner(state, headers, uri, token, false).await
}


async fn set_favorite_inner(
    state: AppState,
    headers: HeaderMap,
    uri: Uri,
    token: String,
    fav: bool,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    let res = with_db(&state, |conn| {
        let Some((rid, _, _)) = find_room_for_user(conn, &token, &user)? else {
            return Ok(None);
        };
        conn.execute(
            "UPDATE talk_participants SET is_favorite = ?1 WHERE room_id = ?2 AND user_id = ?3",
            params![if fav { 1 } else { 0 }, rid, user],
        )?;
        build_room_json(conn, rid, &user, true, "0")
    });
    match res {
        Ok(Some(data)) => ocs_response(data, &headers, &uri),
        Ok(None) => ocs_error("Room not found", StatusCode::NOT_FOUND, &headers, &uri),
        Err(e) => ocs_error(&e, StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
    }
}


#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListedRoomsQuery {
    #[serde(default)]
    pub search_term: String,
}


pub async fn listed_rooms(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
    Query(q): Query<ListedRoomsQuery>,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    let needle = q.search_term.trim().to_ascii_lowercase();
    let res = with_db(&state, |conn| {
        let mut stmt = conn.prepare(
            "SELECT id, token, room_type, name, display_name, object_type, object_id, last_activity, read_only
             FROM talk_rooms
             WHERE (room_type = ?1 OR listable > 0)
               AND id NOT IN (SELECT room_id FROM talk_participants WHERE user_id = ?2)
             ORDER BY last_activity DESC, id DESC",
        )?;
        let rows: Vec<Value> = stmt
            .query_map(params![ROOM_TYPE_PUBLIC, user], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, String>(6)?,
                    r.get::<_, i64>(7)?,
                    r.get::<_, i64>(8)?,
                ))
            })?
            .filter_map(Result::ok)
            .filter(|(_, _, _, name, disp, _, _, _, _)| {
                if needle.is_empty() {
                    true
                } else {
                    name.to_ascii_lowercase().contains(&needle)
                        || disp.to_ascii_lowercase().contains(&needle)
                }
            })
            .map(|(id, token, rtype, name, disp, otype, oid, last_act, ro)| {
                let dname = if !disp.is_empty() {
                    disp
                } else if !name.is_empty() {
                    name.clone()
                } else {
                    "Public room".to_string()
                };
                let mut obj = serde_json::Map::new();
                obj.insert("id".into(), json!(id));
                obj.insert("token".into(), json!(token));
                obj.insert("type".into(), json!(rtype));
                obj.insert("name".into(), json!(name));
                obj.insert("displayName".into(), json!(dname));
                obj.insert("objectType".into(), json!(otype));
                obj.insert("objectId".into(), json!(oid));
                obj.insert("participantType".into(), json!(0));
                obj.insert("participantFlags".into(), json!(0));
                obj.insert("readOnly".into(), json!(ro));
                obj.insert("hasPassword".into(), json!(false));
                obj.insert("hasCall".into(), json!(false));
                obj.insert("canStartCall".into(), json!(false));
                obj.insert("lastActivity".into(), json!(last_act));
                obj.insert("isFavorite".into(), json!(false));
                obj.insert("notificationLevel".into(), json!(0));
                obj.insert("notificationCalls".into(), json!(0));
                obj.insert("lobbyState".into(), json!(0));
                obj.insert("lobbyTimer".into(), json!(0));
                obj.insert("sipEnabled".into(), json!(0));
                obj.insert("canEnableSIP".into(), json!(false));
                obj.insert("actorType".into(), json!("users"));
                obj.insert("actorId".into(), json!(user));
                obj.insert("attendeeId".into(), json!(0));
                obj.insert("attendeePin".into(), Value::Null);
                obj.insert("attendeePermissions".into(), json!(DEFAULT_PERMISSIONS));
                obj.insert("defaultPermissions".into(), json!(DEFAULT_PERMISSIONS));
                obj.insert("callPermissions".into(), json!(0));
                obj.insert("permissions".into(), json!(DEFAULT_PERMISSIONS));
                obj.insert("sessionId".into(), json!("0"));
                obj.insert("lastPing".into(), json!(0));
                obj.insert("lastReadMessage".into(), json!(0));
                obj.insert("lastCommonReadMessage".into(), json!(0));
                obj.insert("unreadMessages".into(), json!(0));
                obj.insert("unreadMention".into(), json!(false));
                obj.insert("unreadMentionDirect".into(), json!(false));
                obj.insert("canLeaveConversation".into(), json!(true));
                obj.insert("canDeleteConversation".into(), json!(false));
                obj.insert("description".into(), json!(""));
                obj.insert("avatarVersion".into(), json!(""));
                obj.insert("isCustomAvatar".into(), json!(false));
                obj.insert("callFlag".into(), json!(0));
                obj.insert("callRecording".into(), json!(0));
                obj.insert("callStartTime".into(), json!(0));
                obj.insert("recordingConsent".into(), json!(0));
                obj.insert("listable".into(), json!(1));
                obj.insert("messageExpiration".into(), json!(0));
                obj.insert("isArchived".into(), json!(false));
                obj.insert("mentionPermissions".into(), json!(0));
                Value::Object(obj)
            })
            .collect();
        Ok(Value::Array(rows))
    });
    match res {
        Ok(data) => ocs_response(data, &headers, &uri),
        Err(e) => ocs_error(&e, StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
    }
}


pub async fn room_breakout_rooms(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
) -> Response {
    if check_basic_auth(&headers, &state).is_none() {
        return unauthorized();
    }
    ocs_response(json!([]), &headers, &uri)
}


pub async fn room_rename(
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
    let room_name = val_str(&params_val, "roomName").unwrap_or_default();
    let res = with_db(&state, |conn| {
        let Some((rid, _, ptype)) = find_room_for_user(conn, &token, &user)? else {
            return Ok(Err(StatusCode::NOT_FOUND));
        };
        if !is_moderator(ptype) {
            return Ok(Err(StatusCode::FORBIDDEN));
        }
        conn.execute(
            "UPDATE talk_rooms SET name = ?1, display_name = ?1 WHERE id = ?2",
            params![room_name, rid],
        )?;
        Ok(Ok(build_room_json(conn, rid, &user, true, "0")?))
    });
    match res {
        Ok(Ok(Some(data))) => ocs_response(data, &headers, &uri),
        Ok(Ok(None)) | Ok(Err(StatusCode::NOT_FOUND)) => ocs_error("Room not found", StatusCode::NOT_FOUND, &headers, &uri),
        Ok(Err(st)) => ocs_error("Forbidden", st, &headers, &uri),
        Err(e) => ocs_error(&e, StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
    }
}


pub async fn room_set_description(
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
    let description = val_str(&params_val, "description").unwrap_or_default();
    let res = with_db(&state, |conn| {
        let Some((rid, _, ptype)) = find_room_for_user(conn, &token, &user)? else {
            return Ok(Err(StatusCode::NOT_FOUND));
        };
        if !is_moderator(ptype) {
            return Ok(Err(StatusCode::FORBIDDEN));
        }
        conn.execute(
            "UPDATE talk_rooms SET description = ?1 WHERE id = ?2",
            params![description, rid],
        )?;
        Ok(Ok(build_room_json(conn, rid, &user, true, "0")?))
    });
    match res {
        Ok(Ok(Some(data))) => ocs_response(data, &headers, &uri),
        Ok(Ok(None)) | Ok(Err(StatusCode::NOT_FOUND)) => ocs_error("Room not found", StatusCode::NOT_FOUND, &headers, &uri),
        Ok(Err(st)) => ocs_error("Forbidden", st, &headers, &uri),
        Err(e) => ocs_error(&e, StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
    }
}


pub async fn room_set_read_only(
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
    let ro = val_i64(&params_val, "state").unwrap_or(0);
    let res = with_db(&state, |conn| {
        let Some((rid, _, ptype)) = find_room_for_user(conn, &token, &user)? else {
            return Ok(Err(StatusCode::NOT_FOUND));
        };
        if !is_moderator(ptype) {
            return Ok(Err(StatusCode::FORBIDDEN));
        }
        conn.execute(
            "UPDATE talk_rooms SET read_only = ?1 WHERE id = ?2",
            params![ro, rid],
        )?;
        Ok(Ok(build_room_json(conn, rid, &user, true, "0")?))
    });
    match res {
        Ok(Ok(Some(data))) => ocs_response(data, &headers, &uri),
        Ok(Ok(None)) | Ok(Err(StatusCode::NOT_FOUND)) => ocs_error("Room not found", StatusCode::NOT_FOUND, &headers, &uri),
        Ok(Err(st)) => ocs_error("Forbidden", st, &headers, &uri),
        Err(e) => ocs_error(&e, StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
    }
}


pub async fn room_set_notify(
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
    let level = val_i64(&params_val, "level").unwrap_or(0);
    let res = with_db(&state, |conn| {
        let Some((rid, _, _)) = find_room_for_user(conn, &token, &user)? else {
            return Ok(None);
        };
        conn.execute(
            "UPDATE talk_participants SET notification_level = ?1 WHERE room_id = ?2 AND user_id = ?3",
            params![level, rid, user],
        )?;
        build_room_json(conn, rid, &user, true, "0")
    });
    match res {
        Ok(Some(data)) => ocs_response(data, &headers, &uri),
        Ok(None) => ocs_error("Room not found", StatusCode::NOT_FOUND, &headers, &uri),
        Err(e) => ocs_error(&e, StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
    }
}


pub async fn room_set_notify_calls(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
    Path((_ver, token)): Path<(String, String)>,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    let res = with_db(&state, |conn| {
        if let Some((rid, _, _)) = find_room_for_user(conn, &token, &user)? {
            return build_room_json(conn, rid, &user, true, "0");
        }
        let pub_row = conn
            .query_row(
                "SELECT id, token, room_type, name, display_name, object_type, object_id, last_activity, read_only
                 FROM talk_rooms
                 WHERE token = ?1 AND (room_type = ?2 OR listable > 0)",
                params![token, ROOM_TYPE_PUBLIC],
                |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, i64>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, String>(4)?,
                        r.get::<_, String>(5)?,
                        r.get::<_, String>(6)?,
                        r.get::<_, i64>(7)?,
                        r.get::<_, i64>(8)?,
                    ))
                },
            )
            .optional()?;
        if let Some((id, tok, rtype, name, disp, otype, oid, last_act, ro)) = pub_row {
            let dname = if !disp.is_empty() {
                disp
            } else if !name.is_empty() {
                name.clone()
            } else {
                "Public room".to_string()
            };
            let mut obj = serde_json::Map::new();
            obj.insert("id".into(), json!(id));
            obj.insert("token".into(), json!(tok));
            obj.insert("type".into(), json!(rtype));
            obj.insert("name".into(), json!(name));
            obj.insert("displayName".into(), json!(dname));
            obj.insert("objectType".into(), json!(otype));
            obj.insert("objectId".into(), json!(oid));
            obj.insert("participantType".into(), json!(0));
            obj.insert("participantFlags".into(), json!(0));
            obj.insert("readOnly".into(), json!(ro));
            obj.insert("hasPassword".into(), json!(false));
            obj.insert("hasCall".into(), json!(false));
            obj.insert("canStartCall".into(), json!(false));
            obj.insert("lastActivity".into(), json!(last_act));
            obj.insert("isFavorite".into(), json!(false));
            obj.insert("notificationLevel".into(), json!(0));
            obj.insert("notificationCalls".into(), json!(0));
            obj.insert("lobbyState".into(), json!(0));
            obj.insert("lobbyTimer".into(), json!(0));
            obj.insert("sipEnabled".into(), json!(0));
            obj.insert("canEnableSIP".into(), json!(false));
            obj.insert("actorType".into(), json!("users"));
            obj.insert("actorId".into(), json!(user));
            obj.insert("attendeeId".into(), json!(0));
            obj.insert("attendeePin".into(), Value::Null);
            obj.insert("attendeePermissions".into(), json!(0));
            obj.insert("defaultPermissions".into(), json!(DEFAULT_PERMISSIONS));
            obj.insert("callPermissions".into(), json!(0));
            obj.insert("permissions".into(), json!(DEFAULT_PERMISSIONS));
            obj.insert("sessionId".into(), json!("0"));
            obj.insert("lastPing".into(), json!(0));
            obj.insert("lastReadMessage".into(), json!(0));
            obj.insert("lastCommonReadMessage".into(), json!(0));
            obj.insert("unreadMessages".into(), json!(0));
            obj.insert("unreadMention".into(), json!(false));
            obj.insert("unreadMentionDirect".into(), json!(false));
            obj.insert("canLeaveConversation".into(), json!(true));
            obj.insert("canDeleteConversation".into(), json!(false));
            obj.insert("description".into(), json!(""));
            obj.insert("avatarVersion".into(), json!(""));
            obj.insert("isCustomAvatar".into(), json!(false));
            obj.insert("callFlag".into(), json!(0));
            obj.insert("callRecording".into(), json!(0));
            obj.insert("callStartTime".into(), json!(0));
            obj.insert("recordingConsent".into(), json!(0));
            obj.insert("listable".into(), json!(1));
            obj.insert("messageExpiration".into(), json!(0));
            obj.insert("isArchived".into(), json!(false));
            obj.insert("mentionPermissions".into(), json!(0));
            return Ok(Some(Value::Object(obj)));
        }
        Ok(None)
    });
    match res {
        Ok(Some(data)) => ocs_response(data, &headers, &uri),
        Ok(None) => ocs_error("Room not found", StatusCode::NOT_FOUND, &headers, &uri),
        Err(e) => ocs_error(&e, StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
    }
}


pub async fn room_make_public(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
    Path((_ver, token)): Path<(String, String)>,
) -> Response {
    set_room_public_inner(state, headers, uri, token, true).await
}


pub async fn room_make_private(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
    Path((_ver, token)): Path<(String, String)>,
) -> Response {
    set_room_public_inner(state, headers, uri, token, false).await
}


pub async fn room_set_attendee_permissions(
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
    let Some(attendee_id) = val_i64(&params_val, "attendeeId").filter(|&id| id > 0) else {
        return ocs_error("Missing attendeeId", StatusCode::BAD_REQUEST, &headers, &uri);
    };
    let method = val_str(&params_val, "method").unwrap_or_else(|| "set".to_string());
    let perms = val_i64(&params_val, "permissions").unwrap_or(0);
    let res = with_db(&state, |conn| {
        let Some((rid, _, ptype)) = find_room_for_user(conn, &token, &user)? else {
            return Ok(Err(StatusCode::NOT_FOUND));
        };
        if !is_moderator(ptype) {
            return Ok(Err(StatusCode::FORBIDDEN));
        }
        let target: Option<(String, i64, i64)> = conn
            .query_row(
                "SELECT user_id, participant_type, COALESCE(permissions, -1)
                 FROM talk_participants WHERE id = ?1 AND room_id = ?2",
                params![attendee_id, rid],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let Some((_tuid, t_ptype, raw_cur)) = target else {
            return Ok(Err(StatusCode::NOT_FOUND));
        };
        if is_moderator(t_ptype) {
            return Ok(Err(StatusCode::FORBIDDEN));
        }
        let def_p: i64 = conn
            .query_row(
                "SELECT COALESCE(default_permissions, 502) FROM talk_rooms WHERE id = ?1",
                params![rid],
                |r| r.get(0),
            )
            .unwrap_or(DEFAULT_PERMISSIONS);
        let cur = if raw_cur < 0 { def_p } else { raw_cur };
        let new_p = match method.as_str() {
            "add" => cur | perms,
            "remove" => cur & !perms,
            _ => perms,
        };
        conn.execute(
            "UPDATE talk_participants SET permissions = ?1 WHERE id = ?2 AND room_id = ?3",
            params![new_p, attendee_id, rid],
        )?;
        Ok(Ok(json!({ "permissions": new_p })))
    });
    match res {
        Ok(Ok(data)) => ocs_response(data, &headers, &uri),
        Ok(Err(st)) => ocs_error("Cannot update permissions", st, &headers, &uri),
        Err(e) => ocs_error(&e, StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
    }
}


pub async fn room_set_default_permissions(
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
    let method = val_str(&params_val, "method").unwrap_or_else(|| "set".to_string());
    let perms = val_i64(&params_val, "permissions").unwrap_or(DEFAULT_PERMISSIONS);
    let res = with_db(&state, |conn| {
        let Some((rid, _, ptype)) = find_room_for_user(conn, &token, &user)? else {
            return Ok(Err(StatusCode::NOT_FOUND));
        };
        if !is_moderator(ptype) {
            return Ok(Err(StatusCode::FORBIDDEN));
        }
        let cur: i64 = conn
            .query_row(
                "SELECT COALESCE(default_permissions, 502) FROM talk_rooms WHERE id = ?1",
                params![rid],
                |r| r.get(0),
            )
            .unwrap_or(DEFAULT_PERMISSIONS);
        let new_p = match method.as_str() {
            "add" => cur | perms,
            "remove" => cur & !perms,
            _ => perms,
        };
        conn.execute(
            "UPDATE talk_rooms SET default_permissions = ?1 WHERE id = ?2",
            params![new_p, rid],
        )?;
        Ok(Ok(build_room_json(conn, rid, &user, true, "0")?))
    });
    match res {
        Ok(Ok(Some(data))) => ocs_response(data, &headers, &uri),
        Ok(Ok(None)) | Ok(Err(StatusCode::NOT_FOUND)) => ocs_error("Room not found", StatusCode::NOT_FOUND, &headers, &uri),
        Ok(Err(st)) => ocs_error("Forbidden", st, &headers, &uri),
        Err(e) => ocs_error(&e, StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
    }
}


pub async fn room_set_lobby(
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
    let lstate = val_i64(&params_val, "state").unwrap_or(0);
    if lstate != 0 && lstate != 1 {
        return ocs_error("Invalid lobby state", StatusCode::BAD_REQUEST, &headers, &uri);
    }
    let timer = val_i64(&params_val, "timer").unwrap_or(0).max(0);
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
        conn.execute(
            "UPDATE talk_rooms SET lobby_state = ?1, lobby_timer = ?2 WHERE id = ?3",
            params![lstate, if lstate == 1 { timer } else { 0 }, rid],
        )?;
        Ok(Ok(build_room_json(conn, rid, &user, true, "0")?))
    });
    match res {
        Ok(Ok(Some(data))) => ocs_response(data, &headers, &uri),
        Ok(Ok(None)) | Ok(Err(StatusCode::NOT_FOUND)) => ocs_error("Room not found", StatusCode::NOT_FOUND, &headers, &uri),
        Ok(Err(st)) => ocs_error("Forbidden", st, &headers, &uri),
        Err(e) => ocs_error(&e, StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
    }
}


pub async fn room_set_mention_permissions(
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
    let mp = val_i64(&params_val, "mentionPermissions").unwrap_or(0);
    if mp != 0 && mp != 1 {
        return ocs_error("Invalid mentionPermissions", StatusCode::BAD_REQUEST, &headers, &uri);
    }
    let res = with_db(&state, |conn| {
        let Some((rid, _, ptype)) = find_room_for_user(conn, &token, &user)? else {
            return Ok(Err(StatusCode::NOT_FOUND));
        };
        if !is_moderator(ptype) {
            return Ok(Err(StatusCode::FORBIDDEN));
        }
        conn.execute(
            "UPDATE talk_rooms SET mention_permissions = ?1 WHERE id = ?2",
            params![mp, rid],
        )?;
        Ok(Ok(build_room_json(conn, rid, &user, true, "0")?))
    });
    match res {
        Ok(Ok(Some(data))) => ocs_response(data, &headers, &uri),
        Ok(Ok(None)) | Ok(Err(StatusCode::NOT_FOUND)) => ocs_error("Room not found", StatusCode::NOT_FOUND, &headers, &uri),
        Ok(Err(st)) => ocs_error("Forbidden", st, &headers, &uri),
        Err(e) => ocs_error(&e, StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
    }
}


pub async fn room_set_listable(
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
    let scope = val_i64(&params_val, "scope")
        .or_else(|| val_i64(&params_val, "listable"))
        .unwrap_or(2);
    let res = with_db(&state, |conn| {
        let Some((rid, _, ptype)) = find_room_for_user(conn, &token, &user)? else {
            return Ok(Err(StatusCode::NOT_FOUND));
        };
        if !is_moderator(ptype) {
            return Ok(Err(StatusCode::FORBIDDEN));
        }
        conn.execute("UPDATE talk_rooms SET listable = ?1 WHERE id = ?2", params![scope, rid])?;
        Ok(Ok(build_room_json(conn, rid, &user, true, "0")?))
    });
    match res {
        Ok(Ok(Some(data))) => ocs_response(data, &headers, &uri),
        Ok(Ok(None)) | Ok(Err(StatusCode::NOT_FOUND)) => ocs_error("Room not found", StatusCode::NOT_FOUND, &headers, &uri),
        Ok(Err(st)) => ocs_error("Forbidden", st, &headers, &uri),
        Err(e) => ocs_error(&e, StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
    }
}


pub async fn room_archive_set(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
    Path((_ver, token)): Path<(String, String)>,
) -> Response {
    set_archive_inner(state, headers, uri, token, true).await
}


pub async fn room_archive_unset(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
    Path((_ver, token)): Path<(String, String)>,
) -> Response {
    set_archive_inner(state, headers, uri, token, false).await
}


async fn set_archive_inner(
    state: AppState,
    headers: HeaderMap,
    uri: Uri,
    token: String,
    archived: bool,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    let res = with_db(&state, |conn| {
        let Some((rid, _, _)) = find_room_for_user(conn, &token, &user)? else {
            return Ok(None);
        };
        conn.execute(
            "UPDATE talk_participants SET is_archived = ?1 WHERE room_id = ?2 AND user_id = ?3",
            params![if archived { 1 } else { 0 }, rid, user],
        )?;
        build_room_json(conn, rid, &user, true, "0")
    });
    match res {
        Ok(Some(data)) => ocs_response(data, &headers, &uri),
        Ok(None) => ocs_error("Room not found", StatusCode::NOT_FOUND, &headers, &uri),
        Err(e) => ocs_error(&e, StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
    }
}


pub async fn upcoming_events_empty(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
) -> Response {
    if check_basic_auth(&headers, &state).is_none() {
        return unauthorized();
    }
    ocs_response(json!([]), &headers, &uri)
}


