//! notify_push: WebSocket-уведомления клиентам.

use axum::extract::ws::{Message as WsMessage, WebSocket, WebSocketUpgrade};
use axum::extract::{ConnectInfo, State};
use std::net::SocketAddr;
use axum::response::Response;
use tokio::sync::broadcast;

use crate::state::{AppState, PushPayload};
/// GET /ws — notify_push: клиент шлёт две текстовые строки (username, password),
/// получает "authenticated", дальше сервер пушит "notify_file" при изменениях.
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
    // Аутентификация: два текстовых сообщения — username, затем password.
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
    let ok = creds.len() == 2
        && state
            .users
            .get(&creds[0])
            .is_some_and(|h| crate::users::verify_password(&creds[1], h));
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
    // Клиент после аутентификации шлёт "listen notify_file_id" — тогда шлём
    // ему точечные списки id, остальным — "notify_file" (полный рескан).
    let mut opted_in = false;
    let mut rx = state.push_tx.subscribe();
    loop {
        tokio::select! {
            msg = rx.recv() => match msg {
                Ok(payload) => {
                    let text = match &*payload {
                        PushPayload::All => "notify_file".to_string(),
                        PushPayload::Ids(ids) => {
                            if !opted_in || ids.is_empty() {
                                "notify_file".to_string()
                            } else {
                                let list: Vec<String> =
                                    ids.iter().map(|i| i.to_string()).collect();
                                format!("notify_file_id [{}]", list.join(","))
                            }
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
                    }
                }
                Some(Ok(_)) => {} // ping/pong/close обрабатывает axum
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
