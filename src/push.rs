//! notify_push: WebSocket notifications to clients.

use axum::extract::ws::{Message as WsMessage, WebSocket, WebSocketUpgrade};
use axum::extract::{ConnectInfo, State};
use std::net::SocketAddr;
use axum::response::Response;
use tokio::sync::broadcast;

use crate::state::{AppState, PushPayload};
/// GET /ws — notify_push: the client sends two text lines (username, password),
/// gets "authenticated", then the server pushes "notify_file" on changes.
pub(crate) async fn ws_handler(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    upgrade: WebSocketUpgrade,
) -> Response {
    eprintln!("ws: попытка подключения с {}", peer.ip());
    upgrade.on_upgrade(move |socket| ws_connection(state, socket, peer.ip()))
}

pub(crate) async fn ws_connection(state: AppState, mut socket: WebSocket, peer: std::net::IpAddr) {
    eprintln!("ws: клиент подключился с {peer}");
    // Authentication: two text messages — username, then password.
    let mut creds: Vec<String> = Vec::new();
    for _ in 0..2 {
        match tokio::time::timeout(std::time::Duration::from_secs(30), socket.recv()).await {
            Ok(Some(Ok(WsMessage::Text(t)))) => creds.push(t.to_string()),
            other => {
                eprintln!("ws: клиент оборвал соединение до аутентификации: {other:?}");
                return;
            }
        }
    }
    let ok = creds.len() == 2 && crate::auth::verify_user_secret(&state, &creds[0], &creds[1]);
    if !ok {
        eprintln!("ws: неверные креды для пользователя {:?}", creds[0]);
        let _ = socket.send(WsMessage::Text("err: Invalid credentials".into())).await;
        return;
    }
    if socket.send(WsMessage::Text("authenticated".into())).await.is_err() {
        eprintln!("ws: не удалось отправить authenticated");
        return;
    }
    eprintln!("ws: аутентифицирован как {}", creds[0]);
    // After authentication the client sends "listen notify_file_id" — then we
    // send it targeted id lists; everyone else gets "notify_file" (full rescan).
    let mut opted_in = false;
    let mut path_opted_in = false;
    let mut notif_opted_in = false;
    let mut rx = state.push_tx.subscribe();
    loop {
        tokio::select! {
            msg = rx.recv() => match msg {
                Ok(payload) => {
                    let text = match &*payload {
                        PushPayload::All => "notify_file".to_string(),
                        PushPayload::Ids(ids) => {
                            // Path-aware clients receive the accompanying Paths
                            // event instead of a duplicate generic rescan.
                            if path_opted_in {
                                continue;
                            }
                            if !opted_in || ids.is_empty() {
                                "notify_file".to_string()
                            } else {
                                let list: Vec<String> =
                                    ids.iter().map(|i| i.to_string()).collect();
                                format!("notify_file_id [{}]", list.join(","))
                            }
                        }
                        PushPayload::Paths(events) => {
                            if !path_opted_in {
                                continue;
                            }
                            let paths: Vec<serde_json::Value> = events
                                .iter()
                                .filter(|event| event.user.as_str() == creds[0].as_str())
                                .map(|event| {
                                    serde_json::json!({
                                        "path": event.path,
                                        "area": event.area,
                                    })
                                })
                                .collect();
                            if paths.is_empty() {
                                continue;
                            }
                            format!("notify_file_path {}", serde_json::json!({"paths": paths}))
                        }
                        PushPayload::Share { owner, path, recipient } => {
                            if creds[0].as_str() != owner.as_str()
                                && recipient.as_deref() != Some(creds[0].as_str())
                            {
                                continue;
                            }
                            format!(
                                "notify_share {}",
                                serde_json::json!({"path": path})
                            )
                        }
                        PushPayload::Notification { users } => {
                            if !notif_opted_in || !users.iter().any(|u| u.as_str() == creds[0].as_str()) {
                                continue;
                            }
                            "notify_notification".to_string()
                        }
                    };
                    if socket.send(WsMessage::Text(text.clone().into())).await.is_err() {
                        return;
                    }
                    eprintln!("ws: -> {}", text);
                }
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(_) => return,
            },
            incoming = socket.recv() => match incoming {
                Some(Ok(WsMessage::Text(t))) => {
                    eprintln!("ws: <- {}", t);
                    if t.as_str() == "listen notify_file_id" {
                        opted_in = true;
                    } else if t.as_str() == "listen notify_file_paths" {
                        path_opted_in = true;
                    } else if t.as_str() == "listen notify_notification" {
                        notif_opted_in = true;
                    }
                }
                Some(Ok(_)) => {} // ping/pong/close handled by axum
                Some(Err(e)) => {
                    eprintln!("ws: ошибка соединения: {e}");
                    return;
                }
                None => {
                    eprintln!("ws: клиент закрыл соединение");
                    return;
                }
            },
        }
    }
}
