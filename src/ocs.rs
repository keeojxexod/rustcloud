//! OCS-эндпоинты: capabilities, user, поиск, навигация.
use std::fs;
use std::path::{Path, PathBuf};

use axum::extract::State;
use axum::http::{HeaderMap, Uri};
use axum::response::{IntoResponse, Response};

use crate::state::{AppState, VERSION_STRING};
use crate::util::*;
use crate::auth::*;
use crate::index::*;
pub(crate) fn ocs_response(data: serde_json::Value, headers: &HeaderMap, uri: &Uri) -> Response {
    let meta = serde_json::json!({
        "status": "ok", "statuscode": 200, "message": "",
        "totalitems": "", "itemsperpage": ""
    });
    let body = serde_json::json!({
        "ocs": { "meta": meta, "data": data }
    });
    // Настоящий сервер по умолчанию отвечает XML; JSON — только при
    // format=json в query или Accept: json. Android для shares/sharees шлёт
    // запрос без format=json и разбирает XML.
    let accept = headers
        .get("accept")
        .and_then(|v| v.to_str().ok())
        .map(|a| a.to_lowercase())
        .unwrap_or_default();
    let wants_json = accept.contains("json")
        || uri.query().map(|q| q.contains("format=json")).unwrap_or(false);
    if wants_json {
        return axum::Json(body).into_response();
    }
    let mut xml = String::from("<?xml version=\"1.0\"?>\n<ocs>\n");
    json_to_xml("meta", &meta, 1, &mut xml);
    json_to_xml("data", &data, 1, &mut xml);
    xml.push_str("</ocs>\n");
    (
        [("content-type", "text/xml; charset=utf-8")],
        xml,
    )
        .into_response()
}

/// Рендер значения OCS в XML: объекты — вложенные теги, массивы — <element>.

pub(crate) fn json_to_xml(tag: &str, value: &serde_json::Value, indent: usize, out: &mut String) {
    let pad = "  ".repeat(indent);
    match value {
        serde_json::Value::Object(map) => {
            out.push_str(&format!("{pad}<{tag}>\n"));
            for (k, v) in map {
                json_to_xml(k, v, indent + 1, out);
            }
            out.push_str(&format!("{pad}</{tag}>\n"));
        }
        serde_json::Value::Array(items) => {
            out.push_str(&format!("{pad}<{tag}>\n"));
            for v in items {
                json_to_xml("element", v, indent + 1, out);
            }
            out.push_str(&format!("{pad}</{tag}>\n"));
        }
        serde_json::Value::Null => {
            out.push_str(&format!("{pad}<{tag}/>\n"));
        }
        serde_json::Value::String(s) => {
            out.push_str(&format!("{pad}<{tag}>{}</{tag}>\n", xml_escape(s)));
        }
        other => {
            out.push_str(&format!("{pad}<{tag}>{other}</{tag}>\n"));
        }
    }
}

pub(crate) async fn capabilities(headers: HeaderMap, uri: Uri) -> Response {
    ocs_response(serde_json::json!({
        "version": {"major": 32, "minor": 0, "micro": 0,
                    "string": VERSION_STRING, "edition": "", "extendedSupport": false},
        "capabilities": {
            "core": {
                "pollinterval": 5,
                "webdav-root": "remote.php/webdav",
                "status": {"version": VERSION_STRING, "edition": ""}
            },
            // bulkupload НЕ заявляем: клиент тогда льёт файлы обычным PUT.
            // (POST /remote.php/dav/bulk мы не реализуем.)
            "dav": {"chunking": "1.0", "trashbin": "1.0"},
            // Notes API: клиент выбирает максимальную поддерживаемую версию.
            "notes": {"api_version": ["1.3", "1.4"]},
            // undelete=true — files_trashbin включён, клиент показывает «Удалённые файлы».
            // versioning=true — files_versions включён (клиент показывает версии).
            "files": {"bigfilechunking": false, "versioning": true,
                      "undelete": true, "favorites": true},
            "activity": {"apiv2": ["filters", "filters-api", "previews", "rich-strings"]},
            "files_sharing": {
                "api_enabled": true,
                "public": {
                    "enabled": true,
                    "password": {"enforced": false, "askForOptionalPassword": false},
                    "expire_date": {"enabled": false},
                    "send_mail": false,
                    "upload": true,
                    "supports_upload_only": false,
                    "multiple_links": true
                },
                "resharing": true,
                "user": {"send_mail": false, "expire_date": {"enabled": false}},
                "group_sharing": true,
                "group": {"enabled": true, "expire_date": {"enabled": false}},
                "default_permissions": 31,
                "federation": {
                    "outgoing": false,
                    "incoming": false,
                    "expire_date": {"enabled": false},
                    "expire_date_supported": {"enabled": false}
                },
                "sharee": {"query_lookup_default": false, "always_show_unique": true}
            },
            "notifications": {"ocs-endpoints": ["list", "get", "delete"]},
            "notify_push": {
                // Схема по X-Forwarded-Proto (за reverse-proxy) или по схеме запроса;
                // иначе клиенты https получат ws:// и упрутся в 301-редирект прокси.
                "endpoints": {"websocket": format!(
                    "{}://{}/ws",
                    if headers.get("x-forwarded-proto").and_then(|v| v.to_str().ok()).map(|v| v == "https").unwrap_or(false)
                        || uri.scheme_str().is_some_and(|s| s == "https")
                    { "wss" } else { "ws" },
                    headers.get("Host").and_then(|v| v.to_str().ok()).unwrap_or("127.0.0.1:8080")
                )},
                "type": ["files"]
            }
        }
    }), &headers, &uri)
}

pub(crate) async fn ocs_user(State(state): State<AppState>, headers: HeaderMap, uri: Uri) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        // Отладка 401 от Yaga: логируем схему заголовка (без секрета).
        match headers.get("Authorization").and_then(|v| v.to_str().ok()) {
            Some(a) => {
                let scheme = a.split(' ').next().unwrap_or("");
                println!("ocs/user 401: auth-scheme={scheme} len={}", a.len());
            }
            None => println!("ocs/user 401: no Authorization header"),
        }
        return unauthorized();
    };
    // Реальная квота: занято файлами пользователя / свободно на диске.
    let (used, free) = quota(&state, &user);
    let total = used + free;
    let relative = if total > 0 { (used as f64 / total as f64 * 100.0).round() as u64 } else { 0 };
    ocs_response(serde_json::json!({
        "id": user,
        "display-name": user,
        "email": format!("{user}@fake.local"),
        // "quota" — лимит пользователя (как у настоящего сервера; клиенты
        // вроде Android ждут это поле в ответе cloud/user).
        "quota": {"free": free, "used": used, "total": total,
                  "relative": relative, "quota": total, "definition": "default"},
        "displayname": user,
        "firstLoginTimestamp": 0,
        "lastLoginTimestamp": 0,
        "enabled": true,
        "groups": [],
        "language": "ru",
        "two_factor_auth_enabled": false,
        // Полный набор UserDetails (provisioning_api): клиенты вроде Yaga/Neon
        // парсят ответ строгой моделью и падают без обязательных полей.
        // Внимание: часть ключей в wire-формате snake_case (additional_mail,
        // notify_email, profile_enabled), displayName читается из "display-name".
        "additional_mail": [],
        "address": "",
        "backend": "Database",
        "backendCapabilities": {"setDisplayName": false, "setPassword": false},
        "biography": "",
        "fediverse": "",
        "headline": "",
        "lastLogin": 0,
        "locale": "ru",
        "manager": "",
        "notify_email": null,
        "organisation": "",
        "phone": "",
        "profile_enabled": "1",
        "pronouns": null,
        "role": "",
        "storageLocation": null,
        "subadmin": [],
        "twitter": "",
        "website": ""
    }), &headers, &uri)
}

/// GET /ocs/v*.php/apps/notifications/api/v2/notifications — пустой список (заявлены в capabilities).

pub(crate) async fn notifications_empty(headers: HeaderMap, uri: Uri) -> Response {
    ocs_response(serde_json::json!([]), &headers, &uri)
}

/// Заглушка predefined_statuses для Android-клиента.

pub(crate) async fn predefined_statuses(headers: HeaderMap, uri: Uri) -> Response {
    ocs_response(serde_json::json!([]), &headers, &uri)
}

/// Простая SVG-иконка для /apps/files/img/app.svg.

/// GET /ocs/v2.php/core/navigation/apps — навигация «голого» сервера: только Files.
pub(crate) async fn navigation_apps(headers: HeaderMap, uri: Uri) -> Response {
    let base = base_url(&headers);
    // Формат NavigationEntry (core.openapi): поля type/active/classes/unread
    // обязательны — без них клиенты Neon/Yaga не могут распарсить список.
    ocs_response(serde_json::json!([
        {
            "id": "files",
            "name": "Files",
            "href": format!("{base}/apps/files/"),
            "icon": format!("{base}/apps/files/img/app.svg"),
            "order": 1,
            "type": "link",
            "app": "files",
            "default": true,
            "active": true,
            "classes": "",
            "unread": 0
        },
        {
            "id": "photos",
            "name": "Photos",
            "href": format!("{base}/apps/photos/"),
            "icon": format!("{base}/apps/photos/img/app.svg"),
            "order": 2,
            "type": "link",
            "app": "photos",
            "default": false,
            "active": true,
            "classes": "",
            "unread": 0
        }
    ]), &headers, &uri)
}

/// GET /ocs/v2.php/search/providers — список провайдеров поиска (только Files).

pub(crate) async fn search_providers(headers: HeaderMap, uri: Uri) -> Response {
    ocs_response(serde_json::json!([
        {
            "id": "files",
            "appId": "files",
            "name": "Files",
            "icon": "",
            "order": 1,
            "isExternalProvider": false,
            "triggersOptionalSearchParameters": [],
            "inAppSearch": false
        }
    ]), &headers, &uri)
}

/// GET /ocs/v2.php/search/providers/files/search?term=... — поиск по именам файлов.

pub(crate) async fn search_files(State(state): State<AppState>, headers: HeaderMap, uri: Uri) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    let term = uri
        .query()
        .and_then(|q| q.split('&').find_map(|p| p.strip_prefix("term=")).map(url_decode))
        .unwrap_or_default();
    let term_lc = term.to_lowercase();
    let user_root = state.user_root(&user);
    let mut entries = Vec::new();
    if !term_lc.is_empty() {
        search_collect(&state, &user_root, &user_root, &term_lc, &mut entries, 30);
    }
    ocs_response(serde_json::json!({
        "entries": entries,
        "isPaginated": false,
        "cursor": null
    }), &headers, &uri)
}

pub(crate) fn search_collect(
    state: &AppState,
    user_root: &Path,
    dir: &Path,
    term_lc: &str,
    out: &mut Vec<serde_json::Value>,
    limit: usize,
) {
    if out.len() >= limit {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else { return };
    let mut kids: Vec<PathBuf> = rd.filter_map(|e| e.ok()).map(|e| e.path()).collect();
    kids.sort_by_key(|p| (p.is_file(), p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default()));
    for p in kids {
        if out.len() >= limit {
            return;
        }
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if name.to_lowercase().contains(term_lc) {
            // Каталог файла относительно корня пользователя.
            let subline = p
                .parent()
                .and_then(|pp| pp.strip_prefix(user_root).ok())
                .map(|r| r.to_string_lossy().replace('\\', "/"))
                .unwrap_or_default();
            out.push(serde_json::json!({
                "title": name,
                "subline": subline,
                "resourceUrl": "",
                "icon": "",
                "thumbnailUrl": "",
                "rounded": false
            }));
        }
        if p.is_dir() {
            search_collect(state, user_root, &p, term_lc, out, limit);
        }
    }
}


/// GET /ocs/v{1,2}.php/apps/files_sharing/api/v1/shares — список шарингов пользователя (пустой).

pub(crate) async fn shares_empty(State(state): State<AppState>, headers: HeaderMap, uri: Uri) -> Response {
    let Some(_) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    ocs_response(serde_json::json!([]), &headers, &uri)
}

/// GET .../apps/files_sharing/api/v1/sharees — поиск получателей шаринга (пустой).

pub(crate) async fn sharees_empty(State(state): State<AppState>, headers: HeaderMap, uri: Uri) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    ocs_response(
        serde_json::json!({
            // Полный набор ключей, как у настоящего сервера: клиенты
            // разбирают все массивы и падают на отсутствующих.
            "exact": {"users": [], "groups": [], "remotes": [],
                      "remote_groups": [], "emails": [], "circles": [], "rooms": []},
            "users": [{
                "label": user,
                "subline": "",
                "icon": "icon-user",
                "value": {"shareType": 0, "shareWith": user},
                "shareWithDisplayNameUnique": user,
                "status": {"status": "online", "message": null, "icon": null, "clearAt": null}
            }],
            "groups": [], "remotes": [], "remote_groups": [], "emails": [],
            "circles": [], "rooms": [], "lookup": []
        }),
        &headers,
        &uri,
    )
}

/// GET /ocs/v2.php/apps/user_status/api/v1/user_status — текущий статус пользователя.

pub(crate) async fn user_status(State(state): State<AppState>, headers: HeaderMap, uri: Uri) -> Response {
    let Some(user) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    ocs_response(
        serde_json::json!({
            "userId": user,
            "message": null,
            "messageIsPredefined": false,
            "icon": null,
            "clearAt": null,
            "status": "online",
            "statusIsUserDefined": false
        }),
        &headers,
        &uri,
    )
}

/// GET/POST /ocs/v2.php/apps/activity/api/v2/activity/filter — лента активности.
/// У нас нет событий, отдаём пустой список (экран "Избранное" клиента).

pub(crate) async fn activity_empty(State(state): State<AppState>, headers: HeaderMap, uri: Uri) -> Response {
    let Some(_) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    ocs_response(serde_json::json!([]), &headers, &uri)
}

/// DELETE /ocs/v2.php/core/apppassword — клиент отзывает пароль приложения при выходе.

pub(crate) async fn apppassword_delete(State(state): State<AppState>, headers: HeaderMap, uri: Uri) -> Response {
    let Some(_) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    ocs_response(serde_json::json!({}), &headers, &uri)
}

/// POST /ocs/v2.php/apps/notifications/api/v2/push — регистрация push-токена.
/// Мы не умеем слать push, но успешный 200 останавливает бесконечные ретраи
/// клиента (которые он показывает как всплывающую ошибку).

pub(crate) async fn push_register(State(state): State<AppState>, headers: HeaderMap, uri: Uri) -> Response {
    let Some(_) = check_basic_auth(&headers, &state) else {
        return unauthorized();
    };
    ocs_response(serde_json::json!({}), &headers, &uri)
}
