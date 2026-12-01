use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        ConnectInfo, Path, State,
    },
    http::{header, HeaderMap, StatusCode},
    response::IntoResponse,
    Json,
};
use axum_extra::extract::cookie::PrivateCookieJar;
use futures_util::{SinkExt, StreamExt};
use rand::{distr::Alphanumeric, RngExt};
use serde::Deserialize;
use std::net::SocketAddr;
use tracing::{info, warn};

use crate::node_daemon::NodeHealthReport;
use crate::nodes::{dispatch_node_request, NodeRpcResponse, TunnelFrame};
use crate::path_guard::constant_time_eq;
use crate::state::AppState;
use crate::{auth, crypto, db};

fn generate_node_token() -> String {
    let raw: String = rand::rng()
        .sample_iter(&Alphanumeric)
        .take(48)
        .map(char::from)
        .collect();
    format!("ynxn_{raw}")
}

fn generate_node_uid(name: &str) -> String {
    let slug: String = name
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let trimmed = slug.trim_matches('-');
    let prefix = if trimmed.is_empty() { "node" } else { trimmed };
    let suffix: String = rand::rng()
        .sample_iter(&Alphanumeric)
        .take(6)
        .map(|b| (b as char).to_ascii_lowercase())
        .collect();
    format!("{}-{}", &prefix[..prefix.len().min(16)], suffix)
}

fn build_node_env_config(
    node: &db::NodeRecord,
    raw_token: &str,
    panel_origin: &str,
) -> String {
    format!(
        "NODE_UID={}\nNODE_TOKEN={}\nPANEL_URL={}\nNODE_CONNECTION_MODE={}\nNODE_LISTEN=0.0.0.0:{}\nCONTAINER_ENGINE={}\nNODE_DATA_DIR=/var/lib/yunexal/volumes\n",
        node.uid,
        raw_token,
        panel_origin,
        node.connection_mode,
        node.daemon_port,
        node.engine,
    )
}

// ── Node Authentication (used by heartbeat & outbound reverse tunnel) ────────

async fn authenticate_node_headers(
    state: &AppState,
    headers: &HeaderMap,
) -> Option<db::NodeRecord> {
    let uid = headers
        .get("x-node-uid")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())?;
    let token = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer ").or_else(|| v.strip_prefix("bearer ")))
        .or_else(|| headers.get("x-node-token").and_then(|v| v.to_str().ok()))?;

    let node = db::get_node_by_uid(&state.db, uid).await.ok().flatten()?;
    let provided_hash = db::hash_node_token(token.trim());
    if !constant_time_eq(provided_hash.as_bytes(), node.token_hash.as_bytes()) {
        return None;
    }
    Some(node)
}

/// POST /api/nodes/heartbeat — direct-mode node daemon reports health and telemetry.
pub async fn api_node_heartbeat(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(report): Json<NodeHealthReport>,
) -> impl IntoResponse {
    let Some(node) = authenticate_node_headers(&state, &headers).await else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({"ok": false, "error": "Invalid node credentials"})),
        )
            .into_response();
    };

    let _ = db::record_node_heartbeat(
        &state.db,
        node.id,
        &report.engine,
        &report.agent_version,
        &report.runtime_version,
        &report.os_info,
        &report.storage_fs,
        report.memory_mb,
        report.disk_mb,
        report.cpu_cores,
    )
    .await;

    Json(serde_json::json!({"ok": true, "node_id": node.id})).into_response()
}

/// GET /api/nodes/tunnel — WebSocket endpoint where remote `yunexal-node` daemons establish
/// outbound reverse tunnels (works behind NAT with zero open inbound ports on the node).
pub async fn api_node_tunnel_ws(
    State(state): State<AppState>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> impl IntoResponse {
    let Some(node) = authenticate_node_headers(&state, &headers).await else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({"ok": false, "error": "Invalid node credentials"})),
        )
            .into_response();
    };

    ws.on_upgrade(move |socket| handle_node_tunnel(socket, state, node))
        .into_response()
}

async fn handle_node_tunnel(socket: WebSocket, state: AppState, node: db::NodeRecord) {
    let node_id = node.id;
    let node_name = node.name.clone();
    info!("Node '{}' (#{}) attached via reverse tunnel", node_name, node_id);

    let (mut ws_tx, mut ws_rx) = socket.split();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<TunnelFrame>();
    state.node_tunnels.register(node_id, tx);
    let _ = db::set_node_status(&state.db, node_id, "online").await;

    let writer = tokio::spawn(async move {
        while let Some(frame) = rx.recv().await {
            if let Ok(json) = serde_json::to_string(&frame) {
                if ws_tx.send(Message::Text(json.into())).await.is_err() {
                    break;
                }
            }
        }
    });

    while let Some(Ok(msg)) = ws_rx.next().await {
        match msg {
            Message::Text(text) => {
                if let Ok(frame) = serde_json::from_str::<TunnelFrame>(&text) {
                    match frame {
                        TunnelFrame::Heartbeat {
                            engine,
                            agent_version,
                            runtime_version,
                            os_info,
                            storage_fs,
                            memory_mb,
                            disk_mb,
                            cpu_cores,
                        } => {
                            let _ = db::record_node_heartbeat(
                                &state.db,
                                node_id,
                                &engine,
                                &agent_version,
                                &runtime_version,
                                &os_info,
                                &storage_fs,
                                memory_mb,
                                disk_mb,
                                cpu_cores,
                            )
                            .await;
                        }
                        TunnelFrame::Response {
                            id,
                            status,
                            content_type,
                            body,
                        } => {
                            state.node_tunnels.complete_response(
                                &id,
                                NodeRpcResponse {
                                    status,
                                    content_type,
                                    body,
                                },
                            );
                        }
                        TunnelFrame::Ping | TunnelFrame::Pong => {}
                        TunnelFrame::Request { .. } => {}
                    }
                }
            }
            Message::Close(_) => break,
            _ => {}
        }
    }

    writer.abort();
    state.node_tunnels.unregister(node_id);
    let _ = db::set_node_status(&state.db, node_id, "offline").await;
    warn!("Node '{}' (#{}) disconnected reverse tunnel", node_name, node_id);
}

// ── Admin Node Management API ────────────────────────────────────────────────

/// GET /api/admin/nodes
pub async fn api_admin_list_nodes(State(state): State<AppState>) -> impl IntoResponse {
    let nodes = match db::list_nodes(&state.db).await {
        Ok(list) => list,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"ok": false, "error": e.to_string()})),
            )
                .into_response();
        }
    };

    let mut rows = Vec::with_capacity(nodes.len());
    for n in nodes {
        let tunnel_connected = state.node_tunnels.is_connected(n.id);
        let servers_count = db::count_servers_on_node(&state.db, n.id).await;
        let effective_status = if tunnel_connected {
            "online".to_string()
        } else {
            n.status.clone()
        };
        rows.push(serde_json::json!({
            "id": n.id,
            "uid": n.uid,
            "name": n.name,
            "location": n.location,
            "fqdn": n.fqdn,
            "scheme": n.scheme,
            "daemon_port": n.daemon_port,
            "sftp_port": n.sftp_port,
            "connection_mode": n.connection_mode,
            "engine": n.engine,
            "memory_mb": n.memory_mb,
            "disk_mb": n.disk_mb,
            "cpu_cores": n.cpu_cores,
            "maintenance_mode": n.maintenance_mode,
            "status": effective_status,
            "tunnel_connected": tunnel_connected,
            "servers_count": servers_count,
            "last_heartbeat_at": n.last_heartbeat_at,
            "agent_version": n.agent_version,
            "runtime_version": n.runtime_version,
            "os_info": n.os_info,
            "storage_fs": n.storage_fs,
            "created_at": n.created_at,
        }));
    }

    Json(serde_json::json!({
        "ok": true,
        "panel_mode": state.panel_mode.as_str(),
        "local_engine": state.runtime_engine.as_str(),
        "local_available": state.runtime_available,
        "nodes": rows,
    }))
    .into_response()
}

#[derive(Deserialize)]
pub struct CreateNodeBody {
    pub name: String,
    pub location: Option<String>,
    pub fqdn: Option<String>,
    pub scheme: Option<String>,
    pub daemon_port: Option<i64>,
    pub sftp_port: Option<i64>,
    pub connection_mode: Option<String>,
    pub engine: Option<String>,
    pub memory_mb: Option<i64>,
    pub disk_mb: Option<i64>,
    pub cpu_cores: Option<i64>,
}

/// POST /api/admin/nodes
pub async fn api_admin_create_node(
    State(state): State<AppState>,
    jar: PrivateCookieJar,
    addr: ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(body): Json<CreateNodeBody>,
) -> impl IntoResponse {
    let name = body.name.trim();
    if name.is_empty() || name.len() > 64 {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"ok": false, "error": "Node name must be 1..64 characters"})),
        )
            .into_response();
    }

    let connection_mode = match body.connection_mode.as_deref().unwrap_or("direct") {
        "tunnel" => "tunnel",
        "local" => "local",
        _ => "direct",
    };
    let engine = match body.engine.as_deref().unwrap_or("docker") {
        "podman" => "podman",
        "auto" => "auto",
        _ => "docker",
    };
    let scheme = if body.scheme.as_deref() == Some("https") {
        "https"
    } else {
        "http"
    };
    let daemon_port = body.daemon_port.unwrap_or(8443).clamp(1, 65535);
    let sftp_port = body.sftp_port.unwrap_or(2022).clamp(1, 65535);
    let fqdn = body.fqdn.unwrap_or_default().trim().to_string();
    let location = body
        .location
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("default")
        .to_string();

    let uid = generate_node_uid(name);
    let raw_token = generate_node_token();
    let token_hash = db::hash_node_token(&raw_token);
    let token_enc = crypto::encrypt(&raw_token, &state.db_key);

    let id = match db::create_node(
        &state.db,
        &uid,
        name,
        &location,
        &fqdn,
        scheme,
        daemon_port,
        sftp_port,
        connection_mode,
        engine,
        &token_hash,
        &token_enc,
        body.memory_mb.unwrap_or(0),
        body.disk_mb.unwrap_or(0),
        body.cpu_cores.unwrap_or(0),
    )
    .await
    {
        Ok(id) => id,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({"ok": false, "error": format!("Failed to create node: {e}")})),
            )
                .into_response();
        }
    };

    let actor = auth::session_username(&jar).unwrap_or_else(|| "admin".to_string());
    let ip = auth::extract_client_ip(&headers, addr.0.ip());
    let ua = headers
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let _ = db::audit_log(
        &state.db,
        &actor,
        "node.create",
        name,
        &format!("uid={uid} mode={connection_mode} engine={engine}"),
        &ip,
        ua,
    )
    .await;

    let panel_origin = headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .map(|h| {
            let proto = headers
                .get("x-forwarded-proto")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("http");
            format!("{proto}://{h}")
        })
        .unwrap_or_else(|| "http://PANEL_HOST:3000".to_string());

    let node = db::get_node(&state.db, id).await.ok().flatten();
    let env_config = node
        .as_ref()
        .map(|n| build_node_env_config(n, &raw_token, &panel_origin))
        .unwrap_or_default();

    Json(serde_json::json!({
        "ok": true,
        "id": id,
        "uid": uid,
        "token": raw_token,
        "env_config": env_config,
    }))
    .into_response()
}

#[derive(Deserialize)]
pub struct UpdateNodeBody {
    pub name: String,
    pub location: Option<String>,
    pub fqdn: Option<String>,
    pub scheme: Option<String>,
    pub daemon_port: Option<i64>,
    pub sftp_port: Option<i64>,
    pub connection_mode: Option<String>,
    pub engine: Option<String>,
    pub memory_mb: Option<i64>,
    pub disk_mb: Option<i64>,
    pub cpu_cores: Option<i64>,
    pub maintenance_mode: Option<bool>,
}

/// POST /api/admin/nodes/{id}/update
pub async fn api_admin_update_node(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<UpdateNodeBody>,
) -> impl IntoResponse {
    let Some(existing) = db::get_node(&state.db, id).await.ok().flatten() else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({"ok": false, "error": "Node not found"})),
        )
            .into_response();
    };

    let res = db::update_node(
        &state.db,
        id,
        body.name.trim(),
        body.location.as_deref().unwrap_or(&existing.location),
        body.fqdn.as_deref().unwrap_or(&existing.fqdn),
        body.scheme.as_deref().unwrap_or(&existing.scheme),
        body.daemon_port.unwrap_or(existing.daemon_port),
        body.sftp_port.unwrap_or(existing.sftp_port),
        body.connection_mode.as_deref().unwrap_or(&existing.connection_mode),
        body.engine.as_deref().unwrap_or(&existing.engine),
        body.memory_mb.unwrap_or(existing.memory_mb),
        body.disk_mb.unwrap_or(existing.disk_mb),
        body.cpu_cores.unwrap_or(existing.cpu_cores),
        body.maintenance_mode.unwrap_or(existing.maintenance_mode),
    )
    .await;

    match res {
        Ok(()) => Json(serde_json::json!({"ok": true})).into_response(),
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"ok": false, "error": e.to_string()})),
        )
            .into_response(),
    }
}

/// POST /api/admin/nodes/{id}/delete
pub async fn api_admin_delete_node(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> impl IntoResponse {
    let srv_count = db::count_servers_on_node(&state.db, id).await;
    if srv_count > 0 {
        return (
            StatusCode::CONFLICT,
            Json(serde_json::json!({
                "ok": false,
                "error": format!("Cannot delete node while {srv_count} server(s) are assigned to it")
            })),
        )
            .into_response();
    }
    state.node_tunnels.unregister(id);
    match db::delete_node(&state.db, id).await {
        Ok(()) => Json(serde_json::json!({"ok": true})).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({"ok": false, "error": e.to_string()})),
        )
            .into_response(),
    }
}

/// POST /api/admin/nodes/{id}/rotate-token
pub async fn api_admin_rotate_node_token(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> impl IntoResponse {
    let Some(node) = db::get_node(&state.db, id).await.ok().flatten() else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({"ok": false, "error": "Node not found"})),
        )
            .into_response();
    };
    let raw_token = generate_node_token();
    let token_hash = db::hash_node_token(&raw_token);
    let token_enc = crypto::encrypt(&raw_token, &state.db_key);
    if let Err(e) = db::rotate_node_token(&state.db, id, &token_hash, &token_enc).await {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({"ok": false, "error": e.to_string()})),
        )
            .into_response();
    }
    let panel_origin = headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .map(|h| {
            let proto = headers
                .get("x-forwarded-proto")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("http");
            format!("{proto}://{h}")
        })
        .unwrap_or_else(|| "http://PANEL_HOST:3000".to_string());

    Json(serde_json::json!({
        "ok": true,
        "token": raw_token,
        "env_config": build_node_env_config(&node, &raw_token, &panel_origin),
    }))
    .into_response()
}

/// GET /api/admin/nodes/{id}/config
pub async fn api_admin_node_config(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> impl IntoResponse {
    let Some(node) = db::get_node(&state.db, id).await.ok().flatten() else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({"ok": false, "error": "Node not found"})),
        )
            .into_response();
    };
    let raw_token = match crypto::decrypt(&node.token_enc, &state.db_key) {
        Ok(t) => t,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"ok": false, "error": e.to_string()})),
            )
                .into_response();
        }
    };
    let panel_origin = headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .map(|h| {
            let proto = headers
                .get("x-forwarded-proto")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("http");
            format!("{proto}://{h}")
        })
        .unwrap_or_else(|| "http://PANEL_HOST:3000".to_string());

    Json(serde_json::json!({
        "ok": true,
        "uid": node.uid,
        "connection_mode": node.connection_mode,
        "engine": node.engine,
        "env_config": build_node_env_config(&node, &raw_token, &panel_origin),
    }))
    .into_response()
}

/// POST /api/admin/nodes/{id}/ping — probes `/v1/health` via direct HTTP or active reverse tunnel.
pub async fn api_admin_ping_node(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> impl IntoResponse {
    let Some(node) = db::get_node(&state.db, id).await.ok().flatten() else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({"ok": false, "error": "Node not found"})),
        )
            .into_response();
    };

    match dispatch_node_request(&state.node_tunnels, &state.db_key, &node, "GET", "/v1/health", None).await {
        Ok(resp) if resp.status < 300 => {
            if let Ok(report) = serde_json::from_str::<NodeHealthReport>(&resp.body) {
                let _ = db::record_node_heartbeat(
                    &state.db,
                    node.id,
                    &report.engine,
                    &report.agent_version,
                    &report.runtime_version,
                    &report.os_info,
                    &report.storage_fs,
                    report.memory_mb,
                    report.disk_mb,
                    report.cpu_cores,
                )
                .await;
                return Json(serde_json::json!({"ok": true, "health": report})).into_response();
            }
            let _ = db::set_node_status(&state.db, node.id, "online").await;
            Json(serde_json::json!({"ok": true, "raw": resp.body})).into_response()
        }
        Ok(resp) => {
            let _ = db::set_node_status(&state.db, node.id, "offline").await;
            (
                StatusCode::BAD_GATEWAY,
                Json(serde_json::json!({
                    "ok": false,
                    "error": format!("Node returned HTTP {}: {}", resp.status, resp.body)
                })),
            )
                .into_response()
        }
        Err(e) => {
            let _ = db::set_node_status(&state.db, node.id, "offline").await;
            (
                StatusCode::BAD_GATEWAY,
                Json(serde_json::json!({"ok": false, "error": e.to_string()})),
            )
                .into_response()
        }
    }
}

// ── Blueprints Catalog API ───────────────────────────────────────────────────

/// GET /api/blueprints — list built-in and custom container blueprints.
pub async fn api_list_blueprints(State(state): State<AppState>) -> impl IntoResponse {
    match db::list_blueprints(&state.db).await {
        Ok(blueprints) => Json(serde_json::json!({"ok": true, "blueprints": blueprints})).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({"ok": false, "error": e.to_string()})),
        )
            .into_response(),
    }
}

#[derive(Deserialize)]
pub struct BlueprintBody {
    pub slug: Option<String>,
    pub name: String,
    pub category: Option<String>,
    pub description: Option<String>,
    pub engine_compat: Option<String>,
    pub image: String,
    pub compose_yaml: String,
    pub default_ports: Option<String>,
    pub default_env: Option<String>,
    pub default_cpu: Option<f64>,
    pub default_memory_mb: Option<i64>,
    pub default_disk_limit: Option<String>,
}

/// POST /api/admin/blueprints
pub async fn api_admin_create_blueprint(
    State(state): State<AppState>,
    Json(body): Json<BlueprintBody>,
) -> impl IntoResponse {
    let name = body.name.trim();
    let image = body.image.trim();
    if name.is_empty() || image.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"ok": false, "error": "Name and image are required"})),
        )
            .into_response();
    }
    let slug = body
        .slug
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .unwrap_or_else(|| {
            name.to_ascii_lowercase()
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
                .collect::<String>()
                .trim_matches('-')
                .to_string()
        });

    let compat = match body.engine_compat.as_deref().unwrap_or("both") {
        "docker" => "docker",
        "podman" => "podman",
        _ => "both",
    };

    match db::create_blueprint(
        &state.db,
        &slug,
        name,
        body.category.as_deref().unwrap_or("utility"),
        body.description.as_deref().unwrap_or(""),
        compat,
        image,
        &body.compose_yaml,
        body.default_ports.as_deref().unwrap_or(""),
        body.default_env.as_deref().unwrap_or(""),
        body.default_cpu.unwrap_or(1.0),
        body.default_memory_mb.unwrap_or(512),
        body.default_disk_limit.as_deref().unwrap_or(""),
    )
    .await
    {
        Ok(id) => Json(serde_json::json!({"ok": true, "id": id, "slug": slug})).into_response(),
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"ok": false, "error": e.to_string()})),
        )
            .into_response(),
    }
}

/// POST /api/admin/blueprints/{id}/update
pub async fn api_admin_update_blueprint(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<BlueprintBody>,
) -> impl IntoResponse {
    let compat = match body.engine_compat.as_deref().unwrap_or("both") {
        "docker" => "docker",
        "podman" => "podman",
        _ => "both",
    };
    match db::update_blueprint(
        &state.db,
        id,
        body.name.trim(),
        body.category.as_deref().unwrap_or("utility"),
        body.description.as_deref().unwrap_or(""),
        compat,
        body.image.trim(),
        &body.compose_yaml,
        body.default_ports.as_deref().unwrap_or(""),
        body.default_env.as_deref().unwrap_or(""),
        body.default_cpu.unwrap_or(1.0),
        body.default_memory_mb.unwrap_or(512),
        body.default_disk_limit.as_deref().unwrap_or(""),
    )
    .await
    {
        Ok(()) => Json(serde_json::json!({"ok": true})).into_response(),
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"ok": false, "error": e.to_string()})),
        )
            .into_response(),
    }
}

/// POST /api/admin/blueprints/{id}/delete
pub async fn api_admin_delete_blueprint(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> impl IntoResponse {
    match db::delete_blueprint(&state.db, id).await {
        Ok(()) => Json(serde_json::json!({"ok": true})).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({"ok": false, "error": e.to_string()})),
        )
            .into_response(),
    }
}

/// GET /api/blueprints/{id}/export — download blueprint YAML definition.
pub async fn api_export_blueprint(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> impl IntoResponse {
    let Some(bp) = db::get_blueprint(&state.db, id).await.ok().flatten() else {
        return (StatusCode::NOT_FOUND, "Blueprint not found").into_response();
    };
    let doc = format!(
        "# Yunexal Blueprint: {}\n# Category: {} | Engine: {}\n# Description: {}\n{}\n",
        bp.name, bp.category, bp.engine_compat, bp.description, bp.compose_yaml
    );
    let disp = format!("attachment; filename=\"{}.yml\"", bp.slug);
    (
        [
            (header::CONTENT_TYPE, "text/yaml; charset=utf-8".to_string()),
            (header::CONTENT_DISPOSITION, disp),
        ],
        doc,
    )
        .into_response()
}
