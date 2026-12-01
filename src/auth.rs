use axum::{
    extract::{ConnectInfo, Request, State},
    http::{HeaderMap, Method, StatusCode},
    middleware::Next,
    response::{IntoResponse, Redirect},
    Json,
};
use axum_extra::extract::cookie::{Cookie, PrivateCookieJar};
use base64::Engine;
use rand::RngExt;
use std::collections::HashSet;
use std::net::{IpAddr, SocketAddr};

use crate::path_guard::constant_time_eq;
use crate::{db, state::AppState};

pub const SESSION_COOKIE: &str = "session";
const SESSION_COOKIE_VERSION: &str = "v2";

#[derive(Debug, Clone)]
struct ParsedSessionCookie {
    username: String,
    stamp: Option<String>,
    session_id: Option<String>,
}

#[derive(Debug, Clone)]
struct SessionContext {
    user: db::User,
    session_id: String,
}

fn parse_session_cookie_value(raw: &str) -> Option<ParsedSessionCookie> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }

    let prefix = format!("{}.", SESSION_COOKIE_VERSION);
    if let Some(rest) = raw.strip_prefix(&prefix) {
        let mut parts = rest.splitn(3, '.');
        let username_part = parts.next()?;
        let session_part = parts.next()?.trim();
        let stamp_part = parts.next()?.trim();
        if username_part.is_empty() || session_part.is_empty() || stamp_part.is_empty() {
            return None;
        }

        let username_bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(username_part)
            .ok()?;
        let username = String::from_utf8(username_bytes).ok()?;
        if username.trim().is_empty() {
            return None;
        }

        return Some(ParsedSessionCookie {
            username,
            stamp: Some(stamp_part.to_string()),
            session_id: Some(session_part.to_string()),
        });
    }

    // Previous stamped format fallback: v1.<b64(username)>.<stamp>
    if let Some(rest) = raw.strip_prefix("v1.") {
        let mut parts = rest.splitn(2, '.');
        let username_part = parts.next()?;
        let stamp_part = parts.next()?.trim();
        if username_part.is_empty() || stamp_part.is_empty() {
            return None;
        }

        let username_bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(username_part)
            .ok()?;
        let username = String::from_utf8(username_bytes).ok()?;
        if username.trim().is_empty() {
            return None;
        }

        return Some(ParsedSessionCookie {
            username,
            stamp: Some(stamp_part.to_string()),
            session_id: None,
        });
    }

    // Legacy format fallback: username only.
    Some(ParsedSessionCookie {
        username: raw.to_string(),
        stamp: None,
        session_id: None,
    })
}

fn session_stamp_from_password_hash(password_hash: &str) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(password_hash.as_bytes());
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(digest)
}

fn legacy_session_stamp_from_password_hash(password_hash: &str) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(password_hash.as_bytes())
}

pub fn generate_session_id() -> String {
    let mut rng = rand::rng();
    let bytes: [u8; 24] = rng.random();
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

pub fn make_session_cookie_value(username: &str, password_hash: &str, session_id: &str) -> String {
    let username_enc = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(username.as_bytes());
    let stamp = session_stamp_from_password_hash(password_hash);
    format!("{}.{}.{}.{}", SESSION_COOKIE_VERSION, username_enc, session_id, stamp)
}

/// Determines whether the session cookie should carry the `Secure` attribute.
/// Honors `PANEL_SECURE_COOKIES` if set; otherwise enables `Secure` when behind an HTTPS proxy.
pub fn should_set_secure_cookie(headers: &HeaderMap) -> bool {
    if let Ok(val) = std::env::var("PANEL_SECURE_COOKIES") {
        let v = val.trim().to_ascii_lowercase();
        if matches!(v.as_str(), "1" | "true" | "yes" | "on") {
            return true;
        }
        if matches!(v.as_str(), "0" | "false" | "no" | "off") {
            return false;
        }
    }

    if let Some(proto) = headers.get("x-forwarded-proto").and_then(|v| v.to_str().ok()) {
        if proto.split(',').next().unwrap_or("").trim().eq_ignore_ascii_case("https") {
            return true;
        }
    }

    if let Some(fwd) = headers.get("forwarded").and_then(|v| v.to_str().ok()) {
        if fwd.to_ascii_lowercase().contains("proto=https") {
            return true;
        }
    }

    false
}

fn unauthenticated_response(jar: PrivateCookieJar, path: &str) -> axum::response::Response {
    let updated_jar = jar.remove(Cookie::from(SESSION_COOKIE));
    if path.starts_with("/api/") {
        return (
            StatusCode::UNAUTHORIZED,
            updated_jar,
            Json(serde_json::json!({"ok": false, "error": "Authentication required"})),
        )
            .into_response();
    }
    (updated_jar, Redirect::to("/login")).into_response()
}

fn forbidden_response(path: &str, redirect_to: &str) -> axum::response::Response {
    if path.starts_with("/api/") {
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({"ok": false, "error": "Insufficient permissions"})),
        )
            .into_response();
    }
    Redirect::to(redirect_to).into_response()
}

async fn session_context(state: &AppState, jar: &PrivateCookieJar) -> Option<SessionContext> {
    let raw = jar.get(SESSION_COOKIE)?.value().to_string();
    let parsed = parse_session_cookie_value(&raw)?;
    let user = db::find_user_by_username(&state.db, &parsed.username)
        .await
        .ok()
        .flatten()?;

    let session_id = parsed.session_id?.trim().to_string();
    if session_id.is_empty() {
        return None;
    }

    let provided_stamp = parsed.stamp.as_deref()?;
    let expected_stamp = session_stamp_from_password_hash(&user.password_hash);
    let legacy_stamp = legacy_session_stamp_from_password_hash(&user.password_hash);
    if !constant_time_eq(provided_stamp.as_bytes(), expected_stamp.as_bytes())
        && !constant_time_eq(provided_stamp.as_bytes(), legacy_stamp.as_bytes())
    {
        return None;
    }

    let active = db::is_user_session_active(&state.db, user.id, &session_id)
        .await
        .ok()
        .unwrap_or(false);
    if !active {
        return None;
    }

    Some(SessionContext { user, session_id })
}

tokio::task_local! {
    /// Acting user bound for the lifetime of a stateless API-key authenticated request.
    static API_KEY_ACTOR: db::User;
}

/// Returns true when the caller prefers a JSON response (SDK, SPA fetch, curl JSON).
pub fn wants_json(headers: &HeaderMap) -> bool {
    if let Some(accept) = headers.get("accept").and_then(|v| v.to_str().ok()) {
        if accept.contains("application/json") {
            return true;
        }
    }
    if let Some(ct) = headers.get("content-type").and_then(|v| v.to_str().ok()) {
        if ct.contains("application/json") {
            return true;
        }
    }
    service_api_key_from_headers(headers).is_some()
}

async fn session_user(state: &AppState, jar: &PrivateCookieJar) -> Option<db::User> {
    if let Some(ctx) = session_context(state, jar).await {
        return Some(ctx.user);
    }
    API_KEY_ACTOR.try_with(|u| u.clone()).ok()
}

/// Returns the full authenticated DB user (cookie session or stateless API-key actor).
pub async fn current_user(state: &AppState, jar: &PrivateCookieJar) -> Option<db::User> {
    session_user(state, jar).await
}

async fn resolve_api_key_actor(
    state: &AppState,
    headers: &HeaderMap,
    remote_ip: Option<IpAddr>,
) -> Result<Option<db::User>, axum::response::Response> {
    if service_api_key_from_headers(headers).is_none() {
        return Ok(None);
    }

    let ip = remote_ip
        .map(|addr| extract_client_ip(headers, addr))
        .unwrap_or_else(|| "unknown".to_string());

    if state.is_login_locked(&ip) {
        return Err((
            StatusCode::TOO_MANY_REQUESTS,
            Json(serde_json::json!({
                "ok": false,
                "error": "Too many failed attempts. Please try again later."
            })),
        )
            .into_response());
    }

    if !is_service_api_request_authorized(state, headers).await {
        state.record_failed_login(&ip);
        let _ = db::audit_log(
            &state.db,
            "service",
            "auth.api_key_denied",
            "",
            "invalid_api_key",
            &ip,
            &user_agent(headers),
        )
        .await;
        return Err((
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({"ok": false, "error": "Invalid API key"})),
        )
            .into_response());
    }

    state.clear_login_attempts(&ip);

    let act_as = headers
        .get("x-act-as")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let user = if let Some(target) = act_as {
        match db::find_user_by_username_or_uid(&state.db, target).await {
            Ok(Some(u)) => u,
            _ => {
                return Err((
                    StatusCode::NOT_FOUND,
                    Json(serde_json::json!({"ok": false, "error": "Acting user not found"})),
                )
                    .into_response());
            }
        }
    } else {
        // Default to the first root user in DB for stateless service API calls.
        let users = db::list_users(&state.db).await.unwrap_or_default();
        match users.into_iter().find(|u| u.role == "root") {
            Some(u) => u,
            None => {
                return Err((
                    StatusCode::FORBIDDEN,
                    Json(serde_json::json!({"ok": false, "error": "No root user configured for API access"})),
                )
                    .into_response());
            }
        }
    };

    if !role_has_read_permission(state, &user.role, "admin.access").await {
        return Err((
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({"ok": false, "error": "Acting user has no API access"})),
        )
            .into_response());
    }

    Ok(Some(user))
}

/// Checks if a specific (user_id, session_id) pair is still active (used by long-lived WebSockets).
pub async fn is_session_still_active(state: &AppState, user_id: i64, session_id: &str) -> bool {
    db::is_user_session_active(&state.db, user_id, session_id)
        .await
        .ok()
        .unwrap_or(false)
}

/// Maps admin tab names to permission keys.
pub fn permission_for_admin_tab(tab: &str) -> &'static str {
    match tab {
        "overview" => "tab.overview",
        "containers" => "tab.containers",
        "images" => "tab.images",
        "users" => "tab.users",
        "roles" => "tab.roles",
        "audit" => "tab.audit",
        "settings" => "tab.settings",
        _ => "admin.access",
    }
}

fn required_admin_permission_for_path(path: &str, method: &Method) -> &'static str {
    if path == "/admin" || path == "/admin/" {
        return "admin.access";
    }
    if let Some(tab) = path.strip_prefix("/admin/") {
        if tab.starts_with("servers/") {
            return "servers.edit";
        }
        if tab.starts_with("roles/") {
            return "roles.manage";
        }
        let base = tab.split('/').next().unwrap_or(tab);
        return permission_for_admin_tab(base);
    }

    if path == "/servers/new" || path == "/api/servers/create" || path == "/api/quota-check" {
        return "servers.create";
    }
    if path.starts_with("/api/image/") {
        return "servers.create";
    }
    if path == "/api/admin/change-password" || path == "/api/admin/bootstrap" {
        return "admin.access";
    }
    if path == "/api/admin/users" && *method == Method::GET {
        return "admin.access";
    }
    if path == "/api/admin/nodes" && *method == Method::GET {
        return "admin.access";
    }
    if path == "/api/admin/nodes" || path.starts_with("/api/admin/nodes/") {
        return "containers.manage";
    }
    if path == "/api/admin/blueprints" || path.starts_with("/api/admin/blueprints/") {
        return "images.manage";
    }
    if path == "/api/admin/users" || path.starts_with("/api/admin/users/") {
        return "users.manage";
    }
    if path == "/api/admin/roles" && *method == Method::GET {
        return "users.manage";
    }
    if path == "/api/admin/roles" || path.starts_with("/api/admin/roles/") {
        return "roles.manage";
    }
    if path == "/api/admin/images" || path.starts_with("/api/admin/images/") {
        return "images.manage";
    }
    if path == "/api/admin/audit" {
        return "audit.read";
    }
    if path.starts_with("/api/admin/updates/") {
        return "panel.update";
    }
    if path == "/api/admin/settings"
        || path == "/api/admin/db-integrity"
        || path == "/api/admin/notifications/test"
    {
        return "panel.settings";
    }
    if path.starts_with("/api/admin/storage/") {
        return "storage.manage";
    }
    if path.starts_with("/api/admin/ufw/") {
        return "security.manage";
    }
    if path == "/api/admin/theme/favicon" {
        return "theme.manage";
    }
    if path == "/api/admin/overview"
        || path == "/api/admin/containers"
        || path == "/api/admin/stop-all"
    {
        return "containers.manage";
    }
    if path.starts_with("/api/admin/servers/") {
        return "servers.edit";
    }
    if path.starts_with("/api/servers/") && path.ends_with("/delete") {
        return "servers.delete";
    }

    "admin.access"
}

pub async fn role_has_permission(state: &AppState, role: &str, permission: &str) -> bool {
    match db::role_has_write_permission(&state.db, role, permission).await {
        Ok(v) => v,
        Err(_) => false,
    }
}

pub async fn role_has_read_permission(state: &AppState, role: &str, permission: &str) -> bool {
    match db::role_has_read_permission(&state.db, role, permission).await {
        Ok(v) => v,
        Err(_) => false,
    }
}

fn is_trusted_proxy_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_loopback() || v4.is_private() || v4.is_link_local(),
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return v4.is_loopback() || v4.is_private() || v4.is_link_local();
            }
            let seg0 = v6.segments()[0];
            v6.is_loopback() || (seg0 & 0xfe00) == 0xfc00 || (seg0 & 0xffc0) == 0xfe80
        }
    }
}

/// Extracts the real client IP from `X-Real-IP` / `X-Forwarded-For` when behind a trusted local proxy.
///
/// Security:
/// - Never trusts forwarding headers from non-private/non-loopback peers.
/// - Prefers `X-Real-IP` (set directly to `$remote_addr` by nginx, not client-spoofable).
/// - When falling back to `X-Forwarded-For`, walks **right-to-left** to find the rightmost
///   non-trusted-proxy IP (so an attacker prepending `X-Forwarded-For: 1.2.3.4` cannot spoof their IP).
pub fn extract_client_ip(headers: &HeaderMap, remote_ip: IpAddr) -> String {
    if is_trusted_proxy_ip(remote_ip) {
        if let Some(real) = headers.get("x-real-ip").and_then(|v| v.to_str().ok()) {
            let trimmed = real.trim();
            if let Ok(parsed) = trimmed.parse::<IpAddr>() {
                return parsed.to_string();
            }
        }

        if let Some(xff) = headers.get("x-forwarded-for").and_then(|v| v.to_str().ok()) {
            let parsed_ips: Vec<IpAddr> = xff
                .split(',')
                .filter_map(|part| part.trim().parse::<IpAddr>().ok())
                .collect();

            if let Some(ip) = parsed_ips.iter().rev().find(|ip| !is_trusted_proxy_ip(**ip)) {
                return ip.to_string();
            }
            if let Some(ip) = parsed_ips.last() {
                return ip.to_string();
            }
        }
    }

    remote_ip.to_string()
}

/// Extract client IP from `X-Real-IP` / `X-Forwarded-For` headers, falling back to socket address.
pub fn client_ip(headers: &HeaderMap, addr: ConnectInfo<SocketAddr>) -> String {
    extract_client_ip(headers, addr.0.ip())
}

/// Extract User-Agent header as a string (truncated safely to 256 bytes).
pub fn user_agent(headers: &HeaderMap) -> String {
    headers
        .get("user-agent")
        .and_then(|v| v.to_str().ok())
        .map(|s| crate::path_guard::truncate_utf8(s, 256))
        .unwrap_or("")
        .to_string()
}

/// Extract service API key from Authorization: Bearer <token> or X-API-Key header.
pub fn service_api_key_from_headers(headers: &HeaderMap) -> Option<String> {
    if let Some(authz) = headers.get("authorization").and_then(|v| v.to_str().ok()) {
        let s = authz.trim();
        if let Some(rest) = s.strip_prefix("Bearer ") {
            let token = rest.trim();
            if !token.is_empty() {
                return Some(token.to_string());
            }
        }
    }
    if let Some(v) = headers.get("x-api-key").and_then(|v| v.to_str().ok()) {
        let token = v.trim();
        if !token.is_empty() {
            return Some(token.to_string());
        }
    }
    None
}

/// Returns true when request provides a valid service API key (constant-time comparison).
pub async fn is_service_api_request_authorized(state: &AppState, headers: &HeaderMap) -> bool {
    let provided = match service_api_key_from_headers(headers) {
        Some(v) => v,
        None => return false,
    };

    let configured_db = db::get_service_api_key(&state.db, &state.db_key).await;
    let configured = if !configured_db.trim().is_empty() {
        configured_db
    } else {
        std::env::var("YUNEXAL_API_KEY")
            .ok()
            .or_else(|| std::env::var("PANEL_API_KEY").ok())
            .unwrap_or_default()
    };

    let expected = configured.trim();
    !expected.is_empty() && constant_time_eq(provided.as_bytes(), expected.as_bytes())
}

/// Returns the username stored in the session cookie or stateless API-key actor, if any.
pub fn session_username(jar: &PrivateCookieJar) -> Option<String> {
    if let Some(name) = jar
        .get(SESSION_COOKIE)
        .and_then(|c| parse_session_cookie_value(c.value()))
        .map(|v| v.username)
        .filter(|v| !v.is_empty())
    {
        return Some(name);
    }
    API_KEY_ACTOR.try_with(|u| u.username.clone()).ok()
}

/// Returns the current session id from cookie (if present).
pub fn session_id(jar: &PrivateCookieJar) -> Option<String> {
    jar.get(SESSION_COOKIE)
        .and_then(|c| parse_session_cookie_value(c.value()))
        .and_then(|v| v.session_id)
        .filter(|v| !v.trim().is_empty())
}

/// Returns the DB user id for the current session, or None.
pub async fn session_user_id(state: &AppState, jar: &PrivateCookieJar) -> Option<i64> {
    session_user(state, jar).await.map(|u| u.id)
}

/// Returns true if the current session belongs to a user with admin area access.
pub async fn is_admin_session(state: &AppState, jar: &PrivateCookieJar) -> bool {
    let user = match session_user(state, jar).await {
        Some(u) => u,
        _ => return false,
    };
    role_has_read_permission(state, &user.role, "admin.access").await
}

/// Returns true if the current session belongs to the root user.
pub async fn is_root_session(state: &AppState, jar: &PrivateCookieJar) -> bool {
    matches!(session_user(state, jar).await, Some(u) if u.role == "root")
}

/// Role privilege level for audit IP masking: 0 = regular user, 1 = admin role, 2 = root.
pub async fn viewer_role_level(state: &AppState, jar: &PrivateCookieJar) -> u8 {
    if is_root_session(state, jar).await {
        2
    } else if is_admin_session(state, jar).await {
        1
    } else {
        0
    }
}

pub fn actor_role_level(role: &str, admin_roles: &HashSet<String>) -> u8 {
    if role == "root" {
        2
    } else if role == "admin" || admin_roles.contains(role) {
        1
    } else {
        0
    }
}

pub async fn session_has_permission(state: &AppState, jar: &PrivateCookieJar, permission: &str) -> bool {
    match session_user(state, jar).await {
        Some(u) => role_has_permission(state, &u.role, permission).await,
        None => false,
    }
}

pub async fn session_has_read_permission(state: &AppState, jar: &PrivateCookieJar, permission: &str) -> bool {
    match session_user(state, jar).await {
        Some(u) => role_has_read_permission(state, &u.role, permission).await,
        None => false,
    }
}

/// Middleware: redirects to /login (or returns 401 JSON for /api/*) if not authenticated.
/// Supports both encrypted session cookies and stateless SDK `Authorization: Bearer` / `X-API-Key` auth.
pub async fn require_auth(
    State(state): State<AppState>,
    jar: PrivateCookieJar,
    request: Request,
    next: Next,
) -> impl IntoResponse {
    let path = request.uri().path().to_string();
    if let Some(ctx) = session_context(&state, &jar).await {
        let _ = db::touch_user_session(&state.db, &ctx.session_id).await;
        return next.run(request).await.into_response();
    }

    let remote_ip = request
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|ci| ci.0.ip());
    match resolve_api_key_actor(&state, request.headers(), remote_ip).await {
        Ok(Some(actor)) => API_KEY_ACTOR.scope(actor, next.run(request)).await.into_response(),
        Ok(None) => unauthenticated_response(jar, &path),
        Err(resp) => resp,
    }
}

/// Returns true if the session user has global server access, owns the server, or is an active member.
pub async fn can_access_server(state: &AppState, jar: &PrivateCookieJar, db_id: i64) -> bool {
    let user = match session_user(state, jar).await {
        Some(u) => u,
        _ => return false,
    };

    if role_has_read_permission(state, &user.role, "servers.global_access").await {
        return true;
    }

    if matches!(
        db::get_server_owner_by_db_id(&state.db, db_id).await,
        Ok(Some(owner_id)) if owner_id == user.id
    ) {
        return true;
    }

    db::server_user_has_any_access(&state.db, db_id, user.id)
        .await
        .unwrap_or(false)
}

/// Checks access to a specific server capability for the current session user.
///
/// Owners and users with global server access (`write` for mutations, `read`/`write` for reads)
/// bypass member-level capability checks.
pub async fn can_access_server_permission(
    state: &AppState,
    jar: &PrivateCookieJar,
    db_id: i64,
    permission: &str,
    require_write: bool,
) -> bool {
    let user = match session_user(state, jar).await {
        Some(u) => u,
        _ => return false,
    };

    let global_ok = if require_write {
        role_has_permission(state, &user.role, "servers.global_access").await
    } else {
        role_has_read_permission(state, &user.role, "servers.global_access").await
    };
    if global_ok {
        return true;
    }

    if matches!(
        db::get_server_owner_by_db_id(&state.db, db_id).await,
        Ok(Some(owner_id)) if owner_id == user.id
    ) {
        return true;
    }

    if require_write {
        db::server_user_has_write_permission(&state.db, db_id, user.id, permission)
            .await
            .unwrap_or(false)
    } else {
        db::server_user_has_read_permission(&state.db, db_id, user.id, permission)
            .await
            .unwrap_or(false)
    }
}

/// Middleware for admin routes: enforces `admin.access` AND per-route RBAC (`read` for GET/HEAD,
/// `write` for POST/PUT/PATCH/DELETE). Supports both session cookies and stateless SDK API-key auth.
pub async fn require_admin(
    State(state): State<AppState>,
    jar: PrivateCookieJar,
    request: Request,
    next: Next,
) -> impl IntoResponse {
    let path = request.uri().path().to_string();
    let method = request.method().clone();

    let (u, via_api_key) = if let Some(ctx) = session_context(&state, &jar).await {
        let _ = db::touch_user_session(&state.db, &ctx.session_id).await;
        (ctx.user, false)
    } else {
        let remote_ip = request
            .extensions()
            .get::<ConnectInfo<SocketAddr>>()
            .map(|ci| ci.0.ip());
        match resolve_api_key_actor(&state, request.headers(), remote_ip).await {
            Ok(Some(actor)) => (actor, true),
            Ok(None) => return unauthenticated_response(jar, &path),
            Err(resp) => return resp,
        }
    };

    if !role_has_read_permission(&state, &u.role, "admin.access").await {
        return forbidden_response(&path, "/");
    }

    let req_perm = required_admin_permission_for_path(&path, &method);
    let is_read_method = matches!(method, Method::GET | Method::HEAD);

    // Own-password change is allowed for any authenticated admin with admin.access.
    if path != "/api/admin/change-password" {
        if req_perm != "admin.access" {
            let allowed = if is_read_method {
                role_has_read_permission(&state, &u.role, req_perm).await
            } else {
                role_has_permission(&state, &u.role, req_perm).await
            };
            if !allowed {
                return forbidden_response(&path, "/admin");
            }
        } else if !is_read_method && !role_has_permission(&state, &u.role, "admin.access").await {
            return forbidden_response(&path, "/admin");
        }
    }

    if via_api_key {
        API_KEY_ACTOR.scope(u, next.run(request)).await.into_response()
    } else {
        next.run(request).await.into_response()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    #[test]
    fn extract_client_ip_prevents_xff_spoofing_behind_nginx() {
        let mut headers = HeaderMap::new();
        // Attacker sent X-Forwarded-For: 1.2.3.4; nginx appended real IP 203.0.113.42
        headers.insert(
            "x-forwarded-for",
            HeaderValue::from_static("1.2.3.4, 203.0.113.42"),
        );
        let loopback: IpAddr = "127.0.0.1".parse().unwrap();
        assert_eq!(extract_client_ip(&headers, loopback), "203.0.113.42");

        // X-Real-IP takes priority over spoofable XFF chain
        headers.insert("x-real-ip", HeaderValue::from_static("198.51.100.7"));
        assert_eq!(extract_client_ip(&headers, loopback), "198.51.100.7");

        // Untrusted public peer cannot spoof either header
        let public_peer: IpAddr = "198.51.100.99".parse().unwrap();
        assert_eq!(extract_client_ip(&headers, public_peer), "198.51.100.99");
    }
}
