use super::*;

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::Arc;

    fn test_state(tag: &str) -> (AppState, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("rustcloud-talk-{tag}-{}", now_ts()));
        let alice_root = dir.join("alice");
        let bob_root = dir.join("bob");
        let carol_root = dir.join("carol");
        std::fs::create_dir_all(&alice_root).unwrap();
        std::fs::create_dir_all(&bob_root).unwrap();
        std::fs::create_dir_all(&carol_root).unwrap();
        let mut users = HashMap::new();
        users.insert("alice".into(), crate::users::hash_password("pw"));
        users.insert("bob".into(), crate::users::hash_password("pw"));
        users.insert("carol".into(), crate::users::hash_password("pw"));
        let mut user_roots = HashMap::new();
        user_roots.insert("alice".into(), alice_root);
        user_roots.insert("bob".into(), bob_root);
        user_roots.insert("carol".into(), carol_root);
        let state = AppState {
            data_dir: dir.clone(),
            public_base_url: None,
            port: 8080,
            max_versions: crate::config::DEFAULT_MAX_VERSIONS,
            uploads_root: dir.join("uploads"),
            users,
            user_roots,
            login_flow: Arc::new(std::sync::Mutex::new(HashMap::new())),
            push_tx: tokio::sync::broadcast::channel::<Arc<crate::state::PushPayload>>(16).0,
            db: Arc::new(std::sync::Mutex::new(
                rusqlite::Connection::open_in_memory().unwrap(),
            )),
            db_read: Arc::new(std::sync::Mutex::new(Vec::new())),
            locks: Arc::new(std::sync::Mutex::new(HashMap::new())),
        };
        db_init(&state);
        (state, dir)
    }

    fn auth_headers(user: &str) -> HeaderMap {
        let tok = match user {
            "alice" => "YWxpY2U6cHc=",
            "bob" => "Ym9iOnB3",
            "carol" => "Y2Fyb2w6cHc=",
            _ => "",
        };
        let mut h = HeaderMap::new();
        h.insert(
            axum::http::header::AUTHORIZATION,
            HeaderValue::from_str(&format!("Basic {}", tok)).unwrap(),
        );
        h
    }

    async fn resp_json(resp: Response) -> (StatusCode, HeaderMap, Value) {
        let status = resp.status();
        let headers = resp.headers().clone();
        let body = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        let val: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
        (status, headers, val)
    }

    #[tokio::test]
    async fn one_to_one_room_dedup_and_messaging() {
        let (state, dir) = test_state("dedup");
        let h_alice = auth_headers("alice");
        let h_bob = auth_headers("bob");
        let uri: Uri = "/ocs/v2.php/apps/spreed/api/v4/room?format=json".parse().unwrap();

        // Create 1-on-1 alice -> bob
        let body = Bytes::from(r#"{"roomType":1,"invite":"bob"}"#);
        let mut h_json = h_alice.clone();
        h_json.insert(axum::http::header::CONTENT_TYPE, HeaderValue::from_static("application/json"));
        let (st, _, v1) = resp_json(room_create(State(state.clone()), h_json.clone(), uri.clone(), body.clone()).await).await;
        assert_eq!(st, StatusCode::CREATED);
        let token = v1["ocs"]["data"]["token"].as_str().unwrap().to_string();
        assert_eq!(v1["ocs"]["data"]["displayName"], "bob");

        // Deduplicate on second call
        let (st2, _, v2) = resp_json(room_create(State(state.clone()), h_json, uri.clone(), body).await).await;
        assert_eq!(st2, StatusCode::OK);
        assert_eq!(v2["ocs"]["data"]["token"], token);

        // Bob lists rooms and sees alice as displayName
        let (st_list, _, vlist) = resp_json(
            rooms_list(State(state.clone()), h_bob.clone(), uri.clone(), Query(RoomsListQuery { include_last_message: true })).await,
        )
        .await;
        assert_eq!(st_list, StatusCode::OK);
        assert_eq!(vlist["ocs"]["data"].as_array().unwrap().len(), 1);
        assert_eq!(vlist["ocs"]["data"][0]["displayName"], "alice");

        // Alice sends a message
        let chat_uri: Uri = format!("/ocs/v2.php/apps/spreed/api/v1/chat/{}?format=json", token).parse().unwrap();
        let mut h_send = h_alice.clone();
        h_send.insert(axum::http::header::CONTENT_TYPE, HeaderValue::from_static("application/json"));
        let (st_send, _, vsend) = resp_json(
            chat_send(
                State(state.clone()),
                h_send.clone(),
                chat_uri.clone(),
                Path(("v1".into(), token.clone())),
                Bytes::from(r#"{"message":"Hello Bob!","referenceId":"ref-1"}"#),
            )
            .await,
        )
        .await;
        assert_eq!(st_send, StatusCode::CREATED);
        let msg_id = vsend["ocs"]["data"]["id"].as_i64().unwrap();
        assert_eq!(vsend["ocs"]["data"]["message"], "Hello Bob!");
        assert_eq!(vsend["ocs"]["data"]["referenceId"], "ref-1");

        // Bob edits is forbidden
        let (st_edit_bob, _, _) = resp_json(
            chat_edit(
                State(state.clone()),
                {
                    let mut h = h_bob.clone();
                    h.insert(axum::http::header::CONTENT_TYPE, HeaderValue::from_static("application/json"));
                    h
                },
                chat_uri.clone(),
                Path(("v1".into(), token.clone(), msg_id)),
                Bytes::from(r#"{"message":"Hacked"}"#),
            )
            .await,
        )
        .await;
        assert_eq!(st_edit_bob, StatusCode::FORBIDDEN);

        // Alice edits her message
        let (st_edit_alice, _, vedit) = resp_json(
            chat_edit(
                State(state.clone()),
                h_send.clone(),
                chat_uri.clone(),
                Path(("v1".into(), token.clone(), msg_id)),
                Bytes::from(r#"{"message":"Hello Bob (edited)"}"#),
            )
            .await,
        )
        .await;
        assert_eq!(st_edit_alice, StatusCode::OK);
        assert_eq!(vedit["ocs"]["data"]["message"], "Hello Bob (edited)");
        assert_eq!(vedit["ocs"]["data"]["lastEditActorId"], "alice");

        // Bob receives history (lookIntoFuture=0)
        let (st_recv, hdrs, vrecv) = resp_json(
            chat_receive(
                State(state.clone()),
                h_bob.clone(),
                chat_uri.clone(),
                Path(("v1".into(), token.clone())),
                Query(ChatReceiveQuery {
                    look_into_future: 0,
                    limit: 50,
                    last_known_message_id: 0,
                    include_last_known: 0,
                    timeout: 1,
                    set_read_marker: 1,
                }),
            )
            .await,
        )
        .await;
        assert_eq!(st_recv, StatusCode::OK);
        assert_eq!(vrecv["ocs"]["data"].as_array().unwrap().len(), 2);
        assert_eq!(vrecv["ocs"]["data"][0]["message"], "Hello Bob (edited)");
        assert_eq!(vrecv["ocs"]["data"][1]["systemMessage"], "conversation_created");
        assert!(hdrs.get("X-Chat-Last-Given").is_some());

        // Carol (non-participant) cannot read or send
        let h_carol = auth_headers("carol");
        let (st_carol, _, _) = resp_json(
            chat_receive(
                State(state.clone()),
                h_carol,
                chat_uri.clone(),
                Path(("v1".into(), token.clone())),
                Query(ChatReceiveQuery {
                    look_into_future: 0,
                    limit: 50,
                    last_known_message_id: 0,
                    include_last_known: 0,
                    timeout: 1,
                    set_read_marker: 0,
                }),
            )
            .await,
        )
        .await;
        assert_eq!(st_carol, StatusCode::NOT_FOUND);

        // Alice deletes her message
        let (st_del, _, vdel) = resp_json(
            chat_delete(
                State(state.clone()),
                h_alice,
                chat_uri,
                Path(("v1".into(), token.clone(), msg_id)),
            )
            .await,
        )
        .await;
        assert_eq!(st_del, StatusCode::OK);
        assert_eq!(vdel["ocs"]["data"]["systemMessage"], "message_deleted");
        assert_eq!(vdel["ocs"]["data"]["parent"]["deleted"], true);
        assert_eq!(vdel["ocs"]["data"]["parent"]["messageType"], "comment_deleted");

        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn long_poll_wakes_up_on_new_message() {
        let (state, dir) = test_state("longpoll");
        let h_alice = auth_headers("alice");
        let h_bob = auth_headers("bob");
        let uri: Uri = "/ocs/v2.php/apps/spreed/api/v4/room?format=json".parse().unwrap();

        let mut h_json = h_alice.clone();
        h_json.insert(axum::http::header::CONTENT_TYPE, HeaderValue::from_static("application/json"));
        let (_, _, v1) = resp_json(
            room_create(
                State(state.clone()),
                h_json.clone(),
                uri,
                Bytes::from(r#"{"roomType":1,"invite":"bob"}"#),
            )
            .await,
        )
        .await;
        let token = v1["ocs"]["data"]["token"].as_str().unwrap().to_string();
        let init_id = v1["ocs"]["data"]["lastMessage"]["id"].as_i64().unwrap_or(0);
        let chat_uri: Uri = format!("/ocs/v2.php/apps/spreed/api/v1/chat/{}?format=json", token).parse().unwrap();

        let st_clone = state.clone();
        let tok_clone = token.clone();
        let uri_clone = chat_uri.clone();
        let poll_task = tokio::spawn(async move {
            chat_receive(
                State(st_clone),
                h_bob,
                uri_clone,
                Path(("v1".into(), tok_clone)),
                Query(ChatReceiveQuery {
                    look_into_future: 1,
                    limit: 50,
                    last_known_message_id: init_id,
                    include_last_known: 0,
                    timeout: 5,
                    set_read_marker: 1,
                }),
            )
            .await
        });

        tokio::time::sleep(Duration::from_millis(80)).await;
        let _ = chat_send(
            State(state.clone()),
            h_json,
            chat_uri,
            Path(("v1".into(), token)),
            Bytes::from(r#"{"message":"Live ping!"}"#),
        )
        .await;

        let poll_resp = poll_task.await.unwrap();
        let (st, _, vpoll) = resp_json(poll_resp).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(vpoll["ocs"]["data"][0]["message"], "Live ping!");

        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn room_create_accepts_query_params() {
        let (state, dir) = test_state("qparams");
        let mut h_alice = auth_headers("alice");
        h_alice.insert(axum::http::header::ACCEPT, HeaderValue::from_static("application/json"));
        let mut h_bob = auth_headers("bob");
        h_bob.insert(axum::http::header::ACCEPT, HeaderValue::from_static("application/json"));
        let uri: Uri = "/ocs/v2.php/apps/spreed/api/v4/room?invite=bob&source=users&roomType=1"
            .parse()
            .unwrap();
        let (st, _, v) = resp_json(
            room_create(State(state.clone()), h_alice, uri, Bytes::new()).await,
        )
        .await;
        assert_eq!(st, StatusCode::CREATED);
        assert_eq!(v["ocs"]["data"]["type"], ROOM_TYPE_ONE_TO_ONE);
        assert_eq!(v["ocs"]["data"]["displayName"], "bob");

        let list_uri: Uri = "/ocs/v2.php/apps/spreed/api/v4/room?format=json".parse().unwrap();
        let (st_bob, _, vbob) = resp_json(
            rooms_list(
                State(state),
                h_bob,
                list_uri,
                Query(RoomsListQuery { include_last_message: true }),
            )
            .await,
        )
        .await;
        assert_eq!(st_bob, StatusCode::OK);
        assert_eq!(vbob["ocs"]["data"].as_array().unwrap().len(), 1);
        assert_eq!(vbob["ocs"]["data"][0]["displayName"], "alice");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn attachment_folder_and_shared_file() {
        let (state, dir) = test_state("attach");
        let mut h_alice = auth_headers("alice");
        h_alice.insert(axum::http::header::ACCEPT, HeaderValue::from_static("application/json"));
        let uri: Uri = "/ocs/v2.php/apps/spreed/api/v4/room?invite=bob&roomType=1"
            .parse()
            .unwrap();
        let (st, _, v) = resp_json(
            room_create(State(state.clone()), h_alice.clone(), uri, Bytes::new()).await,
        )
        .await;
        assert_eq!(st, StatusCode::CREATED);
        let token = v["ocs"]["data"]["token"].as_str().unwrap().to_string();

        let att_uri: Uri = format!("/ocs/v2.php/apps/spreed/api/v1/chat/{token}/attachment/folder").parse().unwrap();
        let (st_att, _, v_att) = resp_json(
            chat_attachment_folder(State(state.clone()), h_alice, att_uri, Path(("v1".into(), token.clone()))).await,
        )
        .await;
        assert_eq!(st_att, StatusCode::OK);
        assert_eq!(v_att["ocs"]["data"]["folder"], "Talk");
        assert!(v_att["ocs"]["data"]["renames"].is_object());
        assert!(state.user_root("alice").join("Talk").is_dir());

        let mid = post_shared_file_message(
            &state,
            "alice",
            &token,
            42,
            "photo.jpg",
            "Talk/photo.jpg",
            1234,
            "image/jpeg",
            "https://cloud.maytri.ru",
            "ref-att-1",
        )
        .unwrap();
        assert!(mid > 0);

        let srch = unified_search_messages(
            &state,
            "alice",
            "talk-message",
            "hello",
            "",
            20,
            0,
            "https://cloud.maytri.ru",
        );
        assert!(srch["entries"].is_array());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn test_chat_mentions_formatting() {
        let (state, dir) = test_state("mentions");
        let h_alice = auth_headers("alice");
        let resp = room_create(
            State(state.clone()),
            h_alice.clone(),
            Uri::from_static("/ocs/v2.php/apps/spreed/api/v4/room?format=json"),
            Bytes::from(r#"{"roomType":2,"roomName":"Mentions"}"#),
        )
        .await;
        let (_st, _hdrs, v) = resp_json(resp).await;
        let tok = v["ocs"]["data"]["token"].as_str().unwrap().to_string();

        let send_resp = chat_send(
            State(state.clone()),
            h_alice,
            format!("/ocs/v2.php/apps/spreed/api/v1/chat/{tok}?format=json").parse().unwrap(),
            Path(("v1".into(), tok.clone())),
            Bytes::from(r#"{"message":"Hi @bob and @\"all\", ignore `@bob` and mail@bob.com"}"#),
        )
        .await;
        let (st, _hdrs, sv) = resp_json(send_resp).await;
        assert_eq!(st, StatusCode::CREATED);
        let data = &sv["ocs"]["data"];
        assert_eq!(
            data["message"],
            "Hi {mention-user1} and {mention-call1}, ignore `@bob` and mail@bob.com"
        );
        assert_eq!(data["messageParameters"]["mention-user1"]["type"], "user");
        assert_eq!(data["messageParameters"]["mention-user1"]["id"], "bob");
        assert_eq!(data["messageParameters"]["mention-user1"]["mention-id"], "bob");
        assert_eq!(data["messageParameters"]["mention-call1"]["type"], "call");
        assert_eq!(data["messageParameters"]["mention-call1"]["mention-id"], "all");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn test_chat_send_silent_skips_notifications() {
        let (state, dir) = test_state("silent");
        let h_alice = auth_headers("alice");
        let h_bob = auth_headers("bob");
        let resp = room_create(
            State(state.clone()),
            h_alice.clone(),
            Uri::from_static("/ocs/v2.php/apps/spreed/api/v4/room?format=json"),
            Bytes::from(r#"{"roomType":1,"invite":"bob"}"#),
        )
        .await;
        let (_st, _hdrs, v) = resp_json(resp).await;
        let tok = v["ocs"]["data"]["token"].as_str().unwrap().to_string();

        let send_resp = chat_send(
            State(state.clone()),
            h_alice,
            format!("/ocs/v2.php/apps/spreed/api/v1/chat/{tok}?format=json").parse().unwrap(),
            Path(("v1".into(), tok.clone())),
            Bytes::from(r#"{"message":"Quiet ping","silent":true}"#),
        )
        .await;
        let (st, _hdrs, _sv) = resp_json(send_resp).await;
        assert_eq!(st, StatusCode::CREATED);

        let notif_resp = notifications_list(
            State(state.clone()),
            h_bob,
            Uri::from_static("/ocs/v2.php/apps/notifications/api/v2/notifications?format=json"),
        )
        .await;
        let (_nst, _nhdrs, nv) = resp_json(notif_resp).await;
        assert_eq!(nv["ocs"]["data"].as_array().unwrap().len(), 0);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn test_leave_self_moderators_and_emoji_color() {
        let (state, dir) = test_state("mod_leave");
        let h_alice = auth_headers("alice");
        let h_bob = auth_headers("bob");

        let resp = room_create(
            State(state.clone()),
            h_alice.clone(),
            Uri::from_static("/ocs/v2.php/apps/spreed/api/v4/room?format=json"),
            Bytes::from(r#"{"roomType":3,"roomName":"talks"}"#),
        )
        .await;
        let (_st, _hdrs, v) = resp_json(resp).await;
        let tok = v["ocs"]["data"]["token"].as_str().unwrap().to_string();

        let _ = room_add_participant(
            State(state.clone()),
            h_alice.clone(),
            format!("/ocs/v2.php/apps/spreed/api/v4/room/{tok}/participants?format=json").parse().unwrap(),
            Path(("v4".into(), tok.clone())),
            Bytes::from(r#"{"newParticipant":"bob","source":"users"}"#),
        )
        .await;

        let p_resp = room_participants(
            State(state.clone()),
            h_alice.clone(),
            format!("/ocs/v2.php/apps/spreed/api/v4/room/{tok}/participants?format=json").parse().unwrap(),
            Path(("v4".into(), tok.clone())),
        )
        .await;
        let (_, _, pv) = resp_json(p_resp).await;
        let bob_att = pv["ocs"]["data"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["actorId"] == "bob")
            .unwrap()["attendeeId"]
            .as_i64()
            .unwrap();

        let prom = room_promote_moderator(
            State(state.clone()),
            h_alice.clone(),
            format!("/ocs/v2.php/apps/spreed/api/v4/room/{tok}/moderators?format=json").parse().unwrap(),
            Path(("v4".into(), tok.clone())),
            Bytes::from(format!(r#"{{"attendeeId":{bob_att}}}"#)),
        )
        .await;
        assert_eq!(prom.status(), StatusCode::OK);

        let em = room_avatar_emoji(
            State(state.clone()),
            h_bob.clone(),
            format!("/ocs/v2.php/apps/spreed/api/v1/room/{tok}/avatar/emoji?format=json").parse().unwrap(),
            Path(("v1".into(), tok.clone())),
            Bytes::from(r#"{"emoji":"🔥","color":"ff5722"}"#),
        )
        .await;
        assert_eq!(em.status(), StatusCode::OK);
        let av = room_avatar(
            State(state.clone()),
            h_alice.clone(),
            format!("/ocs/v2.php/apps/spreed/api/v1/room/{tok}/avatar").parse().unwrap(),
            Path(("v1".into(), tok.clone())),
        )
        .await;
        let av_bytes = axum::body::to_bytes(av.into_body(), usize::MAX).await.unwrap();
        let av_str = String::from_utf8_lossy(&av_bytes);
        assert!(av_str.contains("#ff5722"));
        assert!(av_str.contains("🔥"));

        let lv = room_leave_self(
            State(state.clone()),
            h_bob.clone(),
            format!("/ocs/v2.php/apps/spreed/api/v4/room/{tok}/participants/self?format=json").parse().unwrap(),
            Path(("v4".into(), tok.clone())),
        )
        .await;
        assert_eq!(lv.status(), StatusCode::OK);

        let lr = listed_rooms(
            State(state.clone()),
            h_bob,
            Uri::from_static("/ocs/v2.php/apps/spreed/api/v4/listed-room?format=json"),
            Query(ListedRoomsQuery { search_term: String::new() }),
        )
        .await;
        let (_, _, lrv) = resp_json(lr).await;
        assert!(lrv["ocs"]["data"].as_array().unwrap().iter().any(|r| r["token"] == tok));

        let nts = room_note_to_self(
            State(state.clone()),
            h_alice.clone(),
            Uri::from_static("/ocs/v2.php/apps/spreed/api/v4/room/note-to-self?format=json"),
        )
        .await;
        let (_, _, ntsv) = resp_json(nts).await;
        let nts_tok = ntsv["ocs"]["data"]["token"].as_str().unwrap().to_string();
        let mut h_svg = h_alice.clone();
        h_svg.insert(axum::http::header::ACCEPT, HeaderValue::from_static("image/svg+xml"));
        let nts_av = room_avatar(
            State(state.clone()),
            h_svg.clone(),
            format!("/ocs/v2.php/apps/spreed/api/v1/room/{nts_tok}/avatar").parse().unwrap(),
            Path(("v1".into(), nts_tok.clone())),
        )
        .await;
        let nts_bytes = axum::body::to_bytes(nts_av.into_body(), usize::MAX).await.unwrap();
        let nts_svg = String::from_utf8_lossy(&nts_bytes);
        assert!(nts_svg.contains("<svg") && nts_svg.contains("#0082c9") && nts_svg.contains("<path"));

        let nts_png = room_avatar(
            State(state.clone()),
            h_alice.clone(),
            format!("/ocs/v2.php/apps/spreed/api/v1/room/{nts_tok}/avatar").parse().unwrap(),
            Path(("v1".into(), nts_tok.clone())),
        )
        .await;
        let nts_png_bytes = axum::body::to_bytes(nts_png.into_body(), usize::MAX).await.unwrap();
        assert_eq!(&nts_png_bytes[..4], b"\x89PNG");

        let nts_dark = room_avatar(
            State(state.clone()),
            h_svg,
            format!("/ocs/v2.php/apps/spreed/api/v1/room/{nts_tok}/avatar/dark").parse().unwrap(),
            Path(("v1".into(), nts_tok)),
        )
        .await;
        let dark_bytes = axum::body::to_bytes(nts_dark.into_body(), usize::MAX).await.unwrap();
        assert!(String::from_utf8_lossy(&dark_bytes).contains("#1e293b"));

        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn test_mention_permissions_moderators_only() {
        let (state, dir) = test_state("mention_perms");
        let h_alice = auth_headers("alice");
        let h_bob = auth_headers("bob");

        let resp = room_create(
            State(state.clone()),
            h_alice.clone(),
            Uri::from_static("/ocs/v2.php/apps/spreed/api/v4/room?format=json"),
            Bytes::from(r#"{"roomType":2,"roomName":"MP"}"#),
        )
        .await;
        let (_, _, v) = resp_json(resp).await;
        let tok = v["ocs"]["data"]["token"].as_str().unwrap().to_string();

        let _ = room_add_participant(
            State(state.clone()),
            h_alice.clone(),
            format!("/ocs/v2.php/apps/spreed/api/v4/room/{tok}/participants?format=json").parse().unwrap(),
            Path(("v4".into(), tok.clone())),
            Bytes::from(r#"{"newParticipant":"bob","source":"users"}"#),
        )
        .await;

        let mp_resp = room_set_mention_permissions(
            State(state.clone()),
            h_alice.clone(),
            format!("/ocs/v2.php/apps/spreed/api/v4/room/{tok}/mention-permissions?format=json").parse().unwrap(),
            Path(("v4".into(), tok.clone())),
            Bytes::from(r#"{"mentionPermissions":1}"#),
        )
        .await;
        let (mst, _, mv) = resp_json(mp_resp).await;
        assert_eq!(mst, StatusCode::OK);
        assert_eq!(mv["ocs"]["data"]["mentionPermissions"], 1);

        let bob_send = chat_send(
            State(state.clone()),
            h_bob.clone(),
            format!("/ocs/v2.php/apps/spreed/api/v1/chat/{tok}?format=json").parse().unwrap(),
            Path(("v1".into(), tok.clone())),
            Bytes::from(r#"{"message":"Hey @all"}"#),
        )
        .await;
        let (_, _, bsv) = resp_json(bob_send).await;
        assert_eq!(bsv["ocs"]["data"]["message"], "Hey @all");

        let alice_send = chat_send(
            State(state.clone()),
            h_alice,
            format!("/ocs/v2.php/apps/spreed/api/v1/chat/{tok}?format=json").parse().unwrap(),
            Path(("v1".into(), tok.clone())),
            Bytes::from(r#"{"message":"Hey @all"}"#),
        )
        .await;
        let (_, _, asv) = resp_json(alice_send).await;
        assert_eq!(asv["ocs"]["data"]["message"], "Hey {mention-call1}");

        let ac = chat_mentions(
            State(state.clone()),
            h_bob,
            format!("/ocs/v2.php/apps/spreed/api/v1/chat/{tok}/mentions?format=json").parse().unwrap(),
            Path(("v1".into(), tok)),
            Query(AutocompleteQuery { search: String::new(), limit: 50 }),
        )
        .await;
        let (_, _, acv) = resp_json(ac).await;
        assert!(!acv["ocs"]["data"].as_array().unwrap().iter().any(|x| x["id"] == "all"));

        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn test_permissions_lobby_and_moderator_delete() {
        let (state, dir) = test_state("perms_lobby");
        let h_alice = auth_headers("alice");
        let h_bob = auth_headers("bob");

        let resp = room_create(
            State(state.clone()),
            h_alice.clone(),
            Uri::from_static("/ocs/v2.php/apps/spreed/api/v4/room?format=json"),
            Bytes::from(r#"{"roomType":2,"roomName":"Perms"}"#),
        )
        .await;
        let (_, _, v) = resp_json(resp).await;
        let tok = v["ocs"]["data"]["token"].as_str().unwrap().to_string();

        let _ = room_add_participant(
            State(state.clone()),
            h_alice.clone(),
            format!("/ocs/v2.php/apps/spreed/api/v4/room/{tok}/participants?format=json").parse().unwrap(),
            Path(("v4".into(), tok.clone())),
            Bytes::from(r#"{"newParticipant":"bob","source":"users"}"#),
        )
        .await;

        let bsend = chat_send(
            State(state.clone()),
            h_bob.clone(),
            format!("/ocs/v2.php/apps/spreed/api/v1/chat/{tok}?format=json").parse().unwrap(),
            Path(("v1".into(), tok.clone())),
            Bytes::from(r#"{"message":"Bob msg"}"#),
        )
        .await;
        let (_, _, bsv) = resp_json(bsend).await;
        let msg_id = bsv["ocs"]["data"]["id"].as_i64().unwrap();

        let del = chat_delete(
            State(state.clone()),
            h_alice.clone(),
            format!("/ocs/v2.php/apps/spreed/api/v1/chat/{tok}/{msg_id}?format=json").parse().unwrap(),
            Path(("v1".into(), tok.clone(), msg_id)),
        )
        .await;
        let (_, _, dv) = resp_json(del).await;
        assert_eq!(dv["ocs"]["data"]["systemMessage"], "message_deleted");
        assert_eq!(dv["ocs"]["data"]["parent"]["message"], "Message deleted by moderator");

        let pr = room_participants(
            State(state.clone()),
            h_alice.clone(),
            format!("/ocs/v2.php/apps/spreed/api/v4/room/{tok}/participants?format=json").parse().unwrap(),
            Path(("v4".into(), tok.clone())),
        )
        .await;
        let (_, _, pv) = resp_json(pr).await;
        let bob_att = pv["ocs"]["data"].as_array().unwrap().iter().find(|p| p["actorId"] == "bob").unwrap()["attendeeId"].as_i64().unwrap();

        let up = room_set_attendee_permissions(
            State(state.clone()),
            h_alice.clone(),
            format!("/ocs/v2.php/apps/spreed/api/v4/room/{tok}/attendees/permissions?format=json").parse().unwrap(),
            Path(("v4".into(), tok.clone())),
            Bytes::from(format!(r#"{{"attendeeId":{bob_att},"method":"remove","permissions":256}}"#)),
        )
        .await;
        assert_eq!(up.status(), StatusCode::OK);

        let rx = reaction_add(
            State(state.clone()),
            h_bob.clone(),
            format!("/ocs/v2.php/apps/spreed/api/v1/reaction/{tok}/{msg_id}?format=json").parse().unwrap(),
            Path(("v1".into(), tok.clone(), msg_id)),
            Bytes::from(r#"{"reaction":"👍"}"#),
        )
        .await;
        assert_eq!(rx.status(), StatusCode::FORBIDDEN);

        // Revoke PERM_CHAT (128) from bob -> bob cannot send messages
        let _ = room_set_attendee_permissions(
            State(state.clone()),
            h_alice.clone(),
            format!("/ocs/v2.php/apps/spreed/api/v4/room/{tok}/attendees/permissions?format=json").parse().unwrap(),
            Path(("v4".into(), tok.clone())),
            Bytes::from(format!(r#"{{"attendeeId":{bob_att},"method":"remove","permissions":128}}"#)),
        )
        .await;

        let bob_chat = chat_send(
            State(state.clone()),
            h_bob,
            format!("/ocs/v2.php/apps/spreed/api/v1/chat/{tok}?format=json").parse().unwrap(),
            Path(("v1".into(), tok.clone())),
            Bytes::from(r#"{"message":"No chat perm"}"#),
        )
        .await;
        assert_eq!(bob_chat.status(), StatusCode::FORBIDDEN);

        let alice_chat = chat_send(
            State(state.clone()),
            h_alice,
            format!("/ocs/v2.php/apps/spreed/api/v1/chat/{tok}?format=json").parse().unwrap(),
            Path(("v1".into(), tok)),
            Bytes::from(r#"{"message":"Moderator works"}"#),
        )
        .await;
        assert_eq!(alice_chat.status(), StatusCode::CREATED);

        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn test_signaling_settings_and_call_lifecycle() {
        let (state, dir) = test_state("signaling_call");
        let h_alice = auth_headers("alice");
        let h_bob = auth_headers("bob");

        let sig_resp = signaling_settings(
            State(state.clone()),
            h_alice.clone(),
            Uri::from_static("/ocs/v2.php/apps/spreed/api/v3/signaling/settings?format=json"),
        )
        .await;
        let (st, _hdrs, sv) = resp_json(sig_resp).await;
        assert_eq!(st, StatusCode::OK);
        let sdata = &sv["ocs"]["data"];
        assert_eq!(sdata["signalingMode"], "external");
        assert!(sdata["server"].as_str().unwrap().ends_with("/standalone-signaling"));
        assert!(!sdata["ticket"].as_str().unwrap().is_empty());

        let resp = room_create(
            State(state.clone()),
            h_alice.clone(),
            Uri::from_static("/ocs/v2.php/apps/spreed/api/v4/room?format=json"),
            Bytes::from(r#"{"roomType":1,"invite":"bob"}"#),
        )
        .await;
        let (_st, _hdrs, rv) = resp_json(resp).await;
        let tok = rv["ocs"]["data"]["token"].as_str().unwrap().to_string();
        assert_eq!(rv["ocs"]["data"]["canStartCall"], true);

        // Alice joins call
        let join_resp = call_join(
            State(state.clone()),
            h_alice.clone(),
            format!("/ocs/v2.php/apps/spreed/api/v4/call/{tok}?format=json").parse().unwrap(),
            Path(("v4".into(), tok.clone())),
            Bytes::from(r#"{"flags":3,"silent":true}"#),
        )
        .await;
        let (jst, _hdrs, jv) = resp_json(join_resp).await;
        assert_eq!(jst, StatusCode::OK);
        assert_eq!(jv["ocs"]["data"]["hasCall"], true);
        assert_eq!(jv["ocs"]["data"]["callFlag"], 3);

        // Bob queries peers in call
        let peers_resp = call_get_peers(
            State(state.clone()),
            h_bob,
            format!("/ocs/v2.php/apps/spreed/api/v4/call/{tok}?format=json").parse().unwrap(),
            Path(("v4".into(), tok.clone())),
        )
        .await;
        let (pst, _hdrs, pv) = resp_json(peers_resp).await;
        assert_eq!(pst, StatusCode::OK);
        let peers = pv["ocs"]["data"].as_array().unwrap();
        assert_eq!(peers.len(), 1);
        assert_eq!(peers[0]["actorId"], "alice");
        assert_eq!(peers[0]["inCall"], 3);

        // Alice leaves call
        let leave_resp = call_leave(
            State(state.clone()),
            h_alice.clone(),
            format!("/ocs/v2.php/apps/spreed/api/v4/call/{tok}?format=json").parse().unwrap(),
            Path(("v4".into(), tok.clone())),
        )
        .await;
        assert_eq!(leave_resp.status(), StatusCode::OK);

        let peers_after = call_get_peers(
            State(state.clone()),
            h_alice,
            format!("/ocs/v2.php/apps/spreed/api/v4/call/{tok}?format=json").parse().unwrap(),
            Path(("v4".into(), tok)),
        )
        .await;
        let (_st2, _hdrs2, pv2) = resp_json(peers_after).await;
        assert_eq!(pv2["ocs"]["data"].as_array().unwrap().len(), 0);

        let _ = std::fs::remove_dir_all(dir);
    }
}
