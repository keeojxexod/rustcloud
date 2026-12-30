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
    ocs_response(
        json!({
            "userId": uid,
            "displayname": uid,
            "displayName": uid,
            "email": format!("{uid}@fake.local"),
            "biography": "",
            "headline": "",
            "organisation": "",
            "pronouns": "",
            "role": "",
            "website": "",
            "address": "",
            "timezone": "Europe/Moscow",
            "timezoneOffset": 10800,
            "isUserAvatarVisible": true,
            "actions": []
        }),
        &headers,
        &uri,
    )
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
    let mut is_group_room = false;
    let target = with_db(&state, |conn| {
        if let Some((rid, rtype, _)) = find_room_for_user(conn, &token, &user)? {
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
            } else {
                is_group_room = true;
            }
            return Ok(token.clone());
        }
        let is_pub: Option<i64> = conn
            .query_row(
                "SELECT room_type FROM talk_rooms WHERE token = ?1 AND (room_type = ?2 OR listable > 0)",
                params![token, ROOM_TYPE_PUBLIC],
                |r| r.get(0),
            )
            .optional()?;
        if is_pub.is_some() {
            is_group_room = true;
            return Ok(token.clone());
        }
        Ok(user.clone())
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
        let wants_svg = headers
            .get(axum::http::header::ACCEPT)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|s| s.contains("image/svg+xml"));
        if wants_svg {
            let svg = if is_dark {
                r##"<svg xmlns="http://www.w3.org/2000/svg" width="128" height="128" viewBox="0 0 128 128"><circle cx="64" cy="64" r="62" fill="#1e293b" stroke="#38bdf8" stroke-width="3"/><path d="M44 34h40a6 6 0 0 1 6 6v56l-26-16-26 16V40a6 6 0 0 1 6-6z" fill="none" stroke="#e2e8f0" stroke-width="6" stroke-linecap="round" stroke-linejoin="round"/></svg>"##
            } else {
                r##"<svg xmlns="http://www.w3.org/2000/svg" width="128" height="128" viewBox="0 0 128 128"><circle cx="64" cy="64" r="62" fill="#0082c9"/><path d="M44 34h40a6 6 0 0 1 6 6v56l-26-16-26 16V40a6 6 0 0 1 6-6z" fill="none" stroke="#ffffff" stroke-width="6" stroke-linecap="round" stroke-linejoin="round"/></svg>"##
            };
            return (StatusCode::OK, [("Content-Type", "image/svg+xml; charset=utf-8")], svg).into_response();
        }
        let mut img = image::RgbaImage::new(512, 512);
        let bg = if is_dark { [30u8, 41, 59] } else { [0u8, 130, 201] };
        let fg = if is_dark { [226u8, 232, 240] } else { [255u8, 255, 255] };
        for y in 0..512i32 {
            for x in 0..512i32 {
                let mut bg_hits = 0u32;
                let mut fg_hits = 0u32;
                for sy in 0..4 {
                    for sx in 0..4 {
                        let px = x as f32 + (sx as f32 + 0.5) * 0.25;
                        let py = y as f32 + (sy as f32 + 0.5) * 0.25;
                        let dx = px - 256.0;
                        let dy = py - 256.0;
                        if dx * dx + dy * dy <= 248.0 * 248.0 {
                            bg_hits += 1;
                            let notch_y = 384.0 - (88.0 - (px - 256.0).abs()).max(0.0);
                            let in_outer = (168.0..=344.0).contains(&px) && (128.0..=384.0).contains(&py) && py <= notch_y;
                            let in_inner = (196.0..=316.0).contains(&px) && (156.0..=notch_y - 28.0).contains(&py);
                            if in_outer && !in_inner {
                                fg_hits += 1;
                            }
                        }
                    }
                }
                let px_out = if bg_hits == 0 {
                    image::Rgba([0, 0, 0, 0])
                } else {
                    let t = fg_hits as f32 / bg_hits as f32;
                    let a = ((bg_hits as f32 / 16.0) * 255.0).round() as u8;
                    let r = (bg[0] as f32 * (1.0 - t) + fg[0] as f32 * t).round() as u8;
                    let g = (bg[1] as f32 * (1.0 - t) + fg[1] as f32 * t).round() as u8;
                    let b = (bg[2] as f32 * (1.0 - t) + fg[2] as f32 * t).round() as u8;
                    image::Rgba([r, g, b, a])
                };
                img.put_pixel(x as u32, y as u32, px_out);
            }
        }
        let mut png_bytes = Vec::new();
        let _ = image::DynamicImage::ImageRgba8(img).write_to(
            &mut std::io::Cursor::new(&mut png_bytes),
            image::ImageFormat::Png,
        );
        return (StatusCode::OK, [("Content-Type", "image/png")], png_bytes).into_response();
    }

    let mut img = image::RgbaImage::new(512, 512);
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
    let (cr, cg, cb) = palette[(hash as usize) % palette.len()];
    for y in 0..512i32 {
        for x in 0..512i32 {
            let mut bg_hits = 0u32;
            let mut fg_hits = 0u32;
            for sy in 0..4 {
                for sx in 0..4 {
                    let px = x as f32 + (sx as f32 + 0.5) * 0.25;
                    let py = y as f32 + (sy as f32 + 0.5) * 0.25;
                    let dx = px - 256.0;
                    let dy = py - 256.0;
                    if dx * dx + dy * dy <= 248.0 * 248.0 {
                        bg_hits += 1;
                        let is_fg = if is_group_room {
                            // Crisp outline-style two-person group icon matching Note to self style
                            let d1 = ((px - 208.0).powi(2) + (py - 196.0).powi(2)).sqrt();
                            let h1_ring = (29.0..=47.0).contains(&d1);
                            let s1_d = (((px - 208.0) / 86.0).powi(2) + ((py - 344.0) / 72.0).powi(2)).sqrt();
                            let s1_ring = py >= 262.0 && py <= 350.0 && (0.78..=1.0).contains(&s1_d);
                            let mask1 = d1 <= 58.0 || (py >= 252.0 && py <= 358.0 && s1_d <= 1.14);

                            let d2 = ((px - 320.0).powi(2) + (py - 210.0).powi(2)).sqrt();
                            let h2_ring = (22.0..=38.0).contains(&d2);
                            let s2_d = (((px - 320.0) / 68.0).powi(2) + ((py - 342.0) / 58.0).powi(2)).sqrt();
                            let s2_ring = py >= 274.0 && py <= 348.0 && (0.75..=1.0).contains(&s2_d);
                            (h1_ring || s1_ring) || (!mask1 && (h2_ring || s2_ring))
                        } else {
                            let d = ((px - 256.0).powi(2) + (py - 196.0).powi(2)).sqrt();
                            let h_ring = (32.0..=52.0).contains(&d);
                            let s_d = (((px - 256.0) / 96.0).powi(2) + ((py - 356.0) / 80.0).powi(2)).sqrt();
                            let s_ring = py >= 268.0 && py <= 362.0 && (0.78..=1.0).contains(&s_d);
                            h_ring || s_ring
                        };
                        if is_fg {
                            fg_hits += 1;
                        }
                    }
                }
            }
            let px_out = if bg_hits == 0 {
                image::Rgba([0, 0, 0, 0])
            } else {
                let t = fg_hits as f32 / bg_hits as f32;
                let a = ((bg_hits as f32 / 16.0) * 255.0).round() as u8;
                let r = (cr as f32 * (1.0 - t) + 255.0 * t).round() as u8;
                let g = (cg as f32 * (1.0 - t) + 255.0 * t).round() as u8;
                let b = (cb as f32 * (1.0 - t) + 255.0 * t).round() as u8;
                image::Rgba([r, g, b, a])
            };
            img.put_pixel(x as u32, y as u32, px_out);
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



