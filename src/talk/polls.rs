use axum::{
    body::Bytes,
    extract::{Path, State},
    http::{HeaderMap, StatusCode, Uri},
    response::Response,
};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};

use crate::auth::{check_basic_auth, unauthorized};
use crate::ocs::{ocs_error, ocs_response};
use crate::state::AppState;
use super::{
    chat_notify_tx, find_room_for_user, format_message_for, gen_token, is_moderator,
    last_common_read_for_room, load_message_by_id, now_ts, parse_request_params, resolve_room_perms,
    val_i64, val_str, with_db, PERM_CHAT,
};

fn build_poll_json(
    conn: &Connection,
    poll_id: i64,
    viewer: &str,
) -> rusqlite::Result<Option<Value>> {
    let row = conn
        .query_row(
            "SELECT id, room_id, question, options_json, actor_type, actor_id, actor_display_name, status, result_mode, max_votes
             FROM talk_polls WHERE id = ?1",
            params![poll_id],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, String>(6)?,
                    r.get::<_, i64>(7)?,
                    r.get::<_, i64>(8)?,
                    r.get::<_, i64>(9)?,
                ))
            },
        )
        .optional()?;
    let Some((id, _rid, question, options_json, actor_type, actor_id, actor_display_name, status, result_mode, max_votes)) = row else {
        return Ok(None);
    };
    let options: Vec<String> = serde_json::from_str(&options_json).unwrap_or_default();

    let mut vote_counts = vec![0i64; options.len()];
    let mut voted_self = Vec::new();
    let mut voters = std::collections::HashSet::new();
    let mut details = Vec::new();

    let mut st = conn.prepare(
        "SELECT user_id, option_idx FROM talk_poll_votes WHERE poll_id = ?1 ORDER BY id ASC",
    )?;
    let rows = st.query_map(params![id], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, usize>(1)?))
    })?;
    for (uid, idx) in rows.filter_map(Result::ok) {
        if idx < options.len() {
            vote_counts[idx] += 1;
            voters.insert(uid.clone());
            if uid == viewer {
                voted_self.push(idx);
            }
            if status == 1 || result_mode == 0 {
                details.push(json!({
                    "actorType": "users",
                    "actorId": uid,
                    "actorDisplayName": uid,
                    "optionId": idx
                }));
            }
        }
    }

    let mut votes_map = serde_json::Map::new();
    for (idx, cnt) in vote_counts.iter().enumerate() {
        votes_map.insert(format!("option-{idx}"), json!(cnt));
    }

    Ok(Some(json!({
        "id": id,
        "question": question,
        "options": options,
        "votes": Value::Object(votes_map),
        "actorType": actor_type,
        "actorId": actor_id,
        "actorDisplayName": actor_display_name,
        "status": status,
        "resultMode": result_mode,
        "maxVotes": max_votes,
        "votedSelf": voted_self,
        "numVoters": voters.len(),
        "details": details
    })))
}

fn parse_string_array(v: &Value, key: &str) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(arr) = v.get(key).and_then(|x| x.as_array()) {
        for item in arr {
            if let Some(s) = item.as_str() {
                let t = s.trim();
                if !t.is_empty() {
                    out.push(t.to_string());
                }
            }
        }
    }
    if out.is_empty() {
        // Also support form-encoded options[0], options[1], ...
        if let Some(obj) = v.as_object() {
            let mut indexed: Vec<(usize, String)> = Vec::new();
            for (k, val) in obj {
                if let Some(rest) = k.strip_prefix(&format!("{key}[")).and_then(|r| r.strip_suffix(']')) {
                    if let Ok(idx) = rest.parse::<usize>() {
                        if let Some(s) = val.as_str() {
                            let t = s.trim();
                            if !t.is_empty() {
                                indexed.push((idx, t.to_string()));
                            }
                        }
                    }
                }
            }
            indexed.sort_by_key(|(i, _)| *i);
            out = indexed.into_iter().map(|(_, s)| s).collect();
        }
    }
    out
}

fn parse_int_array(v: &Value, key: &str) -> Vec<i64> {
    let mut out = Vec::new();
    if let Some(arr) = v.get(key).and_then(|x| x.as_array()) {
        for item in arr {
            if let Some(n) = item.as_i64().or_else(|| item.as_str().and_then(|s| s.parse().ok())) {
                out.push(n);
            }
        }
    }
    if out.is_empty() {
        if let Some(obj) = v.as_object() {
            let mut indexed: Vec<(usize, i64)> = Vec::new();
            for (k, val) in obj {
                if let Some(rest) = k.strip_prefix(&format!("{key}[")).and_then(|r| r.strip_suffix(']')) {
                    if let Ok(idx) = rest.parse::<usize>() {
                        if let Some(n) = val.as_i64().or_else(|| val.as_str().and_then(|s| s.parse().ok())) {
                            indexed.push((idx, n));
                        }
                    }
                }
            }
            indexed.sort_by_key(|(i, _)| *i);
            out = indexed.into_iter().map(|(_, n)| n).collect();
        }
    }
    out
}

pub async fn poll_create(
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
    let question = val_str(&params_val, "question").unwrap_or_default().trim().to_string();
    let options = parse_string_array(&params_val, "options");
    if question.is_empty() || options.len() < 2 {
        return ocs_error("Question and at least 2 options are required", StatusCode::BAD_REQUEST, &headers, &uri);
    }
    let result_mode = val_i64(&params_val, "resultMode").unwrap_or(0).clamp(0, 1);
    let max_votes = val_i64(&params_val, "maxVotes").unwrap_or(1).max(0);
    let thread_id = val_i64(&params_val, "threadId").filter(|&id| id > 0);

    let res = with_db(&state, |conn| {
        let Some((rid, _, ptype)) = find_room_for_user(conn, &token, &user)? else {
            return Ok(Err(StatusCode::NOT_FOUND));
        };
        let (eff_perms, _, _, read_only, _, _) = resolve_room_perms(conn, rid, &user, ptype)?;
        if !is_moderator(ptype) && (read_only != 0 || (eff_perms & PERM_CHAT) == 0) {
            return Ok(Err(StatusCode::FORBIDDEN));
        }
        let opts_j = serde_json::to_string(&options).unwrap_or_else(|_| "[]".to_string());
        let ts = now_ts();
        conn.execute(
            "INSERT INTO talk_polls (room_id, question, options_json, actor_type, actor_id, actor_display_name, status, result_mode, max_votes, created_at)
             VALUES (?1, ?2, ?3, 'users', ?4, ?4, 0, ?5, ?6, ?7)",
            params![rid, question, opts_j, user, result_mode, max_votes, ts],
        )?;
        let poll_id = conn.last_insert_rowid();
        let mparams = json!({
            "object": {
                "type": "talk-poll",
                "id": poll_id.to_string(),
                "name": question
            }
        })
        .to_string();
        let ref_id = gen_token();
        conn.execute(
            "INSERT INTO talk_messages (room_id, actor_type, actor_id, actor_display_name, timestamp, message, message_type, system_message, reference_id, parent_id, message_parameters)
             VALUES (?1, 'users', ?2, ?2, ?3, '{object}', 'comment', '', ?4, ?5, ?6)",
            params![rid, user, ts, ref_id, thread_id, mparams],
        )?;
        let msg_id = conn.last_insert_rowid();
        conn.execute("UPDATE talk_rooms SET last_activity = ?1 WHERE id = ?2", params![ts, rid])?;
        conn.execute(
            "UPDATE talk_participants SET last_read_message = MAX(last_read_message, ?1) WHERE room_id = ?2 AND user_id = ?3",
            params![msg_id, rid, user],
        )?;
        let poll_json = build_poll_json(conn, poll_id, &user)?;
        let msg_json = load_message_by_id(conn, &token, msg_id)?
            .map(|m| format_message_for(conn, &m, true, Some(&user)));
        let common_read = last_common_read_for_room(conn, rid);
        let recipients: Vec<String> = conn
            .prepare("SELECT user_id FROM talk_participants WHERE room_id = ?1 AND user_id != ?2")?
            .query_map(params![rid, user], |r| r.get(0))?
            .filter_map(Result::ok)
            .collect();
        Ok(Ok((poll_json, msg_id, msg_json, common_read, recipients)))
    });

    match res {
        Ok(Ok((Some(poll_json), msg_id, msg_json, common_read, recipients))) => {
            let _ = chat_notify_tx().send((token.clone(), msg_id));
            if let Some(mj) = msg_json {
                crate::signaling::broadcast_room_chat_comment(&token, mj, common_read);
            }
            for rec in &recipients {
                crate::signaling::broadcast_user_conversations_refresh(rec);
            }
            let mut resp = ocs_response(poll_json, &headers, &uri);
            *resp.status_mut() = StatusCode::CREATED;
            resp
        }
        Ok(Ok((None, ..))) | Ok(Err(StatusCode::NOT_FOUND)) => ocs_error("Room not found", StatusCode::NOT_FOUND, &headers, &uri),
        Ok(Err(st)) => ocs_error("Forbidden", st, &headers, &uri),
        Err(e) => ocs_error(&e, StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
    }
}

pub async fn poll_get(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
    Path((_ver, token, poll_id)): Path<(String, String, i64)>,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    let res = with_db(&state, |conn| {
        let Some((rid, _, _)) = find_room_for_user(conn, &token, &user)? else {
            return Ok(None);
        };
        let belongs: Option<i64> = conn
            .query_row("SELECT id FROM talk_polls WHERE id = ?1 AND room_id = ?2", params![poll_id, rid], |r| r.get(0))
            .optional()?;
        if belongs.is_none() {
            return Ok(None);
        }
        build_poll_json(conn, poll_id, &user)
    });
    match res {
        Ok(Some(data)) => ocs_response(data, &headers, &uri),
        Ok(None) => ocs_error("Poll not found", StatusCode::NOT_FOUND, &headers, &uri),
        Err(e) => ocs_error(&e, StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
    }
}

pub async fn poll_vote(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
    Path((_ver, token, poll_id)): Path<(String, String, i64)>,
    body: Bytes,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    let params_val = parse_request_params(&headers, &uri, &body);
    let option_ids = parse_int_array(&params_val, "optionIds");
    let res = with_db(&state, |conn| {
        let Some((rid, _, _)) = find_room_for_user(conn, &token, &user)? else {
            return Ok(Err(StatusCode::NOT_FOUND));
        };
        let row: Option<(i64, i64, String)> = conn
            .query_row(
                "SELECT status, max_votes, options_json FROM talk_polls WHERE id = ?1 AND room_id = ?2",
                params![poll_id, rid],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let Some((status, max_votes, opts_json)) = row else {
            return Ok(Err(StatusCode::NOT_FOUND));
        };
        if status != 0 {
            return Ok(Err(StatusCode::BAD_REQUEST));
        }
        let opts: Vec<String> = serde_json::from_str(&opts_json).unwrap_or_default();
        if max_votes > 0 && option_ids.len() > max_votes as usize {
            return Ok(Err(StatusCode::BAD_REQUEST));
        }
        conn.execute("DELETE FROM talk_poll_votes WHERE poll_id = ?1 AND user_id = ?2", params![poll_id, user])?;
        for idx in &option_ids {
            if *idx >= 0 && (*idx as usize) < opts.len() {
                conn.execute(
                    "INSERT INTO talk_poll_votes (poll_id, user_id, option_idx) VALUES (?1, ?2, ?3)",
                    params![poll_id, user, *idx],
                )?;
            }
        }
        Ok(Ok(build_poll_json(conn, poll_id, &user)?))
    });
    match res {
        Ok(Ok(Some(data))) => {
            crate::signaling::broadcast_room_chat_refresh(&token);
            ocs_response(data, &headers, &uri)
        }
        Ok(Ok(None)) | Ok(Err(StatusCode::NOT_FOUND)) => ocs_error("Poll not found", StatusCode::NOT_FOUND, &headers, &uri),
        Ok(Err(st)) => ocs_error("Cannot vote", st, &headers, &uri),
        Err(e) => ocs_error(&e, StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
    }
}

pub async fn poll_close(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
    Path((_ver, token, poll_id)): Path<(String, String, i64)>,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    let res = with_db(&state, |conn| {
        let Some((rid, _, ptype)) = find_room_for_user(conn, &token, &user)? else {
            return Ok(Err(StatusCode::NOT_FOUND));
        };
        let creator: Option<String> = conn
            .query_row("SELECT actor_id FROM talk_polls WHERE id = ?1 AND room_id = ?2", params![poll_id, rid], |r| r.get(0))
            .optional()?;
        let Some(creator) = creator else {
            return Ok(Err(StatusCode::NOT_FOUND));
        };
        if creator != user && !is_moderator(ptype) {
            return Ok(Err(StatusCode::FORBIDDEN));
        }
        conn.execute("UPDATE talk_polls SET status = 1 WHERE id = ?1", params![poll_id])?;
        Ok(Ok(build_poll_json(conn, poll_id, &user)?))
    });
    match res {
        Ok(Ok(Some(data))) => {
            crate::signaling::broadcast_room_chat_refresh(&token);
            ocs_response(data, &headers, &uri)
        }
        Ok(Ok(None)) | Ok(Err(StatusCode::NOT_FOUND)) => ocs_error("Poll not found", StatusCode::NOT_FOUND, &headers, &uri),
        Ok(Err(st)) => ocs_error("Forbidden", st, &headers, &uri),
        Err(e) => ocs_error(&e, StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
    }
}

pub async fn poll_drafts_empty(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
    Path((_ver, _token)): Path<(String, String)>,
) -> Response {
    if check_basic_auth(&headers, &state).is_none() {
        return unauthorized();
    }
    ocs_response(json!([]), &headers, &uri)
}
