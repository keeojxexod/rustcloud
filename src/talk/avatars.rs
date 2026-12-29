use super::*;

pub async fn federation_invitations_empty(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
) -> Response {
    if check_basic_auth(&headers, &state).is_none() {
        return unauthorized();
    }
    ocs_response(json!([]), &headers, &uri)
}


pub async fn files_templates_empty(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
) -> Response {
    if check_basic_auth(&headers, &state).is_none() {
        return unauthorized();
    }
    ocs_response(json!([]), &headers, &uri)
}


pub async fn room_avatar_upload(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
    Path((_ver, token)): Path<(String, String)>,
    mut multipart: axum::extract::Multipart,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    let mut file_bytes: Option<Vec<u8>> = None;
    while let Ok(Some(field)) = multipart.next_field().await {
        if field.name() == Some("file") || file_bytes.is_none() {
            if let Ok(b) = field.bytes().await {
                if !b.is_empty() {
                    file_bytes = Some(b.to_vec());
                }
            }
        }
    }
    let Some(bytes) = file_bytes else {
        return ocs_error("No file uploaded", StatusCode::BAD_REQUEST, &headers, &uri);
    };
    let dir = state.data_dir.join("talk_avatars");
    let _ = std::fs::create_dir_all(&dir);
    if let Err(e) = std::fs::write(dir.join(format!("{token}.bin")), &bytes) {
        return ocs_error(&e.to_string(), StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri);
    }
    let ver = now_ts().to_string();
    let res = with_db(&state, |conn| {
        let Some((rid, _, _)) = find_room_for_user(conn, &token, &user)? else {
            return Ok(None);
        };
        conn.execute(
            "UPDATE talk_rooms SET avatar_version = ?1 WHERE id = ?2",
            params![ver, rid],
        )?;
        build_room_json(conn, rid, &user, true, "0")
    });
    match res {
        Ok(Some(data)) => ocs_response(data, &headers, &uri),
        Ok(None) => ocs_error("Room not found", StatusCode::NOT_FOUND, &headers, &uri),
        Err(e) => ocs_error(&e, StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
    }
}


pub async fn room_avatar_delete(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
    Path((_ver, token)): Path<(String, String)>,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    let _ = std::fs::remove_file(state.data_dir.join("talk_avatars").join(format!("{token}.bin")));
    let res = with_db(&state, |conn| {
        let Some((rid, _, _)) = find_room_for_user(conn, &token, &user)? else {
            return Ok(None);
        };
        conn.execute("UPDATE talk_rooms SET avatar_version = '' WHERE id = ?1", params![rid])?;
        build_room_json(conn, rid, &user, true, "0")
    });
    match res {
        Ok(Some(data)) => ocs_response(data, &headers, &uri),
        Ok(None) => ocs_error("Room not found", StatusCode::NOT_FOUND, &headers, &uri),
        Err(e) => ocs_error(&e, StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
    }
}


pub async fn references_resolve_ok(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
) -> Response {
    if check_basic_auth(&headers, &state).is_none() {
        return unauthorized();
    }
    ocs_response(json!({}), &headers, &uri)
}


pub async fn profile_ok(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
    Path(uid): Path<String>,
) -> Response {
    if check_basic_auth(&headers, &state).is_none() {
        return unauthorized();
    }
    ocs_response(json!({ "userId": uid, "displayName": uid }), &headers, &uri)
}


pub async fn filetype_link_svg() -> Response {
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32" viewBox="0 0 24 24" fill="none" stroke="#0082c9" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M10 13a5 5 0 0 0 7.54.54l3-3a5 5 0 0 0-7.07-7.07l-1.72 1.71"/><path d="M14 11a5 5 0 0 0-7.54-.54l-3 3a5 5 0 0 0 7.07 7.07l1.71-1.71"/></svg>"##;
    (StatusCode::OK, [("Content-Type", "image/svg+xml; charset=utf-8")], svg).into_response()
}


pub async fn room_avatar_emoji(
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
    let emoji = val_str(&params_val, "emoji").unwrap_or_else(|| "💬".to_string());
    let raw_color = val_str(&params_val, "color").unwrap_or_else(|| "0082c9".to_string());
    let hex = raw_color.trim().trim_start_matches('#');
    let safe_color = if (hex.len() == 6 || hex.len() == 8) && hex.chars().all(|c| c.is_ascii_hexdigit()) {
        format!("#{hex}")
    } else {
        "#0082c9".to_string()
    };
    let svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="128" height="128" viewBox="0 0 128 128"><rect width="128" height="128" rx="64" fill="{}"/><text x="64" y="82" font-size="56" text-anchor="middle">{}</text></svg>"##,
        safe_color, emoji
    );
    let dir = state.data_dir.join("talk_avatars");
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(dir.join(format!("{token}.bin")), svg.as_bytes());
    let ver = now_ts().to_string();
    let res = with_db(&state, |conn| {
        let Some((rid, _, _)) = find_room_for_user(conn, &token, &user)? else {
            return Ok(None);
        };
        conn.execute(
            "UPDATE talk_rooms SET avatar_version = ?1 WHERE id = ?2",
            params![ver, rid],
        )?;
        build_room_json(conn, rid, &user, true, "0")
    });
    match res {
        Ok(Some(data)) => ocs_response(data, &headers, &uri),
        Ok(None) => ocs_error("Room not found", StatusCode::NOT_FOUND, &headers, &uri),
        Err(e) => ocs_error(&e, StatusCode::INTERNAL_SERVER_ERROR, &headers, &uri),
    }
}


pub async fn room_avatar(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
    Path((_ver, token)): Path<(String, String)>,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    let mut is_note_to_self = false;
    let target = with_db(&state, |conn| {
        let Some((rid, rtype, _)) = find_room_for_user(conn, &token, &user)? else {
            return Ok(user.clone());
        };
        if rtype == ROOM_TYPE_NOTE_TO_SELF {
            is_note_to_self = true;
            return Ok("note-to-self".to_string());
        }
        if rtype == ROOM_TYPE_ONE_TO_ONE {
            let other: Option<String> = conn
                .query_row(
                    "SELECT user_id FROM talk_participants WHERE room_id = ?1 AND user_id != ?2 LIMIT 1",
                    params![rid, user],
                    |r| r.get(0),
                )
                .optional()?;
            if let Some(o) = other {
                return Ok(o);
            }
        }
        Ok(token.clone())
    })
    .unwrap_or_else(|_| user.clone());

    let avatar_path = state.data_dir.join("talk_avatars").join(format!("{}.bin", token));
    if let Ok(bytes) = std::fs::read(&avatar_path) {
        let ct = if bytes.starts_with(b"<svg") {
            "image/svg+xml; charset=utf-8"
        } else if bytes.starts_with(&[0x89, 0x50, 0x4E, 0x47]) {
            "image/png"
        } else if bytes.starts_with(&[0xFF, 0xD8]) {
            "image/jpeg"
        } else if bytes.starts_with(b"RIFF") {
            "image/webp"
        } else {
            "application/octet-stream"
        };
        return (StatusCode::OK, [("Content-Type", ct)], bytes).into_response();
    }

    if is_note_to_self {
        let is_dark = uri.path().ends_with("/dark");
        let svg = if is_dark {
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="128" height="128" viewBox="0 0 128 128"><circle cx="64" cy="64" r="62" fill="#1e293b" stroke="#38bdf8" stroke-width="3"/><path d="M44 34h40a6 6 0 0 1 6 6v56l-26-16-26 16V40a6 6 0 0 1 6-6z" fill="none" stroke="#e2e8f0" stroke-width="6" stroke-linecap="round" stroke-linejoin="round"/></svg>"##
        } else {
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="128" height="128" viewBox="0 0 128 128"><circle cx="64" cy="64" r="62" fill="#0082c9"/><path d="M44 34h40a6 6 0 0 1 6 6v56l-26-16-26 16V40a6 6 0 0 1 6-6z" fill="none" stroke="#ffffff" stroke-width="6" stroke-linecap="round" stroke-linejoin="round"/></svg>"##
        };
        return (StatusCode::OK, [("Content-Type", "image/svg+xml; charset=utf-8")], svg).into_response();
    }

    let mut img = image::RgbaImage::new(128, 128);
    let mut hash: u32 = 2166136261;
    for b in target.as_bytes() {
        hash = hash.wrapping_mul(16777619) ^ (*b as u32);
    }
    let palette: [(u8, u8, u8); 6] = [
        (0, 130, 201),
        (29, 138, 92),
        (124, 58, 237),
        (217, 119, 6),
        (220, 38, 38),
        (13, 148, 136),
    ];
    let (r, g, b) = palette[(hash as usize) % palette.len()];
    for y in 0..128i32 {
        for x in 0..128i32 {
            let dx = x - 64;
            let dy = y - 64;
            if dx * dx + dy * dy <= 62 * 62 {
                // Draw a clean white person/group silhouette inside the colored circle
                let in_head = (x - 64) * (x - 64) + (y - 46) * (y - 46) <= 15 * 15;
                let bx = x - 64;
                let by = y - 92;
                let in_body = by <= 0 && (bx * bx) * 196 + (by * by) * 676 <= 26 * 26 * 14 * 14 && y >= 68;
                let is_fg = in_head || in_body;
                if is_fg {
                    img.put_pixel(x as u32, y as u32, image::Rgba([255, 255, 255, 255]));
                } else {
                    img.put_pixel(x as u32, y as u32, image::Rgba([r, g, b, 255]));
                }
            } else {
                img.put_pixel(x as u32, y as u32, image::Rgba([0, 0, 0, 0]));
            }
        }
    }
    let mut png_bytes = Vec::new();
    let _ = image::DynamicImage::ImageRgba8(img).write_to(
        &mut std::io::Cursor::new(&mut png_bytes),
        image::ImageFormat::Png,
    );
    (StatusCode::OK, [("Content-Type", "image/png")], png_bytes).into_response()
}


#[derive(Deserialize)]
pub struct AutocompleteQuery {
    #[serde(default)]
    pub search: String,
    #[serde(default = "default_ac_limit")]
    pub limit: usize,
}


fn default_ac_limit() -> usize {
    50
}


pub async fn core_autocomplete(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
    Query(q): Query<AutocompleteQuery>,
) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    let needle = q.search.trim().to_ascii_lowercase();
    let mut all_users: std::collections::BTreeSet<String> =
        state.users.keys().cloned().collect();
    if let Ok(conn) = state.db.lock() {
        if let Ok(mut stmt) = conn.prepare("SELECT username FROM users") {
            if let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(0)) {
                for u in rows.filter_map(Result::ok) {
                    all_users.insert(u);
                }
            }
        }
    }
    let mut items = Vec::new();
    for u in all_users {
        if u == user {
            continue;
        }
        if !needle.is_empty() && !u.to_ascii_lowercase().contains(&needle) {
            continue;
        }
        items.push(json!({
            "id": u,
            "label": u,
            "icon": "",
            "source": "users",
            "status": {
                "status": "online",
                "message": null,
                "icon": null,
                "clearAt": null
            },
            "subline": "",
            "shareWithDisplayNameUnique": u
        }));
        if items.len() >= q.limit.clamp(1, 100) {
            break;
        }
    }
    ocs_response(Value::Array(items), &headers, &uri)
}



