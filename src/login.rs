//! Login Flow v2 (POST /login/v2 + confirmation page + poll).
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::UNIX_EPOCH;

use axum::body::Bytes;
use axum::extract::{Path as AxumPath, State};
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};

use crate::state::AppState;
use crate::util::*;
pub(crate) static FLOW_COUNTER: AtomicU64 = AtomicU64::new(0);

pub(crate) fn new_flow_token() -> String {
    let mut h = DefaultHasher::new();
    std::time::SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0)
        .hash(&mut h);
    FLOW_COUNTER.fetch_add(1, Ordering::Relaxed).hash(&mut h);
    format!("{:016x}", h.finish())
}

fn render_flow_page(title: &str, inner_html: &str, script_html: &str) -> String {
    format!(
        r##"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title}</title>
<style>
  * {{ box-sizing: border-box; margin: 0; padding: 0; }}
  html, body {{ height: 100%; }}
  body {{
    font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, Arial, sans-serif;
    background: #f3f4f6;
    color: #111827;
    display: flex; flex-direction: column; align-items: center; justify-content: center;
    padding: 24px 16px;
  }}
  .card {{
    width: 100%; max-width: 360px;
    background: #ffffff;
    border: 1px solid #e5e7eb;
    border-radius: 14px;
    box-shadow: 0 8px 24px rgba(15, 23, 42, 0.06);
    padding: 28px 24px;
    text-align: center;
  }}
  .logo {{ width: 42px; height: 42px; margin: 0 auto 12px; display: block; color: #2563eb; }}
  h1 {{ font-size: 18px; color: #111827; font-weight: 600; margin-bottom: 6px; letter-spacing: -0.01em; }}
  .sub {{ font-size: 13px; color: #6b7280; margin-bottom: 20px; line-height: 1.45; }}
  .field {{ position: relative; margin-bottom: 12px; text-align: left; }}
  .field label {{ display: block; font-size: 11.5px; font-weight: 500; color: #4b5563; margin-bottom: 4px; }}
  .field input {{
    width: 100%; height: 38px; padding: 0 38px 0 12px;
    border: 1px solid #d1d5db; border-radius: 8px;
    font-size: 13.5px; background: #fff; color: #111827; outline: none;
    transition: border-color .15s, box-shadow .15s;
  }}
  .field input:focus {{ border-color: #2563eb; box-shadow: 0 0 0 3px rgba(37, 99, 235, 0.14); }}
  .eye {{
    position: absolute; right: 8px; bottom: 7px;
    background: none; border: none; cursor: pointer; padding: 4px; line-height: 0;
    color: #6b7280;
  }}
  .btn {{
    width: 100%; height: 38px; margin-top: 6px;
    background: #2563eb; color: #fff; border: none; border-radius: 8px;
    font-size: 13.5px; font-weight: 600; cursor: pointer;
    display: inline-flex; align-items: center; justify-content: center; gap: 8px;
    text-decoration: none;
    transition: background .15s;
  }}
  .btn:hover {{ background: #1d4ed8; }}
  .btn-secondary {{
    width: 100%; height: 36px; margin-top: 8px;
    background: #f9fafb; color: #374151; border: 1px solid #e5e7eb; border-radius: 8px;
    font-size: 13px; font-weight: 500; cursor: pointer;
    display: inline-flex; align-items: center; justify-content: center;
    text-decoration: none;
  }}
  .btn-secondary:hover {{ background: #f3f4f6; }}
  .error {{
    background: #fef2f2; color: #b91c1c; border: 1px solid #fecaca; border-radius: 8px;
    padding: 9px 12px; margin-bottom: 14px; font-size: 12.5px; text-align: left;
  }}
  .success-badge {{
    width: 48px; height: 48px; border-radius: 999px;
    background: #ecfdf5; color: #059669; border: 1px solid #a7f3d0;
    display: flex; align-items: center; justify-content: center;
    margin: 0 auto 14px;
  }}
  .user-pill {{
    display: inline-block; padding: 4px 10px; border-radius: 999px;
    background: #f3f4f6; border: 1px solid #e5e7eb;
    font-size: 12.5px; font-weight: 600; color: #111827; margin-bottom: 14px;
  }}
  .hidden {{ display: none; }}
</style>
</head>
<body>
<div class="card">
  <svg class="logo" viewBox="0 0 36 36" fill="none" xmlns="http://www.w3.org/2000/svg">
    <rect width="36" height="36" rx="9" fill="currentColor"/>
    <path d="M11 23h14a4.5 4.5 0 0 0 .8-8.93A6 6 0 0 0 14.3 12.4 4.8 4.8 0 0 0 11 23Z" fill="#fff"/>
  </svg>
  {inner_html}
</div>
{script_html}
</body>
</html>"##
    )
}

fn render_connected_page(user: &str, base: &str) -> String {
    let user_esc = xml_escape(user);
    let base_esc = xml_escape(base);
    let inner = format!(
        r##"
  <div class="success-badge">
    <svg width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round">
      <polyline points="20 6 9 17 4 12"/>
    </svg>
  </div>
  <h1>Account connected</h1>
  <div class="user-pill">{user_esc}</div>
  <p class="sub">
    Your client is now connected to <strong>{base_esc}</strong>.<br>
    You can close this page and return to the app.
  </p>
  <a href="/" class="btn">Open Rustcloud</a>
"##
    );
    render_flow_page("Account connected — Rustcloud", &inner, "")
}

/// POST /index.php/login/v2 — issues a token and URLs for the browser and polling.
pub(crate) async fn login_v2_start(State(state): State<AppState>, headers: HeaderMap, uri: Uri) -> Response {
    let token = new_flow_token();
    state.login_flow.lock().unwrap().insert(token.clone(), None);
    let base = public_base_url(&state, &headers, &uri);
    println!(
        "login/v2 start: base={base} host={:?} xfh={:?} xfp={:?}",
        headers.get("Host").and_then(|v| v.to_str().ok()),
        headers.get("X-Forwarded-Host").and_then(|v| v.to_str().ok()),
        headers.get("X-Forwarded-Proto").and_then(|v| v.to_str().ok())
    );
    axum::Json(serde_json::json!({
        "poll": {
            "endpoint": format!("{base}/index.php/login/v2/poll"),
            "token": token
        },
        "login": format!("{base}/index.php/login/v2/flow/{token}")
    }))
    .into_response()
}

/// GET/POST /index.php/login/v2/flow/{token} — login / grant access page in the browser.
pub(crate) async fn login_flow_page(
    State(state): State<AppState>,
    AxumPath(token): AxumPath<String>,
    method: Method,
    headers: HeaderMap,
    uri: Uri,
    body: Bytes,
) -> Response {
    // The token must exist (issued in step 1).
    if !state.login_flow.lock().unwrap().contains_key(&token) {
        return (StatusCode::NOT_FOUND, "unknown login flow token").into_response();
    }
    if method == Method::POST {
        let base = public_base_url(&state, &headers, &uri);
        // One-click Grant Access when already signed in on the web app (Authorization header sent).
        if let Some(auth_user) = crate::auth::check_basic_auth(&headers, &state) {
            let (_, app_token) = crate::auth::create_app_password(&state, &auth_user, "Nextcloud client");
            state
                .login_flow
                .lock()
                .unwrap()
                .insert(token, Some((auth_user.clone(), app_token)));
            return (
                StatusCode::OK,
                [("Content-Type", "text/html; charset=utf-8")],
                render_connected_page(&auth_user, &base),
            )
                .into_response();
        }

        // Parse application/x-www-form-urlencoded: user, password.
        let mut user = String::new();
        let mut password = String::new();
        for pair in String::from_utf8_lossy(&body).split('&') {
            let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
            match k {
                "user" => user = url_decode(v),
                "password" => password = url_decode(v),
                _ => {}
            }
        }
        let ok = crate::auth::user_pass_hash(&state, &user)
            .is_some_and(|h| crate::users::verify_password(&password, &h));
        if ok {
            let (_, app_token) = crate::auth::create_app_password(&state, &user, "Nextcloud client");
            state
                .login_flow
                .lock()
                .unwrap()
                .insert(token, Some((user.clone(), app_token)));
            return (
                StatusCode::OK,
                [("Content-Type", "text/html; charset=utf-8")],
                render_connected_page(&user, &base),
            )
                .into_response();
        }
        let err_inner = r##"
  <h1>Sign in to Rustcloud</h1>
  <p class="sub">Connect your desktop or mobile client</p>
  <div class="error">Wrong username or password.</div>
  <a href="javascript:history.back()" class="btn">Try again</a>
"##;
        return (
            StatusCode::UNAUTHORIZED,
            [("Content-Type", "text/html; charset=utf-8")],
            render_flow_page("Sign in to Rustcloud", err_inner, ""),
        )
            .into_response();
    }

    let token_esc = xml_escape(&token);
    let inner = format!(
        r##"
  <div id="grant-box" class="hidden">
    <h1>Grant access</h1>
    <p class="sub">Authorize the client to access your Rustcloud account</p>
    <div class="user-pill" id="grant-user"></div>
    <div id="grant-err" class="error hidden"></div>
    <button type="button" id="grant-btn" class="btn" onclick="grantAccess()">Grant access</button>
    <button type="button" class="btn-secondary" onclick="showPasswordForm()">Use another account</button>
  </div>

  <div id="login-box">
    <h1>Sign in to Rustcloud</h1>
    <p class="sub">Connect your desktop or mobile client</p>
    <form method="POST" action="/index.php/login/v2/flow/{token_esc}">
      <div class="field">
        <label for="user">Username</label>
        <input id="user" name="user" placeholder="e.g. demo" autocomplete="username" autofocus>
      </div>
      <div class="field">
        <label for="pw">Password</label>
        <input name="password" type="password" placeholder="••••••••" autocomplete="current-password" id="pw">
        <button type="button" class="eye" onclick="togglePw()" aria-label="Show password">
          <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
            <path d="M1 12s4-7 11-7 11 7 11 7-4 7-11 7S1 12 1 12z"/><circle cx="12" cy="12" r="3"/>
          </svg>
        </button>
      </div>
      <button type="submit" class="btn">Log in</button>
    </form>
  </div>
"##
    );
    let script = format!(
        r##"<script>
function togglePw() {{
  var pw = document.getElementById('pw');
  pw.type = pw.type === 'password' ? 'text' : 'password';
}}
function showPasswordForm() {{
  document.getElementById('grant-box').classList.add('hidden');
  document.getElementById('login-box').classList.remove('hidden');
}}
(function() {{
  try {{
    var u = localStorage.getItem('rc_user');
    var a = localStorage.getItem('rc_auth');
    if (u && a) {{
      document.getElementById('grant-user').textContent = u;
      document.getElementById('grant-box').classList.remove('hidden');
      document.getElementById('login-box').classList.add('hidden');
    }}
  }} catch (e) {{}}
}})();
async function grantAccess() {{
  var btn = document.getElementById('grant-btn');
  var err = document.getElementById('grant-err');
  btn.disabled = true;
  btn.textContent = 'Authorizing...';
  err.classList.add('hidden');
  try {{
    var a = localStorage.getItem('rc_auth');
    var res = await fetch('/index.php/login/v2/flow/{token_esc}', {{
      method: 'POST',
      headers: {{ 'Authorization': a }}
    }});
    if (!res.ok) throw new Error('Session expired, please sign in with password');
    var html = await res.text();
    document.open();
    document.write(html);
    document.close();
  }} catch (e) {{
    err.textContent = e.message || 'Authorization failed';
    err.classList.remove('hidden');
    btn.disabled = false;
    btn.textContent = 'Grant access';
  }}
}}
</script>"##
    );
    (
        StatusCode::OK,
        [("Content-Type", "text/html; charset=utf-8")],
        render_flow_page("Sign in to Rustcloud", &inner, &script),
    )
        .into_response()
}

/// POST /index.php/login/v2/poll — the client waits for confirmation.
pub(crate) async fn login_v2_poll(State(state): State<AppState>, headers: HeaderMap, uri: Uri, body: Bytes) -> Response {
    // Clients send the token differently: query string (?token=...), form (token=...),
    // JSON ({"token":"..."}), or multipart/form-data. Parse all of them.
    let raw = String::from_utf8_lossy(&body);
    let mut token = String::new();
    if let Some(q) = uri.query() {
        for pair in q.split('&') {
            let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
            if k == "token" && !v.is_empty() {
                token = url_decode(v);
            }
        }
    }
    if token.is_empty() && raw.trim_start().starts_with('{') {
        token = serde_json::from_str::<serde_json::Value>(&raw)
            .ok()
            .and_then(|v| v.get("token")?.as_str().map(String::from))
            .unwrap_or_default();
    }
    if token.is_empty() && raw.contains("name=\"token\"") {
        if let Some(pos) = raw.find("name=\"token\"") {
            let after = &raw[pos + "name=\"token\"".len()..];
            if let Some(sep) = after.find("\r\n\r\n").or_else(|| after.find("\n\n")) {
                let val_start = &after[sep..].trim_start_matches(&['\r', '\n'][..]);
                token = val_start.lines().next().unwrap_or("").trim().to_string();
            }
        }
    }
    if token.is_empty() {
        for pair in raw.split('&') {
            let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
            if k == "token" && !v.is_empty() {
                token = url_decode(v);
            }
        }
    }
    let flows = state.login_flow.lock().unwrap();
    match flows.get(&token) {
        Some(Some((login, password))) => {
            let base = public_base_url(&state, &headers, &uri);
            axum::Json(serde_json::json!({
                "server": base,
                "loginName": login,
                "appPassword": password
            }))
            .into_response()
        }
        // Not confirmed yet: 404, the client keeps polling.
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

/// Login Flow v1 (GET/POST /index.php/login/flow) used by Nextcloud Talk Desktop (Electron).
/// Redirects to `nc://login/server:<url>&user:<user>&password:<app_password>`.
pub(crate) async fn login_v1_flow(
    State(state): State<AppState>,
    method: Method,
    headers: HeaderMap,
    uri: Uri,
    body: Bytes,
) -> Response {
    if method == Method::POST {
        let base = public_base_url(&state, &headers, &uri);
        let authed_user = if let Some(u) = crate::auth::check_basic_auth(&headers, &state) {
            Some(u)
        } else {
            let mut user = String::new();
            let mut password = String::new();
            for pair in String::from_utf8_lossy(&body).split('&') {
                let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
                match k {
                    "user" => user = url_decode(v),
                    "password" => password = url_decode(v),
                    _ => {}
                }
            }
            let ok = crate::auth::user_pass_hash(&state, &user)
                .is_some_and(|h| crate::users::verify_password(&password, &h));
            if ok { Some(user) } else { None }
        };

        if let Some(user) = authed_user {
            let (_, app_token) = crate::auth::create_app_password(&state, &user, "Nextcloud Talk Desktop");
            let nc_url = format!("nc://login/server:{base}&user:{user}&password:{app_token}");
            if headers.get(axum::http::header::AUTHORIZATION).is_some() {
                return axum::Json(serde_json::json!({ "redirect": nc_url })).into_response();
            }
            return (
                StatusCode::SEE_OTHER,
                [(axum::http::header::LOCATION, nc_url)],
                "",
            )
                .into_response();
        }

        let err_inner = r##"
  <h1>Sign in to Rustcloud</h1>
  <p class="sub">Connect Nextcloud Talk</p>
  <div class="error">Wrong username or password.</div>
  <a href="/index.php/login/flow" class="btn">Try again</a>
"##;
        return (
            StatusCode::UNAUTHORIZED,
            [("Content-Type", "text/html; charset=utf-8")],
            render_flow_page("Sign in to Rustcloud", err_inner, ""),
        )
            .into_response();
    }

    let inner = r##"
  <div id="grant-box" class="hidden">
    <h1>Grant access</h1>
    <p class="sub">Authorize Nextcloud Talk to access your Rustcloud account</p>
    <div class="user-pill" id="grant-user"></div>
    <div id="grant-err" class="error hidden"></div>
    <button type="button" id="grant-btn" class="btn" onclick="grantAccess()">Grant access</button>
    <button type="button" class="btn-secondary" onclick="showPasswordForm()">Use another account</button>
  </div>

  <div id="login-box">
    <h1>Sign in to Rustcloud</h1>
    <p class="sub">Connect Nextcloud Talk</p>
    <form method="POST" action="/index.php/login/flow">
      <div class="field">
        <label for="user">Username</label>
        <input id="user" name="user" placeholder="e.g. demo" autocomplete="username" autofocus>
      </div>
      <div class="field">
        <label for="password">Password</label>
        <input id="password" name="password" type="password" placeholder="Password" autocomplete="current-password">
        <button type="button" class="eye" aria-label="Show password" onclick="var p=document.getElementById('password');p.type=p.type==='password'?'text':'password'">
          <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M1 12s4-8 11-8 11 8 11 8-4 8-11 8-11-8-11-8z"/><circle cx="12" cy="12" r="3"/></svg>
        </button>
      </div>
      <button type="submit" class="btn">Sign in</button>
    </form>
  </div>
"##;
    let script = r##"
<script>
(function(){
  try {
    var a = localStorage.getItem('rc_auth');
    var u = localStorage.getItem('rc_user');
    if (a && u && a.indexOf('Basic ') === 0) {
      document.getElementById('grant-user').textContent = u;
      document.getElementById('grant-box').classList.remove('hidden');
      document.getElementById('login-box').classList.add('hidden');
    }
  } catch (e) {}
})();
function showPasswordForm() {
  document.getElementById('grant-box').classList.add('hidden');
  document.getElementById('login-box').classList.remove('hidden');
  document.getElementById('user').focus();
}
async function grantAccess() {
  var btn = document.getElementById('grant-btn');
  var err = document.getElementById('grant-err');
  btn.disabled = true;
  btn.textContent = 'Authorizing...';
  err.classList.add('hidden');
  try {
    var a = localStorage.getItem('rc_auth');
    var res = await fetch('/index.php/login/flow', {
      method: 'POST',
      headers: { 'Authorization': a }
    });
    if (!res.ok) throw new Error('Session expired, please sign in with password');
    var data = await res.json();
    if (data && data.redirect) {
      window.location.href = data.redirect;
    }
  } catch (e) {
    err.textContent = e.message || 'Authorization failed';
    err.classList.remove('hidden');
    btn.disabled = false;
    btn.textContent = 'Grant access';
  }
}
</script>"##;
    (
        StatusCode::OK,
        [("Content-Type", "text/html; charset=utf-8")],
        render_flow_page("Sign in to Rustcloud", inner, script),
    )
        .into_response()
}
