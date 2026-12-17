//! WebDAV: /remote.php/dav/files/...
use std::fs;
use std::path::{Path, PathBuf};

use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};

pub mod uploads;

use crate::state::AppState;
use crate::util::*;
use crate::auth::*;
use crate::index::*;
pub(crate) const DAV_BASE: &str = "/remote.php/dav/files";

/// HEAD/GET /remote.php/dav — проба доступности DAV от Android-клиента.
pub(crate) async fn dav_root() -> Response {
    // OPTIONS доступен и без авторизации — Android-клиент так проверяет DAV.
    (
        StatusCode::OK,
        [
            ("DAV", "1, 3, extended-mkcol, access-control, nc-paginate, 2"),
            ("Allow", "OPTIONS, GET, HEAD, DELETE, PROPFIND, PUT, PROPPATCH, COPY, MOVE, REPORT, SEARCH, LOCK, UNLOCK"),
            ("MS-Author-Via", "DAV"),
            ("DASL", "<DAV:basicsearch>"),
        ],
    ).into_response()
}

/// SEARCH/REPORT на /remote.php/dav (без пользователя в пути) — так клиент
/// запрашивает избранное (DASL basicsearch по oc:favorite).
pub(crate) async fn dav_favorites_root(
    State(state): State<AppState>,
    method: Method,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if method == Method::OPTIONS {
        return dav_root().await;
    }
    let user = match check_basic_auth(&headers, &state) {
        Some(u) => u,
        None => return unauthorized(),
    };
    let m = method.as_str();
    if (m == "SEARCH" || m == "REPORT") && String::from_utf8_lossy(&body).contains("favorite") {
        let prefix = path_str(&state.user_root(&user));
        let favs: Vec<std::path::PathBuf> = {
            let conn = state.db.lock().unwrap();
            let mut stmt = match conn.prepare("SELECT path FROM favorites WHERE path LIKE ?1 || '%'") {
                Ok(s) => s,
                Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
            };
            stmt.query_map([prefix], |r| r.get::<_, String>(0))
                .ok()
                .map(|rows| rows.filter_map(|r| r.ok()).map(std::path::PathBuf::from).collect())
                .unwrap_or_default()
        };
        let entries: Vec<std::path::PathBuf> = favs.into_iter().filter(|p| p.exists()).collect();
        return entries_multistatus(&state, &user, &entries);
    }
    StatusCode::METHOD_NOT_ALLOWED.into_response()
}

/// Проверка HTTP Basic; возвращает логин или None.

pub(crate) fn path_of(uri: &Uri) -> String {
    url_decode_path(uri.path())
}

/// Путь внутри хранилища: None при выходе за его пределы (path traversal).

pub(crate) fn resolve_safe(_state: &AppState, base: &Path, parts: &[&str]) -> Option<PathBuf> {
    let mut target = base.to_path_buf();
    for p in parts {
        if *p == ".." || p.contains('\\') || p.contains(':') {
            return None;
        }
        target.push(p);
    }
    // Проверка выхода за пределы хранилища: канонизируем ближайший существующий
    // предок и добавляем к нему несуществующий хвост.
    let root_canon = base.canonicalize().unwrap_or_else(|_| base.to_path_buf());
    let mut existing = target.clone();
    let mut tail: Vec<PathBuf> = Vec::new();
    while !existing.exists() {
        match (existing.parent(), existing.file_name()) {
            (Some(p), Some(name)) => {
                tail.push(name.into());
                existing = p.to_path_buf();
            }
            _ => return None,
        }
    }
    let canon = match existing.canonicalize() {
        Ok(c) => c,
        Err(_) => return None,
    };
    if !canon.starts_with(&root_canon) {
        return None;
    }
    // Хвост лексически безопасен: ".." и ':' отсечены выше.
    Some(target)
}

/// Разбирает /remote.php/dav/files/<user>/<sub>/... -> (user, Path).

/// Возвращает Err(()) на path traversal, None если путь не DAV.

pub(crate) fn dav_user_and_path(state: &AppState, uri: &Uri) -> Result<Option<(String, PathBuf)>, ()> {
    let rest = path_of(uri);
    let rel = match rest.strip_prefix(DAV_BASE) {
        Some(r) if r.starts_with('/') => &r[1..],
        _ => return Ok(None),
    };
    let (user, sub) = rel.split_once('/').unwrap_or((rel, ""));
    let user = user.trim();
    if user.is_empty() {
        return Ok(None);
    }
    let sub_parts: Vec<&str> = sub.split('/').filter(|s| !s.is_empty()).collect();
    match resolve_safe(state, &state.user_root(user), &sub_parts) {
        Some(p) => Ok(Some((user.to_string(), p))),
        None => Err(()),
    }
}

/// href для d:response: полный путь от корня сервера

/// ("/remote.php/dav/files/demo", "/remote.php/dav/files/demo/sub", ...).

/// Клиент (networkjobs.cpp:233) требует, чтобы href начинался с пути запроса.

pub(crate) fn dav_href(state: &AppState, user: &str, target: &Path) -> String {
    let rel = target
        .strip_prefix(state.user_root(user))
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_default();
    // href обязан быть percent-кодированным: пробелы/скобки/кириллица в
    // необработанном виде делают URL невалидным, клиент отбрасывает запись.
    let encoded = encode_href(&rel);
    if rel.is_empty() {
        format!("{DAV_BASE}/{user}/")
    } else if target.is_dir() {
        format!("{DAV_BASE}/{user}/{encoded}/")
    } else {
        format!("{DAV_BASE}/{user}/{encoded}")
    }
}

/// Percent-кодирование пути для d:href: слэши сохраняются, всё остальное

/// вне unreserved-набора кодируется (включая кириллицу — как у настоящего сервера).

pub(crate) fn propfind_response(state: &AppState, user: &str, target: &Path, depth: &str) -> Response {
    if !target.exists() {
        return StatusCode::NOT_FOUND.into_response();
    }

    let mut entries = vec![target.to_path_buf()];
    if target.is_dir() && (depth == "1" || depth == "infinity") {
        let mut children: Vec<PathBuf> = match fs::read_dir(target) {
            Ok(rd) => rd
                .filter_map(|e| e.ok())
                .map(|e| e.path())
                // Системные скрытые папки (.rc-*) не видны в листинге.
                .filter(|p| !crate::trash::is_hidden(p))
                .collect(),
            Err(_) => vec![],
        };
        // Папки-первыми, затем по имени без учёта регистра.
        children.sort_by_key(|p| {
            let is_dir = !p.is_dir();
            let name = p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
            (is_dir, name)
        });
        entries.extend(children);
    }

    entries_multistatus(state, user, &entries)
}
pub(crate) fn xml_error_multistatus(href: &str) -> Response {
    let body = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\
         <d:multistatus xmlns:d=\"DAV:\"><d:response><d:href>{href}</d:href>\
         <d:propstat><d:prop/><d:status>HTTP/1.1 200 OK</d:status></d:propstat>\
         </d:response></d:multistatus>"
    );
    let mut resp = (StatusCode::MULTI_STATUS, body).into_response();
    resp.headers_mut().insert("Content-Type", HeaderValue::from_static("application/xml; charset=utf-8"));
    resp
}

// ---------------------------------------------------------------- WebDAV-хендлер

/// Продлить etag-цепочку предков (maxmtime в dirs, мс) — чтобы клиенты с
/// depth-0-опросом увидели изменение (создание/удаление/переименование папки).
fn bump_dir_tree(state: &AppState, path: &Path) {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    let conn = state.db.lock().unwrap();
    crate::index::adjust_dirs(&conn, &state.root_of(path), path, 0, 0, now);
}

pub(crate) async fn dav_handler(
    State(state): State<AppState>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let user = match check_basic_auth(&headers, &state) {
        Some(u) => u,
        None => return unauthorized(),
    };
    // Алиас /remote.php/webdav/<path> == /remote.php/dav/files/<user>/<path>.
    let path = path_of(&uri);
    let uri = if let Some(rest) = path.strip_prefix("/remote.php/webdav") {
        // /remote.php/webdav/... — корень пользователя. Но клиенты вроде Yaga
        // строят полный dav-путь (/webdav/files/<user>/dir) — не задваиваем.
        let new_path = if rest.starts_with("/files/") {
            format!("/remote.php/dav{rest}")
        } else {
            format!("/remote.php/dav/files/{user}{rest}")
        };
        Uri::builder().path_and_query(new_path).build().unwrap_or(uri)
    } else {
        uri
    };
    let (path_user, target) = match dav_user_and_path(&state, &uri) {
        Ok(Some(ut)) => ut,
        Ok(None) => return StatusCode::BAD_REQUEST.into_response(),
        Err(()) => return StatusCode::BAD_REQUEST.into_response(),
    };
    // Изоляция пользователей: путь /files/<user>/... разрешён только самому
    // user. Чужой корень — 404, как у настоящего Nextcloud (не раскрываем).
    if path_user != user {
        return StatusCode::NOT_FOUND.into_response();
    }
    let user = path_user;

    let m = method.as_str();

    if m == "OPTIONS" {
        let mut resp = StatusCode::OK.into_response();
        // Как у настоящего сервера: клиент (Android «Избранное») проверяет
        // поддержку REPORT по этому заголовку и без неё обрывает запрос.
        resp.headers_mut().insert(
            "DAV",
            HeaderValue::from_static(
                "1, 3, extended-mkcol, access-control, nc-paginate, 2",
            ),
        );
        resp.headers_mut().insert(
            "Allow",
            HeaderValue::from_static(
                "OPTIONS, GET, HEAD, DELETE, PROPFIND, PUT, PROPPATCH, COPY, MOVE, REPORT, SEARCH, LOCK, UNLOCK",
            ),
        );
        resp.headers_mut().insert("MS-Author-Via", HeaderValue::from_static("DAV"));
        resp.headers_mut().insert("DASL", HeaderValue::from_static("<DAV:basicsearch>"));
        return resp;
    }

    if m == "REPORT" || m == "SEARCH" {
        // oc:filter-files с правилом favorite — выборка избранных (экран "Избранное" Android).
        // SEARCH (DASL basicsearch) — тот же список: клиент использует его для избранного.
        let b = String::from_utf8_lossy(&body);
        let is_favorites = b.contains("filter-files") && b.contains("favorite")
            || m == "SEARCH" && b.contains("favorite");
        if is_favorites {
            let prefix = path_str(&target);
            let favs: Vec<PathBuf> = {
                let conn = state.db.lock().unwrap();
                let mut stmt = match conn.prepare("SELECT path FROM favorites WHERE path LIKE ?1 || '%'") {
                    Ok(s) => s,
                    Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
                };
                stmt.query_map([prefix], |r| r.get::<_, String>(0))
                    .ok()
                    .map(|rows| rows.filter_map(|r| r.ok()).map(PathBuf::from).collect())
                    .unwrap_or_default()
            };
            let entries: Vec<PathBuf> = favs.into_iter().filter(|p| p.exists()).collect();
            return entries_multistatus(&state, &user, &entries);
        }
        return StatusCode::BAD_REQUEST.into_response();
    }

    if m == "PROPFIND" {
        let depth = headers.get("Depth").and_then(|v| v.to_str().ok()).unwrap_or("0");
        return propfind_response(&state, &user, &target, depth);
    }

    if m == "GET" || m == "HEAD" {
        // HEAD на существующую папку: Android-клиент так проверяет её наличие.
        if m == "HEAD" && target.is_dir() {
            let mut resp = StatusCode::OK.into_response();
            let h = resp.headers_mut();
            let fetag = folder_etag(&state, &target);
            h.insert("ETag", fetag.parse().unwrap());
            h.insert("OC-ETag", fetag.parse().unwrap());
            h.insert("Content-Length", HeaderValue::from_static("0"));
            h.insert("Last-Modified", http_date(&target).parse().unwrap());
            return resp;
        }
        if !target.is_file() {
            return StatusCode::NOT_FOUND.into_response();
        }
        let meta = match fs::metadata(&target) {
            Ok(md) => md,
            Err(_) => return StatusCode::NOT_FOUND.into_response(),
        };
        let etag = etag_of(&target);
        let name = target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let total = meta.len();
        // Range: bytes=a-b / a- / -N (только один диапазон, как делает клиент).
        let range = headers
            .get("Range")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| parse_range(v, total));
        if m == "HEAD" {
            let mut resp = StatusCode::OK.into_response();
            let h = resp.headers_mut();
            h.insert("ETag", etag.parse().unwrap());
            h.insert("OC-ETag", etag.parse().unwrap());
            h.insert("Accept-Ranges", HeaderValue::from_static("bytes"));
            h.insert("Content-Length", meta.len().to_string().parse().unwrap());
            h.insert("Last-Modified", http_date(&target).parse().unwrap());
            return resp;
        }
        let read_result = (|| -> std::io::Result<(u64, u64, Vec<u8>)> {
            use std::io::{Read, Seek, SeekFrom};
            let mut f = fs::File::open(&target)?;
            if total == 0 {
                return Ok((0, 0, Vec::new()));
            }
            let (start, end) = range.unwrap_or((0, total - 1));
            f.seek(SeekFrom::Start(start))?;
            let len = end - start + 1;
            let mut buf = vec![0u8; len as usize];
            f.read_exact(&mut buf)?;
            Ok((start, end, buf))
        })();
        match read_result {
            Ok((start, end, data)) => {
                let status = if range.is_some() { StatusCode::PARTIAL_CONTENT } else { StatusCode::OK };
                let mut resp = (status, data).into_response();
                let h = resp.headers_mut();
                h.insert("Content-Type", guess_mime(&name).parse().unwrap());
                h.insert("ETag", etag.parse().unwrap());
                h.insert("OC-ETag", etag.parse().unwrap());
                h.insert("Accept-Ranges", HeaderValue::from_static("bytes"));
                if range.is_some() {
                    h.insert(
                        "Content-Range",
                        format!("bytes {start}-{end}/{total}").parse().unwrap(),
                    );
                }
                resp
            }
            Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
        }
    } else if m == "PUT" {
        // Как в Python-эталоне: недостающие родители создаются, 409 только
        // если на месте родителя лежит файл.
        if let Some(parent) = target.parent() {
            if parent.exists() && !parent.is_dir() {
                return StatusCode::CONFLICT.into_response();
            }
        }
        if target.is_dir() {
            return StatusCode::CONFLICT.into_response();
        }
        let _ = fs::create_dir_all(target.parent().unwrap_or(Path::new(".")));
        // If-Match: проверка конфликта ДО записи — клиент шлёт etag существующего
        // файла (propagateupload.cpp:823). Несовпадение -> 412.
        let existed_before = target.exists();
        if existed_before {
            // Перезапись: сохраняем прежнее содержимое как версию.
            crate::versions::save(&state, &user, &target);
        }
        if let Some(v) = headers.get("If-Match").and_then(|v| v.to_str().ok()) {
            match fs::metadata(&target) {
                Ok(_) if etag_of(&target) == v => {}
                _ => return StatusCode::PRECONDITION_FAILED.into_response(),
            }
        }
        match fs::write(&target, &body) {
            Ok(_) => {
                // Синхронно обновляем индекс: клиент сразу после PUT просит
                // превью по fileId, и оно не должно 404-ить из-за задержки watcher'а.
                update_file(&state, &target);
                crate::web::warm_preview(&state, &target);
                let md_existed = existed_before;
                // X-OC-MTime: клиент просит сохранить время модификации.
                let mut mtime_accepted = false;
                if let Some(v) = headers.get("X-OC-MTime").and_then(|v| v.to_str().ok()) {
                    if let Ok(secs) = v.parse::<u64>() {
                        if set_mtime(&target, secs).is_ok() {
                            mtime_accepted = true;
                        }
                    }
                }
                // Создание файла -> 201, перезапись существующего -> 204 (как у NC).
                let mut resp = if md_existed {
                    StatusCode::NO_CONTENT.into_response()
                } else {
                    StatusCode::CREATED.into_response()
                };
                let h = resp.headers_mut();
                let etag = etag_of(&target);
                h.insert("ETag", etag.parse().unwrap());
                h.insert("OC-ETag", etag.parse().unwrap());
                h.insert(
                    "OC-FileID",
                    crate::util::nc_remote_id(file_id_of(&state, &target))
                        .parse()
                        .unwrap(),
                );
                if mtime_accepted {
                    h.insert("X-OC-MTime", HeaderValue::from_static("accepted"));
                }
                // Активность: создание/изменение файла.
                crate::activity::log(
                    &state, &user,
                    if md_existed { "file_changed" } else { "file_created" },
                    if md_existed { "You changed file" } else { "You created file" },
                    &target, file_id_of(&state, &target),
                );
                resp
            }
            Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
        }
    } else if m == "MKCOL" {
        if target.exists() {
            return StatusCode::METHOD_NOT_ALLOWED.into_response();
        }
        // Родитель должен существовать (RFC 4918), Python-версия создаёт рекурсивно —
        // сохраняем поведение эталона.
        match fs::create_dir_all(&target) {
            Ok(_) => {
                // Регистрируем папку в кэше dirs: без этого первый листинг
                // делает полный рекурсивный обход поддерева (O(n) stat'ов).
                {
                    let conn = state.db.lock().unwrap();
                    // maxmtime — текущее время, иначе etag новой папки совпадает
                    // с etag'ами всех прочих пустых папок (maxmtime=0).
                    let now = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_millis() as i64)
                        .unwrap_or(0);
                    let _ = conn.execute(
                        "INSERT OR REPLACE INTO dirs(path, size, nfiles, maxmtime) VALUES (?1, 0, 0, ?2)",
                        rusqlite::params![crate::index::path_str(&target), now],
                    );
                    // Важно: продлеваем etag-цепочку предков (maxmtime), иначе
                    // клиенты с depth-0-опросом не увидят новую папку и выкинут
                    // её из списка («создал папку — пропала»).
                    // dirs.maxmtime хранится в миллисекундах (см. dir_stats).
                    crate::index::adjust_dirs(&conn, &state.root_of(&target), &target, 0, 0, now);
                }
                StatusCode::CREATED.into_response()
            }
            Err(_) => StatusCode::CONFLICT.into_response(),
        }
    } else if m == "MOVE" || m == "COPY" {
        if !target.exists() {
            return StatusCode::NOT_FOUND.into_response();
        }
        let dest_raw = headers
            .get("Destination")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        // Destination приходит абсолютным URL — берём path-часть после схемы/хоста.
        let dest_path_part = parse_destination_path(dest_raw);
        let rel = match dest_path_part.strip_prefix(DAV_BASE) {
            Some(r) if r.starts_with('/') => &r[1..],
            _ => return StatusCode::BAD_REQUEST.into_response(),
        };
        let (dest_user, dest_sub) = rel.split_once('/').unwrap_or((rel, ""));
        let dest_sub_parts: Vec<&str> = dest_sub.split('/').filter(|s| !s.is_empty()).collect();
        let dest = match resolve_safe(&state, &state.user_root(dest_user), &dest_sub_parts) {
            Some(p) => p,
            None => return StatusCode::BAD_REQUEST.into_response(),
        };
        let overwrite = headers.get("Overwrite").and_then(|v| v.to_str().ok()).unwrap_or("T");
        if dest.exists() && overwrite == "F" {
            return StatusCode::PRECONDITION_FAILED.into_response();
        }
        if m == "MOVE" {
            // При Overwrite: T (по умолчанию) существующая цель затирается.
            if dest.exists() {
                crate::versions::save(&state, &dest_user, &dest);
                let _ = remove_recursive(&dest);
            }
            if let Some(parent) = dest.parent() {
                let _ = fs::create_dir_all(parent);
            }
            match fs::rename(&target, &dest) {
                Ok(_) => {
                    favorite_move(&state, &target, &dest);
                    fileid_move(&state, &target, &dest);
                    crate::index::dirs_move(&state, &target, &dest);
                    crate::versions::move_versions(&state, &dest_user, &target, &dest);
                    bump_dir_tree(&state, &dest);
                    crate::activity::log(&state, &dest_user, "file_renamed",
                        &format!("You renamed {} to {}",
                            target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
                            dest.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()),
                        &dest, file_id_of(&state, &dest));
                    move_created_response(&state, &dest_user, &dest)
                }
                // rename через диски/симлинки может падать — fallback copy+delete.
                Err(_) => match fs_extra_copy(&target, &dest) {
                    Ok(_) => {
                        let _ = remove_recursive(&target);
                        favorite_move(&state, &target, &dest);
                        fileid_move(&state, &target, &dest);
                        crate::index::dirs_move(&state, &target, &dest);
                        crate::versions::move_versions(&state, &dest_user, &target, &dest);
                        bump_dir_tree(&state, &dest);
                        crate::activity::log(&state, &dest_user, "file_renamed",
                            &format!("You renamed {} to {}",
                                target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
                                dest.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()),
                            &dest, file_id_of(&state, &dest));
                        move_created_response(&state, &dest_user, &dest)
                    }
                    Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
                },
            }
        } else {
            match fs_extra_copy(&target, &dest) {
                Ok(_) => {
                    crate::activity::log(&state, &dest_user, "file_created", "You copied file", &dest, file_id_of(&state, &dest));
                    StatusCode::CREATED.into_response()
                }
                Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
            }
        }
    } else if m == "DELETE" {
        if !target.exists() {
            return StatusCode::NOT_FOUND.into_response();
        }
        // Файлы пользователя удаляются в корзину (files_trashbin-совместимо):
        // перенос в скрытую <root>/.trashbin с записью original-location.
        // Системные скрытые папки (.rc-*) удаляются насовсем.
        if crate::trash::is_hidden(&target) {
            match remove_recursive(&target) {
                Ok(_) => StatusCode::NO_CONTENT.into_response(),
                Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
            }
        } else {
            // Удаляемый файл тоже сохраняем как версию (как в NC) и пишем событие.
            crate::versions::save(&state, &user, &target);
            let fid = file_id_of(&state, &target);
            crate::activity::log(&state, &user, "file_deleted", "You deleted file", &target, fid);
            match crate::trash::move_to_trash(&state, &user, &target) {
                Ok(_) => {
                    bump_dir_tree(&state, &target);
                    StatusCode::NO_CONTENT.into_response()
                }
                Err(_) => match remove_recursive(&target) {
                    Ok(_) => StatusCode::NO_CONTENT.into_response(),
                    Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
                },
            }
        }
    } else if m == "PROPPATCH" {
        // Клиенты ставят избранное через <oc:favorite>1|0</oc:favorite>.
        // Прочие свойства игнорируем. В ответе эхом возвращаем установленный
        // <oc:favorite> со значением — как у настоящего сервера (иначе клиенты
        // считают свойство не установленным).
        let b = String::from_utf8_lossy(&body);
        if let Some(v) = parse_oc_favorite(&b) {
            favorite_set(&state, &target, v);
        }
        let fav = if favorite_get(&state, &target) { 1 } else { 0 };
        let href = dav_href(&state, &user, &target);
        let resp_body = format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\
             <d:multistatus xmlns:d=\"DAV:\" xmlns:oc=\"http://owncloud.org/ns\">\
             <d:response><d:href>{href}</d:href>\
             <d:propstat><d:prop><oc:favorite>{fav}</oc:favorite></d:prop>\
             <d:status>HTTP/1.1 200 OK</d:status></d:propstat>\
             </d:response></d:multistatus>"
        );
        let mut resp = (StatusCode::MULTI_STATUS, resp_body).into_response();
        resp.headers_mut().insert("Content-Type", HeaderValue::from_static("application/xml; charset=utf-8"));
        resp
    } else {
        // LOCK/UNLOCK/POST и прочее: фиктивный успех.
        StatusCode::OK.into_response()
    }
}

/// Destination может быть абсолютным URL ("http://host/remote.php/...") или path ("/remote.php/...").

/// Значение <oc:favorite>N</oc:favorite> из тела PROPPATCH (None — свойства нет).

pub(crate) fn parse_oc_favorite(body: &str) -> Option<bool> {
    let lower = body.to_lowercase();
    let tag = "oc:favorite";
    let start = lower.find(tag)?;
    let open_end = lower[start..].find('>')? + start + 1;
    let val = body[open_end..lower[open_end..].find("</")? + open_end].trim();
    let n = val.split('.').next()?.parse::<i64>().ok()?;
    Some(n != 0)
}

/// 201 на MOVE (в т.ч. на финализацию чанковой загрузки) с заголовками
/// ETag/OC-ETag/OC-FileId — как у настоящего Nextcloud: клиент по ним
/// заполняет метаданные файла у себя. Голый 201 клиенты считают неполным.
fn move_created_response(state: &AppState, user: &str, dest: &Path) -> Response {
    let _ = user;
    let mut resp = StatusCode::CREATED.into_response();
    let h = resp.headers_mut();
    let etag = etag_of(dest);
    h.insert("ETag", etag.parse().unwrap());
    h.insert("OC-ETag", etag.parse().unwrap());
    h.insert(
        "OC-FileID",
        crate::util::nc_remote_id(file_id_of(state, dest))
            .parse()
            .unwrap(),
    );
    resp
}

pub(crate) fn parse_destination_path(dest: &str) -> String {
    if let Some(idx) = dest.find("://") {
        let after_scheme = &dest[idx + 3..];
        match after_scheme.find('/') {
            Some(slash) => url_decode_path(&after_scheme[slash..]),
            None => "/".to_string(),
        }
    } else {
        url_decode_path(dest)
    }
}


#[cfg(test)]
mod tests {
    use super::parse_oc_favorite;
    #[test]
    fn favorite_parse() {
        assert_eq!(parse_oc_favorite("<oc:favorite>1</oc:favorite>"), Some(true));
        assert_eq!(parse_oc_favorite("<oc:favorite>0</oc:favorite>"), Some(false));
        assert_eq!(parse_oc_favorite(r#"<?xml version="1.0"?><d:propertyupdate xmlns:d="DAV:" xmlns:oc="http://owncloud.org/ns"><d:set><d:prop><oc:favorite>1</oc:favorite></d:prop></d:set></d:propertyupdate>"#), Some(true));
        assert_eq!(parse_oc_favorite("<d:prop><d:getlastmodified/></d:prop>"), None);
    }
}

/// Multistatus для списка путей (PROPFIND и REPORT filter-files).
pub(crate) fn entries_multistatus(state: &AppState, user: &str, entries: &[PathBuf]) -> Response {
    let t_start = std::time::Instant::now();
    let mut slow_quota = 0u128;
    let mut slow_stats = 0u128;
    let mut slow_fav = 0u128;
    let mut slow_fid = 0u128;
    let mut responses = String::new();
    // Квота считается один раз на весь ответ, а не на каждую папку.
    let mut quota_once: Option<(u64, u64)> = None;
    for entry in entries.iter() {
        let href = dav_href(state, user, entry);
        let is_dir = entry.is_dir();
        // Статистика папки (размер/файлы/mtime из кэша dirs) — один запрос
        // вместо трёх (quota + folder_etag + folder_size), как было раньше.
        let t0 = std::time::Instant::now();
        let dir_stats_val = if is_dir { Some(dir_stats_cached(state, entry)) } else { None };
        slow_stats += t0.elapsed().as_millis();
        let props = if is_dir {
            let tq = std::time::Instant::now();
            let (used, free) = quota_once.get_or_insert_with(|| quota(state, user));
            slow_quota += tq.elapsed().as_millis();
            let (dir_size_cached, dir_nfiles, dir_maxmtime) = dir_stats_val.unwrap();
            format!(
                "<d:getlastmodified>{}</d:getlastmodified>\
                 <d:resourcetype><d:collection/></d:resourcetype>\
                 <d:quota-used-bytes>{used}</d:quota-used-bytes>\
                 <d:quota-available-bytes>{free}</d:quota-available-bytes>\
                 <d:getetag>{}</d:getetag>\
                 <oc:permissions>GWDNCKR</oc:permissions>",
                http_date(entry),
                etag_from_stats(dir_size_cached, dir_nfiles, dir_maxmtime)
            )
        } else {
            let size = fs::metadata(entry).map(|m| m.len()).unwrap_or(0);
            let name = entry.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            format!(
                "<d:getlastmodified>{}</d:getlastmodified>\
                 <d:resourcetype/>\
                 <d:getcontentlength>{size}</d:getcontentlength>\
                 <d:getetag>{}</d:getetag>\
                 <d:getcontenttype>{}</d:getcontenttype>\
                 <oc:permissions>GWDNVWR</oc:permissions>",
                http_date(entry),
                etag_of(entry),
                guess_mime(&name),
            )
        };
        let props = format!(
            "{props}<oc:favorite>{}</oc:favorite>",
            { let tf = std::time::Instant::now(); let f = favorite_get(state, entry); slow_fav += tf.elapsed().as_millis(); if f { 1 } else { 0 } }
        );
        let t1 = std::time::Instant::now();
        let fid = file_id_of(state, entry);
        slow_fid += t1.elapsed().as_millis();
        // Для папок — суммарный размер содержимого (рекурсивно), как у настоящего
        // сервера: Android-клиент показывает oc:size для папок.
        let size = if is_dir { dir_stats_val.unwrap().0 } else { fs::metadata(entry).map(|m| m.len()).unwrap_or(0) };
        // Превью заявляем только для картинок — их умеет отдавать /index.php/core/preview.
        let has_preview = !is_dir
            && matches!(
                entry
                    .extension()
                    .map(|e| e.to_ascii_lowercase().to_string_lossy().into_owned())
                    .as_deref(),
                Some("jpg" | "jpeg" | "png" | "gif" | "webp" | "bmp")
            );
        let mut props = format!(
            "{props}<oc:id>{}</oc:id><oc:fileid>{fid}</oc:fileid><oc:size>{size}</oc:size>\
             <nc:is-encrypted>0</nc:is-encrypted><nc:has-preview>{}</nc:has-preview>\
             <nc:sharees/><oc:owner-id>{user}</oc:owner-id>\
             <oc:owner-display-name>{user}</oc:owner-display-name>",
            crate::util::nc_remote_id(fid),
            if has_preview { "true" } else { "false" }
        );
        // data-fingerprint: только на корнях синхронизации (первый entry — сам target).
        if entries.len() > 1 && entry == &entries[0] {
            props.push_str("<oc:data-fingerprint></oc:data-fingerprint>");
        }
        responses.push_str(&format!(
            "<d:response><d:href>{href}</d:href>\
             <d:propstat><d:prop>{props}</d:prop>\
             <d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>"
        ));
    }

    let body = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>         <d:multistatus xmlns:d=\"DAV:\" xmlns:oc=\"http://owncloud.org/ns\"          xmlns:nc=\"http://nextcloud.org/ns\" xmlns:s=\"http://sabre.io/ns\">         {responses}</d:multistatus>"
    );
    let mut resp = (StatusCode::MULTI_STATUS, body).into_response();
    resp.headers_mut().insert("Content-Type", HeaderValue::from_static("application/xml; charset=utf-8"));
    let ms = t_start.elapsed().as_millis();
    if ms > 300 {
        eprintln!(
            "propfind: медленно: {}мс (n={}): stats={}мс quota={}мс fav={}мс fid={}мс",
            ms, entries.len(), slow_stats, slow_quota, slow_fav, slow_fid
        );
    }
    resp
}

