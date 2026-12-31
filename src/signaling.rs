//! Built-in High Performance Backend (HPB) signaling server (`/standalone-signaling/spreed`)
//! compatible with Nextcloud Talk Desktop & Mobile clients for instant chat/reaction events
//! and P2P WebRTC calls.
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::response::IntoResponse;
use futures_util::{SinkExt, StreamExt};
use rand::Rng;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};
use tokio::sync::mpsc;

struct SessionEntry {
    user_id: String,
    room_token: Option<String>,
    nc_session_id: Option<String>,
    in_call: i64,
    tx: mpsc::UnboundedSender<String>,
}

struct SignalingHub {
    tickets: Mutex<HashMap<String, String>>,
    sessions: Mutex<HashMap<String, SessionEntry>>,
    rooms: Mutex<HashMap<String, HashSet<String>>>,
    resumable: Mutex<HashMap<String, String>>,
}

static HUB: OnceLock<SignalingHub> = OnceLock::new();

fn hub() -> &'static SignalingHub {
    HUB.get_or_init(|| SignalingHub {
        tickets: Mutex::new(HashMap::new()),
        sessions: Mutex::new(HashMap::new()),
        rooms: Mutex::new(HashMap::new()),
        resumable: Mutex::new(HashMap::new()),
    })
}

fn gen_hex(bytes_len: usize) -> String {
    let mut rng = rand::thread_rng();
    (0..bytes_len)
        .map(|_| format!("{:02x}", rng.gen::<u8>()))
        .collect()
}

pub fn issue_ticket(state: &crate::state::AppState, user_id: &str) -> String {
    let tok = gen_hex(24);
    if let Ok(mut t) = hub().tickets.lock() {
        if t.len() > 2000 {
            t.clear();
        }
        t.insert(tok.clone(), user_id.to_string());
    }
    if let Ok(conn) = state.db.lock() {
        let _ = conn.execute(
            "CREATE TABLE IF NOT EXISTS talk_signaling_tickets (
                ticket TEXT PRIMARY KEY,
                user_id TEXT NOT NULL,
                created_at INTEGER NOT NULL
            )",
            [],
        );
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let _ = conn.execute(
            "INSERT OR REPLACE INTO talk_signaling_tickets (ticket, user_id, created_at) VALUES (?1, ?2, ?3)",
            rusqlite::params![tok, user_id, ts],
        );
    }
    tok
}

fn lookup_ticket(state: &crate::state::AppState, ticket: &str) -> Option<String> {
    if ticket.is_empty() {
        return None;
    }
    if let Some(uid) = hub().tickets.lock().ok().and_then(|t| t.get(ticket).cloned()) {
        return Some(uid);
    }
    let conn = state.db.lock().ok()?;
    let uid: Option<String> = conn
        .query_row(
            "SELECT user_id FROM talk_signaling_tickets WHERE ticket = ?1",
            rusqlite::params![ticket],
            |r| r.get(0),
        )
        .ok();
    if let Some(ref u) = uid {
        if let Ok(mut t) = hub().tickets.lock() {
            t.insert(ticket.to_string(), u.clone());
        }
    }
    uid
}

pub fn room_user_sessions(room_token: &str, user_id: &str) -> Vec<String> {
    let h = hub();
    let sids: Vec<String> = h
        .rooms
        .lock()
        .ok()
        .and_then(|r| r.get(room_token).map(|s| s.iter().cloned().collect()))
        .unwrap_or_default();
    let Ok(sessions) = h.sessions.lock() else {
        return Vec::new();
    };
    sids.into_iter()
        .filter(|sid| sessions.get(sid).is_some_and(|e| e.user_id == user_id))
        .collect()
}

pub fn set_user_call_flags(room_token: &str, user_id: &str, in_call: i64) {
    let h = hub();
    let now_ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let mut changed = Vec::new();
    let mut room_users = Vec::new();
    let mk_user = |sid: &String, entry: &SessionEntry| {
        let nc_sid = entry
            .nc_session_id
            .as_deref()
            .unwrap_or(sid.as_str())
            .to_string();
        json!({
            "actorType": "users",
            "actorId": entry.user_id,
            "userid": entry.user_id,
            "userId": entry.user_id,
            "displayName": entry.user_id,
            "sessionid": sid,
            "sessionId": sid,
            "nextcloudSessionId": nc_sid,
            "inCall": entry.in_call,
            "incall": entry.in_call,
            "lastPing": now_ts,
            "participantType": 1,
            "participantPermissions": 502
        })
    };
    if let Ok(mut sessions) = h.sessions.lock() {
        for (sid, entry) in sessions.iter_mut() {
            if entry.user_id == user_id {
                if entry.room_token.as_deref() == Some(room_token) {
                    entry.in_call = in_call;
                    changed.push(mk_user(sid, entry));
                } else if in_call > 0 {
                    entry.in_call = 0;
                }
            }
        }
        for (sid, entry) in sessions.iter() {
            if entry.room_token.as_deref() == Some(room_token) && entry.in_call > 0 {
                room_users.push(mk_user(sid, entry));
            }
        }
    }
    if !changed.is_empty() {
        let room_evt = json!({
            "type": "event",
            "event": {
                "target": "roomlist",
                "type": "update",
                "update": {
                    "roomid": room_token,
                    "properties": {
                        "participant-list": true
                    }
                }
            }
        })
        .to_string();
        send_to_room(room_token, &room_evt, None);

        let part_evt = json!({
            "type": "event",
            "event": {
                "target": "participants",
                "type": "update",
                "update": {
                    "roomid": room_token,
                    "incall": in_call,
                    "changed": changed,
                    "users": room_users
                }
            }
        })
        .to_string();
        send_to_room(room_token, &part_evt, None);
    }
}

pub fn broadcast_user_conversations_refresh(user_id: &str) {
    let evt = json!({
        "type": "event",
        "event": {
            "target": "roomlist",
            "type": "delete"
        }
    })
    .to_string();
    if let Ok(sessions) = hub().sessions.lock() {
        for entry in sessions.values() {
            if entry.user_id == user_id {
                let _ = entry.tx.send(evt.clone());
            }
        }
    }
}

pub fn broadcast_room_chat_refresh(room_token: &str) {
    let evt = json!({
        "type": "event",
        "event": {
            "target": "room",
            "type": "message",
            "message": {
                "roomid": room_token,
                "data": {
                    "type": "chat",
                    "chat": { "refresh": true }
                }
            }
        }
    })
    .to_string();
    send_to_room(room_token, &evt, None);
}

pub fn broadcast_room_chat_comment(room_token: &str, mut comment: Value, common_read: i64) {
    if let Some(obj) = comment.as_object_mut() {
        obj.entry("lastCommonRead").or_insert(json!(common_read));
    }
    let evt = json!({
        "type": "event",
        "event": {
            "target": "room",
            "type": "message",
            "message": {
                "roomid": room_token,
                "data": {
                    "type": "chat",
                    "chat": {
                        "comment": comment,
                        "lastCommonReadMessage": common_read
                    }
                }
            }
        }
    })
    .to_string();
    send_to_room(room_token, &evt, None);
}

fn send_to_room(room_token: &str, payload: &str, exclude_sid: Option<&str>) {
    let h = hub();
    let sids: Vec<String> = h
        .rooms
        .lock()
        .ok()
        .and_then(|r| r.get(room_token).map(|s| s.iter().cloned().collect()))
        .unwrap_or_default();
    if sids.is_empty() {
        return;
    }
    let Ok(sessions) = h.sessions.lock() else {
        return;
    };
    for sid in sids {
        if exclude_sid == Some(sid.as_str()) {
            continue;
        }
        if let Some(entry) = sessions.get(&sid) {
            let _ = entry.tx.send(payload.to_string());
        }
    }
}

fn send_to_session(target_sid: &str, payload: &str) {
    if let Ok(sessions) = hub().sessions.lock() {
        if let Some(entry) = sessions.get(target_sid) {
            let _ = entry.tx.send(payload.to_string());
        }
    }
}

fn leave_current_room(sid: &str) -> Option<(String, String, i64)> {
    let h = hub();
    let (prev_room, uid, was_in_call) = {
        let mut sessions = h.sessions.lock().ok()?;
        let entry = sessions.get_mut(sid)?;
        let was = entry.in_call;
        entry.in_call = 0;
        (entry.room_token.take(), entry.user_id.clone(), was)
    };
    if let Some(ref rtok) = prev_room {
        if let Ok(mut rooms) = h.rooms.lock() {
            if let Some(set) = rooms.get_mut(rtok) {
                set.remove(sid);
                if set.is_empty() {
                    rooms.remove(rtok);
                }
            }
        }
        let evt = json!({
            "type": "event",
            "event": {
                "target": "room",
                "type": "leave",
                "leave": [sid]
            }
        })
        .to_string();
        send_to_room(rtok, &evt, Some(sid));
        crate::sfu::remove_session(sid.to_string());
        return Some((rtok.clone(), uid, was_in_call));
    }
    None
}

pub async fn ws_spreed_handler(
    axum::extract::State(state): axum::extract::State<crate::state::AppState>,
    ws: WebSocketUpgrade,
) -> impl IntoResponse {
    ws.on_upgrade(move |socket| handle_socket(socket, state))
}

async fn handle_socket(socket: WebSocket, state: crate::state::AppState) {
    let (mut ws_tx, mut ws_rx) = socket.split();
    let (tx, mut rx) = mpsc::unbounded_channel::<String>();

    let write_task = tokio::spawn(async move {
        while let Some(msg) = rx.recv().await {
            if ws_tx.send(Message::Text(msg.into())).await.is_err() {
                break;
            }
        }
    });

    let mut my_sid: Option<String> = None;
    let mut my_uid: Option<String> = None;

    while let Some(Ok(msg)) = ws_rx.next().await {
        let text = match msg {
            Message::Text(t) => t.to_string(),
            Message::Close(_) => break,
            _ => continue,
        };
        if !process_client_message(&state, &mut my_sid, &mut my_uid, &tx, &text) {
            break;
        }
    }

    if let Some(ref sid) = my_sid {
        let left = leave_current_room(sid);
        if let Ok(mut sessions) = hub().sessions.lock() {
            sessions.remove(sid);
        }
        if let Some((rtok, uid, was_in_call)) = left {
            if was_in_call > 0 {
                let still_in_call = room_user_sessions(&rtok, &uid).into_iter().any(|s| {
                    hub().sessions
                        .lock()
                        .ok()
                        .and_then(|sess| sess.get(&s).map(|e| e.in_call > 0))
                        .unwrap_or(false)
                });
                if !still_in_call {
                    if let Ok(conn) = state.db.lock() {
                        let _ = conn.execute(
                            "UPDATE talk_participants SET in_call = 0
                             WHERE user_id = ?1 AND room_id = (SELECT id FROM talk_rooms WHERE token = ?2)",
                            rusqlite::params![uid, rtok],
                        );
                    }
                    set_user_call_flags(&rtok, &uid, 0);
                }
            }
        }
    }
    write_task.abort();
}

fn process_client_message(
    state: &crate::state::AppState,
    my_sid: &mut Option<String>,
    my_uid: &mut Option<String>,
    tx: &mpsc::UnboundedSender<String>,
    text: &str,
) -> bool {
    let Ok(v) = serde_json::from_str::<Value>(text) else {
        return true;
    };
    let req_id = v.get("id").cloned().unwrap_or(Value::Null);
    let msg_type = v.get("type").and_then(|x| x.as_str()).unwrap_or("");
    if msg_type != "ping" {
        eprintln!("SIGNALING IN (uid={:?}, sid={:?}): {}", my_uid, my_sid, text);
    }

    match msg_type {
        "ping" => {
            let _ = tx.send(json!({ "id": req_id, "type": "pong", "pong": {} }).to_string());
        }
        "hello" => {
            let req_version = v
                .pointer("/hello/version")
                .and_then(|x| x.as_str())
                .unwrap_or("1.0");
            let resume_id = v
                .pointer("/hello/resumeid")
                .and_then(|x| x.as_str())
                .unwrap_or("");
            let ticket = v
                .pointer("/hello/auth/params/token")
                .or_else(|| v.pointer("/hello/auth/params/ticket"))
                .and_then(|x| x.as_str())
                .unwrap_or("");
            let mut resumed = false;
            let uid = lookup_ticket(state, ticket).or_else(|| {
                if !resume_id.is_empty() {
                    let found = hub().resumable.lock().ok().and_then(|r| r.get(resume_id).cloned());
                    if found.is_some() {
                        resumed = true;
                    }
                    found
                } else {
                    None
                }
            });
            let Some(uid) = uid else {
                let err_code = if !resume_id.is_empty() && ticket.is_empty() {
                    "no_such_session"
                } else {
                    "auth_failed"
                };
                let out = json!({
                    "id": req_id,
                    "type": "error",
                    "error": { "code": err_code, "message": "Invalid signaling ticket" }
                })
                .to_string();
                eprintln!("SIGNALING OUT ERR: {}", out);
                let _ = tx.send(out);
                return true;
            };
            let sid = if resumed {
                resume_id.to_string()
            } else {
                gen_hex(32)
            };
            if let Ok(mut resumable) = hub().resumable.lock() {
                if resumable.len() > 2000 {
                    resumable.clear();
                }
                resumable.insert(sid.clone(), uid.clone());
            }
            if let Ok(mut sessions) = hub().sessions.lock() {
                sessions.insert(
                    sid.clone(),
                    SessionEntry {
                        user_id: uid.clone(),
                        room_token: None,
                        nc_session_id: None,
                        in_call: 0,
                        tx: tx.clone(),
                    },
                );
            }
            *my_sid = Some(sid.clone());
            *my_uid = Some(uid.clone());
            let mut features = vec![
                "audio-video-permissions",
                "chat-relay",
                "incall-all",
                "permissions",
                "switchto",
                "transient-data",
                "welcome",
            ];
            if crate::sfu::sfu_enabled() {
                features.push("mcu");
            }
            let out = json!({
                "id": req_id,
                "type": "hello",
                "hello": {
                    "version": req_version,
                    "sessionid": sid,
                    "resumeid": sid,
                    "userid": uid,
                    "server": {
                        "version": "2.0.0",
                        "features": features
                    }
                }
            })
            .to_string();
            eprintln!("SIGNALING OUT HELLO: {}", out);
            let _ = tx.send(out);
        }
        "room" => {
            let Some(ref sid) = *my_sid else {
                return true;
            };
            let Some(ref uid) = *my_uid else {
                return true;
            };
            let room_id = v
                .pointer("/room/roomid")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string();
            let nc_sid = v
                .pointer("/room/sessionid")
                .and_then(|x| x.as_str())
                .filter(|s| !s.is_empty())
                .map(|s| s.to_string());
            let _ = leave_current_room(sid);
            if !room_id.is_empty() {
                if let Ok(mut sessions) = hub().sessions.lock() {
                    if let Some(e) = sessions.get_mut(sid) {
                        e.room_token = Some(room_id.clone());
                        e.nc_session_id = nc_sid;
                    }
                }
                if let Ok(mut rooms) = hub().rooms.lock() {
                    rooms.entry(room_id.clone()).or_default().insert(sid.clone());
                }

                let _ = tx.send(
                    json!({
                        "id": req_id,
                        "type": "room",
                        "room": {
                            "roomid": room_id,
                            "properties": { "name": room_id }
                        }
                    })
                    .to_string(),
                );

                let peers: Vec<Value> = {
                    let h = hub();
                    let sids: Vec<String> = h
                        .rooms
                        .lock()
                        .ok()
                        .and_then(|r| r.get(&room_id).map(|s| s.iter().cloned().collect()))
                        .unwrap_or_default();
                    h.sessions
                        .lock()
                        .ok()
                        .map(|sessions| {
                            sids.into_iter()
                                .filter(|s| s != sid)
                                .filter_map(|s| {
                                    sessions.get(&s).map(|e| {
                                        let nc_sid = e.nc_session_id.as_deref().unwrap_or(s.as_str());
                                        json!({
                                            "sessionid": s,
                                            "roomsessionid": nc_sid,
                                            "userid": e.user_id,
                                            "displayName": e.user_id,
                                            "user": {
                                                "id": e.user_id,
                                                "displayname": e.user_id
                                            },
                                            "inCall": e.in_call,
                                            "incall": e.in_call
                                        })
                                    })
                                })
                                .collect()
                        })
                        .unwrap_or_default()
                };
                if !peers.is_empty() {
                    let _ = tx.send(
                        json!({
                            "type": "event",
                            "event": {
                                "target": "room",
                                "type": "join",
                                "join": peers
                            }
                        })
                        .to_string(),
                    );
                }

                let nc_sid_join = hub()
                    .sessions
                    .lock()
                    .ok()
                    .and_then(|s| s.get(sid).and_then(|e| e.nc_session_id.clone()))
                    .unwrap_or_else(|| sid.clone());
                let join_evt = json!({
                    "type": "event",
                    "event": {
                        "target": "room",
                        "type": "join",
                        "join": [{
                            "sessionid": sid,
                            "roomsessionid": nc_sid_join,
                            "userid": uid,
                            "displayName": uid,
                            "user": {
                                "id": uid,
                                "displayname": uid
                            },
                            "inCall": 0,
                            "incall": 0
                        }]
                    }
                })
                .to_string();
                send_to_room(&room_id, &join_evt, Some(sid));
            } else {
                let _ = tx.send(
                    json!({
                        "id": req_id,
                        "type": "room",
                        "room": { "roomid": "" }
                    })
                    .to_string(),
                );
            }
        }
        "message" => {
            let Some(ref sid) = *my_sid else {
                return true;
            };
            let Some(ref uid) = *my_uid else {
                return true;
            };
            let data = v.pointer("/message/data").cloned().unwrap_or(Value::Null);
            let rec_type = v
                .pointer("/message/recipient/type")
                .and_then(|x| x.as_str())
                .unwrap_or("session");
            let rec_sid = v
                .pointer("/message/recipient/sessionid")
                .and_then(|x| x.as_str())
                .unwrap_or("");
            let out_evt = json!({
                "type": "message",
                "message": {
                    "sender": {
                        "type": "session",
                        "sessionid": sid,
                        "userid": uid
                    },
                    "data": data
                }
            })
            .to_string();

            if crate::sfu::sfu_enabled() && rec_type == "session" && !rec_sid.is_empty() {
                let msg_type = data.get("type").and_then(|x| x.as_str()).unwrap_or("");
                let rtype = data
                    .get("roomType")
                    .and_then(|x| x.as_str())
                    .unwrap_or("video")
                    .to_string();
                let req_sid_field = data
                    .get("sid")
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .to_string();

                if rec_sid == sid && msg_type == "offer" {
                    let sdp = data
                        .pointer("/payload/sdp")
                        .and_then(|x| x.as_str())
                        .unwrap_or("")
                        .to_string();
                    let rtok = hub()
                        .sessions
                        .lock()
                        .ok()
                        .and_then(|s| s.get(sid).and_then(|e| e.room_token.clone()))
                        .unwrap_or_default();
                    let sid_c = sid.clone();
                    let uid_c = uid.clone();
                    let tx_c = tx.clone();
                    tokio::spawn(async move {
                        match crate::sfu::handle_publisher_offer(
                            sid_c.clone(),
                            uid_c.clone(),
                            rtok,
                            rtype.clone(),
                            sdp,
                        )
                        .await
                        {
                            Ok(answer_sdp) => {
                                let resp = json!({
                                    "type": "message",
                                    "message": {
                                        "sender": {
                                            "type": "session",
                                            "sessionid": sid_c,
                                            "userid": uid_c
                                        },
                                        "data": {
                                            "type": "answer",
                                            "sid": req_sid_field,
                                            "roomType": rtype,
                                            "to": sid_c,
                                            "payload": {
                                                "type": "answer",
                                                "sdp": answer_sdp
                                            }
                                        }
                                    }
                                })
                                .to_string();
                                let _ = tx_c.send(resp);
                            }
                            Err(e) => {
                                eprintln!("SFU publisher offer error for {sid_c}: {e}");
                            }
                        }
                    });
                    let _ = tx.send(json!({ "id": req_id, "type": "message", "message": {} }).to_string());
                    return true;
                }

                if rec_sid != sid && msg_type == "requestoffer" {
                    let pub_uid = hub()
                        .sessions
                        .lock()
                        .ok()
                        .and_then(|s| s.get(rec_sid).map(|e| e.user_id.clone()))
                        .unwrap_or_default();
                    let sub_sid = sid.clone();
                    let pub_sid = rec_sid.to_string();
                    let tx_c = tx.clone();
                    tokio::spawn(async move {
                        match crate::sfu::request_subscriber_offer(
                            sub_sid.clone(),
                            pub_sid.clone(),
                            rtype.clone(),
                        )
                        .await
                        {
                            Ok(offer_sdp) => {
                                let resp = json!({
                                    "type": "message",
                                    "message": {
                                        "sender": {
                                            "type": "session",
                                            "sessionid": pub_sid,
                                            "userid": pub_uid
                                        },
                                        "data": {
                                            "type": "offer",
                                            "sid": req_sid_field,
                                            "roomType": rtype,
                                            "to": sub_sid,
                                            "nick": pub_uid,
                                            "payload": {
                                                "type": "offer",
                                                "sdp": offer_sdp
                                            }
                                        }
                                    }
                                })
                                .to_string();
                                let _ = tx_c.send(resp);
                                if !pub_uid.is_empty() {
                                    let nick_evt = json!({
                                        "type": "message",
                                        "message": {
                                            "sender": {
                                                "type": "session",
                                                "sessionid": pub_sid,
                                                "userid": pub_uid
                                            },
                                            "data": {
                                                "type": "nickChanged",
                                                "roomType": rtype,
                                                "to": sub_sid,
                                                "payload": { "name": pub_uid }
                                            }
                                        }
                                    })
                                    .to_string();
                                    let _ = tx_c.send(nick_evt);
                                }
                            }
                            Err(e) => {
                                eprintln!("SFU subscriber offer error for {sub_sid} <- {pub_sid}: {e}");
                            }
                        }
                    });
                    let _ = tx.send(json!({ "id": req_id, "type": "message", "message": {} }).to_string());
                    return true;
                }

                if rec_sid != sid && msg_type == "answer" {
                    let sdp = data
                        .pointer("/payload/sdp")
                        .and_then(|x| x.as_str())
                        .unwrap_or("")
                        .to_string();
                    crate::sfu::handle_subscriber_answer(
                        sid.clone(),
                        rec_sid.to_string(),
                        rtype,
                        sdp,
                    );
                    let _ = tx.send(json!({ "id": req_id, "type": "message", "message": {} }).to_string());
                    return true;
                }

                if msg_type == "candidate" {
                    let cand = data
                        .pointer("/payload/candidate/candidate")
                        .and_then(|x| x.as_str())
                        .unwrap_or("");
                    if !cand.is_empty() {
                        crate::sfu::add_candidate(
                            sid.clone(),
                            rec_sid.to_string(),
                            rtype,
                            cand.to_string(),
                        );
                    }
                    let _ = tx.send(json!({ "id": req_id, "type": "message", "message": {} }).to_string());
                    return true;
                }

                if rec_sid == sid && matches!(msg_type, "mute" | "unmute" | "nickChanged" | "control") {
                    if let Ok(sessions) = hub().sessions.lock() {
                        if let Some(rtok) = sessions.get(sid).and_then(|e| e.room_token.clone()) {
                            drop(sessions);
                            send_to_room(&rtok, &out_evt, Some(sid));
                        }
                    }
                    let _ = tx.send(json!({ "id": req_id, "type": "message", "message": {} }).to_string());
                    return true;
                }
            }

            if rec_type == "session" && !rec_sid.is_empty() {
                let delivered = hub()
                    .sessions
                    .lock()
                    .ok()
                    .is_some_and(|s| s.contains_key(rec_sid));
                eprintln!("SIGNALING MSG {} -> {} (delivered={})", sid, rec_sid, delivered);
                send_to_session(rec_sid, &out_evt);
            } else if let Ok(sessions) = hub().sessions.lock() {
                if let Some(rtok) = sessions.get(sid).and_then(|e| e.room_token.clone()) {
                    drop(sessions);
                    send_to_room(&rtok, &out_evt, Some(sid));
                }
            }
            let _ = tx.send(json!({ "id": req_id, "type": "message", "message": {} }).to_string());
        }
        "bye" => {
            if let Some(ref sid) = *my_sid {
                let _ = leave_current_room(sid);
            }
            let _ = tx.send(json!({ "id": req_id, "type": "bye", "bye": {} }).to_string());
            return false;
        }
        other => {
            eprintln!("SIGNALING UNKNOWN TYPE: {} -> {}", other, text);
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ticket_and_session_helpers_work() {
        assert!(room_user_sessions("nonexistent", "alice").is_empty());
        assert_eq!(gen_hex(24).len(), 48);
    }

    #[test]
    fn two_users_p2p_call_signaling_flow() {
        let dir = std::env::temp_dir().join(format!("rustcloud_sig_test_{}", gen_hex(6)));
        let _ = std::fs::create_dir_all(&dir);
        let state = crate::state::AppState {
            data_dir: dir.clone(),
            public_base_url: None,
            port: 8080,
            max_versions: crate::config::DEFAULT_MAX_VERSIONS,
            uploads_root: dir.join("uploads"),
            users: HashMap::new(),
            user_roots: HashMap::new(),
            login_flow: std::sync::Arc::new(Mutex::new(HashMap::new())),
            push_tx: tokio::sync::broadcast::channel::<std::sync::Arc<crate::state::PushPayload>>(16).0,
            db: std::sync::Arc::new(Mutex::new(rusqlite::Connection::open_in_memory().unwrap())),
            db_read: std::sync::Arc::new(Mutex::new(Vec::new())),
            locks: std::sync::Arc::new(Mutex::new(HashMap::new())),
        };
        let tok_a = issue_ticket(&state, "alice");
        let tok_b = issue_ticket(&state, "bob");

        let (tx_a, mut rx_a) = mpsc::unbounded_channel::<String>();
        let (tx_b, mut rx_b) = mpsc::unbounded_channel::<String>();
        let (mut sid_a, mut uid_a) = (None, None);
        let (mut sid_b, mut uid_b) = (None, None);

        // 1. Alice and Bob hello
        assert!(process_client_message(
            &state,
            &mut sid_a,
            &mut uid_a,
            &tx_a,
            &json!({"type":"hello","id":"1","hello":{"version":"1.0","auth":{"params":{"ticket":tok_a,"userid":"alice"}}}}).to_string()
        ));
        assert!(process_client_message(
            &state,
            &mut sid_b,
            &mut uid_b,
            &tx_b,
            &json!({"type":"hello","id":"1","hello":{"version":"1.0","auth":{"params":{"ticket":tok_b,"userid":"bob"}}}}).to_string()
        ));
        let hello_a: Value = serde_json::from_str(&rx_a.try_recv().unwrap()).unwrap();
        let hello_b: Value = serde_json::from_str(&rx_b.try_recv().unwrap()).unwrap();
        assert_eq!(hello_a["hello"]["version"], "1.0");
        assert!(hello_a["hello"]["server"]["features"].as_array().unwrap().contains(&json!("audio-video-permissions")));
        let a_sid = hello_a["hello"]["sessionid"].as_str().unwrap().to_string();
        let b_sid = hello_b["hello"]["sessionid"].as_str().unwrap().to_string();

        // 2. Both join room "room123"
        let rtok = format!("room_{}", gen_hex(4));
        process_client_message(&state, &mut sid_a, &mut uid_a, &tx_a, &json!({"type":"room","id":"2","room":{"roomid":rtok}}).to_string());
        process_client_message(&state, &mut sid_b, &mut uid_b, &tx_b, &json!({"type":"room","id":"2","room":{"roomid":rtok}}).to_string());
        let _ = rx_a.try_recv().unwrap(); // room ack
        let join_for_a: Value = serde_json::from_str(&rx_a.try_recv().unwrap()).unwrap();
        assert_eq!(join_for_a["event"]["type"], "join");
        assert_eq!(join_for_a["event"]["join"][0]["sessionid"], b_sid);
        let _ = rx_b.try_recv().unwrap(); // room ack
        let _ = rx_b.try_recv().unwrap(); // existing peers (alice)

        // 3. Alice starts call -> roomlist + participants update delivered
        set_user_call_flags(&rtok, "alice", 3);
        let upd1: Value = serde_json::from_str(&rx_b.try_recv().unwrap()).unwrap();
        assert_eq!(upd1["event"]["target"], "roomlist");
        assert_eq!(upd1["event"]["update"]["properties"]["participant-list"], true);
        let upd2: Value = serde_json::from_str(&rx_b.try_recv().unwrap()).unwrap();
        assert_eq!(upd2["event"]["target"], "participants");
        assert_eq!(upd2["event"]["update"]["users"][0]["inCall"], 3);
        let _ = rx_a.try_recv();
        let _ = rx_a.try_recv();

        // 3b. Bob joins call -> Bob receives BOTH alice and bob in participants update
        set_user_call_flags(&rtok, "bob", 3);
        let _ = rx_b.try_recv().unwrap(); // roomlist
        let upd_b: Value = serde_json::from_str(&rx_b.try_recv().unwrap()).unwrap();
        let users_b = upd_b["event"]["update"]["users"].as_array().unwrap();
        assert_eq!(users_b.len(), 2);
        assert!(users_b.iter().any(|u| u["userid"] == "alice" && u["inCall"] == 3));
        assert!(users_b.iter().any(|u| u["userid"] == "bob" && u["inCall"] == 3));
        let _ = rx_a.try_recv();
        let _ = rx_a.try_recv();

        // 3c. Chat comment / reaction broadcast includes roomid and lastCommonRead
        broadcast_room_chat_comment(&rtok, json!({"id": -1, "systemMessage": "reaction", "message": "👍"}), 42);
        let chat_b: Value = serde_json::from_str(&rx_b.try_recv().unwrap()).unwrap();
        assert_eq!(chat_b["event"]["message"]["roomid"], rtok);
        assert_eq!(chat_b["event"]["message"]["data"]["chat"]["comment"]["lastCommonRead"], 42);
        let _ = rx_a.try_recv();

        // 4. Alice sends WebRTC offer to Bob -> Bob receives top-level type=="message"
        process_client_message(
            &state,
            &mut sid_a,
            &mut uid_a,
            &tx_a,
            &json!({"type":"message","id":"3","message":{"recipient":{"type":"session","sessionid":b_sid},"data":{"type":"offer","payload":{"sdp":"v=0..."}}}}).to_string(),
        );
        let offer_at_b: Value = serde_json::from_str(&rx_b.try_recv().unwrap()).unwrap();
        assert_eq!(offer_at_b["type"], "message");
        assert_eq!(offer_at_b["message"]["sender"]["sessionid"], a_sid);
        assert_eq!(offer_at_b["message"]["data"]["type"], "offer");
        let _ = rx_a.try_recv().unwrap(); // message ack

        // 5. Bob sends WebRTC answer to Alice -> Alice receives top-level type=="message"
        process_client_message(
            &state,
            &mut sid_b,
            &mut uid_b,
            &tx_b,
            &json!({"type":"message","id":"4","message":{"recipient":{"type":"session","sessionid":a_sid},"data":{"type":"answer","payload":{"sdp":"v=0..."}}}}).to_string(),
        );
        let answer_at_a: Value = serde_json::from_str(&rx_a.try_recv().unwrap()).unwrap();
        assert_eq!(answer_at_a["type"], "message");
        assert_eq!(answer_at_a["message"]["sender"]["sessionid"], b_sid);
        assert_eq!(answer_at_a["message"]["data"]["type"], "answer");

        let _ = std::fs::remove_dir_all(dir);
    }
}
