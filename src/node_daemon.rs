use anyhow::{Context, Result};
use axum::{
    body::Body,
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        Path, Query, Request, State,
    },
    http::{header, HeaderMap, Method, StatusCode},
    middleware,
    response::IntoResponse,
    routing::{get, post},
    Json, Router,
};
use bollard::Docker;
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::time::Duration;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::Message as WsMsg;
use tower::ServiceExt;
use tracing::{error, info, warn};

use crate::compose::ComposeService;
use crate::docker;
use crate::nodes::TunnelFrame;
use crate::path_guard::{constant_time_eq, resolve_confined_path};
use crate::runtime::{ContainerEngine, RuntimeHandle};

#[derive(Clone)]
pub struct NodeDaemonState {
    pub uid: String,
    pub token: String,
    pub engine: ContainerEngine,
    pub socket_path: String,
    pub data_dir: PathBuf,
    pub storage_fs: String,
    pub docker: Docker,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct NodeHealthReport {
    pub ok: bool,
    pub uid: String,
    pub engine: String,
    pub socket: String,
    pub agent_version: String,
    pub runtime_version: String,
    pub os_info: String,
    pub storage_fs: String,
    pub memory_mb: i64,
    pub disk_mb: i64,
    pub cpu_cores: i64,
    pub containers_total: usize,
    pub containers_running: usize,
}

pub fn detect_storage_fs(path: &std::path::Path) -> String {
    let probe = if path.exists() {
        path
    } else {
        path.parent().unwrap_or_else(|| std::path::Path::new("/"))
    };
    if let Ok(out) = std::process::Command::new("findmnt")
        .args(["-n", "-T", &probe.to_string_lossy(), "-o", "FSTYPE,OPTIONS"])
        .output()
    {
        if out.status.success() {
            let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !text.is_empty() {
                let mut parts = text.split_whitespace();
                let fstype = parts.next().unwrap_or("");
                let opts = parts.next().unwrap_or("");
                if opts.contains("prjquota") || opts.contains("pquota") {
                    return format!("{}+quota", fstype);
                }
                if !fstype.is_empty() {
                    return fstype.to_string();
                }
            }
        }
    }
    "ext4".to_string()
}

pub fn detect_disk_total_mb(path: &std::path::Path) -> i64 {
    let probe = if path.exists() {
        path
    } else {
        path.parent().unwrap_or_else(|| std::path::Path::new("/"))
    };
    if let Ok(out) = std::process::Command::new("df")
        .args(["-BM", "--output=size", &probe.to_string_lossy()])
        .output()
    {
        if out.status.success() {
            let txt = String::from_utf8_lossy(&out.stdout);
            if let Some(line) = txt.lines().nth(1) {
                if let Ok(mb) = line.trim().trim_end_matches('M').parse::<i64>() {
                    return mb;
                }
            }
        }
    }
    0
}

pub async fn collect_health(state: &NodeDaemonState) -> NodeHealthReport {
    let ver = state.docker.version().await.ok();
    let info = state.docker.info().await.ok();
    let containers = docker::list_containers(&state.docker).await.unwrap_or_default();

    let runtime_version = ver
        .as_ref()
        .and_then(|v| v.version.clone())
        .unwrap_or_else(|| "unknown".to_string());
    let os_info = info
        .as_ref()
        .and_then(|i| i.operating_system.clone())
        .unwrap_or_else(|| std::env::consts::OS.to_string());
    let memory_mb = info
        .as_ref()
        .and_then(|i| i.mem_total)
        .map(|b| b / (1024 * 1024))
        .unwrap_or(0);
    let cpu_cores = info.as_ref().and_then(|i| i.ncpu).unwrap_or(0);
    let disk_mb = detect_disk_total_mb(&state.data_dir);
    let running = containers.iter().filter(|c| c.state == "running").count();

    NodeHealthReport {
        ok: true,
        uid: state.uid.clone(),
        engine: state.engine.as_str().to_string(),
        socket: state.socket_path.clone(),
        agent_version: env!("CARGO_PKG_VERSION").to_string(),
        runtime_version,
        os_info,
        storage_fs: state.storage_fs.clone(),
        memory_mb,
        disk_mb,
        cpu_cores,
        containers_total: containers.len(),
        containers_running: running,
    }
}

async fn require_node_token(
    State(state): State<NodeDaemonState>,
    headers: HeaderMap,
    req: Request,
    next: middleware::Next,
) -> impl IntoResponse {
    // Internal tunnel RPC bypasses bearer check by setting this marker header only inside
    // `execute_tunnel_rpc`, never exposed to untrusted external sockets because direct callers
    // still require Bearer auth unless stripped. To keep zero trust ambiguity, we ALWAYS attach
    // the real Bearer token in `execute_tunnel_rpc`.
    let provided = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer ").or_else(|| v.strip_prefix("bearer ")))
        .or_else(|| headers.get("x-node-token").and_then(|v| v.to_str().ok()))
        .unwrap_or("");

    if provided.is_empty() || !constant_time_eq(provided.as_bytes(), state.token.as_bytes()) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({"ok": false, "error": "Invalid node token"})),
        )
            .into_response();
    }

    next.run(req).await
}

async fn v1_health(State(state): State<NodeDaemonState>) -> impl IntoResponse {
    Json(collect_health(&state).await)
}

async fn v1_list_containers(State(state): State<NodeDaemonState>) -> impl IntoResponse {
    match docker::list_containers(&state.docker).await {
        Ok(list) => Json(serde_json::json!({
            "ok": true,
            "engine": state.engine.as_str(),
            "containers": list,
        }))
        .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({"ok": false, "error": e.to_string()})),
        )
            .into_response(),
    }
}

#[derive(Deserialize)]
struct CreateContainerPayload {
    name: String,
    image: String,
    config: String,
}

async fn v1_create_container(
    State(state): State<NodeDaemonState>,
    Json(payload): Json<CreateContainerPayload>,
) -> impl IntoResponse {
    let mut service: ComposeService = match serde_yaml::from_str(&payload.config) {
        Ok(s) => s,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({"ok": false, "error": format!("Invalid YAML config: {e}")})),
            )
                .into_response();
        }
    };

    // Strip any host bind mounts to prevent privilege escalation over remote RPC.
    service.volumes = None;

    let safe_name: String = payload
        .name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        .collect();
    if safe_name.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"ok": false, "error": "Invalid container name"})),
        )
            .into_response();
    }

    let vol_dir = state.data_dir.join(&safe_name);
    if let Err(e) = tokio::fs::create_dir_all(&vol_dir).await {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({"ok": false, "error": format!("Create data dir: {e}")})),
        )
            .into_response();
    }

    let mut cfg = service.to_container_config(Some(payload.image.trim().to_string()));
    let mut hc = cfg.host_config.unwrap_or_default();
    hc.binds = Some(vec![format!("{}:/data", vol_dir.display())]);
    cfg.host_config = Some(hc);

    let mut labels = cfg.labels.unwrap_or_default();
    labels.insert("yunexal.managed".to_string(), "true".to_string());
    labels.insert("yunexal.node_uid".to_string(), state.uid.clone());
    labels.insert("yunexal.engine".to_string(), state.engine.as_str().to_string());
    cfg.labels = Some(labels);

    // Pull image if absent locally
    if docker::get_image_info(&state.docker, payload.image.trim()).await.is_err() {
        if let Err(e) = docker::ensure_image(&state.docker, payload.image.trim()).await {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({"ok": false, "error": format!("Image pull failed: {e}")})),
            )
                .into_response();
        }
    }

    match docker::create_container(&state.docker, &safe_name, cfg).await {
        Ok(cid) => {
            let _ = docker::start_container(&state.docker, &cid).await;
            Json(serde_json::json!({
                "ok": true,
                "container_id": cid,
                "engine": state.engine.as_str(),
            }))
            .into_response()
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({"ok": false, "error": e.to_string()})),
        )
            .into_response(),
    }
}

async fn v1_power(
    State(state): State<NodeDaemonState>,
    Path((cid, action)): Path<(String, String)>,
) -> impl IntoResponse {
    let res = match action.as_str() {
        "start" => docker::start_container(&state.docker, &cid).await,
        "stop" => docker::stop_container(&state.docker, &cid).await,
        "restart" => {
            let _ = docker::stop_container(&state.docker, &cid).await;
            docker::start_container(&state.docker, &cid).await
        }
        "kill" => docker::kill_container(&state.docker, &cid).await,
        "delete" => docker::remove_container(&state.docker, &cid).await,
        _ => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({"ok": false, "error": "Unsupported action"})),
            )
                .into_response();
        }
    };

    match res {
        Ok(()) => {
            let (st, status) = if action == "delete" {
                ("deleted".to_string(), "Deleted".to_string())
            } else {
                docker::get_container(&state.docker, &cid)
                    .await
                    .map(|c| (c.state, c.status))
                    .unwrap_or_else(|_| ("unknown".to_string(), "Unknown".to_string()))
            };
            Json(serde_json::json!({"ok": true, "state": st, "status": status})).into_response()
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({"ok": false, "error": e.to_string()})),
        )
            .into_response(),
    }
}

async fn v1_stats(
    State(state): State<NodeDaemonState>,
    Path(cid): Path<String>,
) -> impl IntoResponse {
    let (st, status) = docker::get_container(&state.docker, &cid)
        .await
        .map(|c| (c.state, c.status))
        .unwrap_or_else(|_| ("unknown".to_string(), "Unknown".to_string()));
    let metrics = docker::get_container_stats_raw(&state.docker, &cid)
        .await
        .unwrap_or_default();
    Json(serde_json::json!({
        "ok": true,
        "state": st,
        "status": status,
        "cpu": metrics.cpu_usage,
        "ram": metrics.ram_usage,
        "ram_limit": metrics.ram_limit,
        "rx": metrics.net_rx,
        "tx": metrics.net_tx,
        "blk_read": metrics.blk_read,
        "blk_write": metrics.blk_write,
    }))
}

async fn v1_console_ws(
    State(state): State<NodeDaemonState>,
    Path(cid): Path<String>,
    ws: WebSocketUpgrade,
) -> impl IntoResponse {
    ws.on_upgrade(move |socket| handle_node_console_ws(socket, state, cid))
}

async fn handle_node_console_ws(mut socket: WebSocket, state: NodeDaemonState, cid: String) {
    let (mut output, mut input) = match docker::attach_container(&state.docker, &cid).await {
        Ok(res) => res,
        Err(e) => {
            let _ = socket
                .send(Message::Text(format!("\r\n[node attach error: {e}]\r\n").into()))
                .await;
            return;
        }
    };

    let (mut ws_tx, mut ws_rx) = socket.split();

    let read_task = tokio::spawn(async move {
        while let Some(Ok(chunk)) = output.next().await {
            let text = chunk.to_string();
            if ws_tx.send(Message::Text(text.into())).await.is_err() {
                break;
            }
        }
    });

    while let Some(Ok(msg)) = ws_rx.next().await {
        match msg {
            Message::Text(t) => {
                use tokio::io::AsyncWriteExt;
                if input.write_all(t.as_bytes()).await.is_err() {
                    break;
                }
            }
            Message::Binary(b) => {
                use tokio::io::AsyncWriteExt;
                if input.write_all(&b).await.is_err() {
                    break;
                }
            }
            Message::Close(_) => break,
            _ => {}
        }
    }

    read_task.abort();
}

async fn v1_list_images(State(state): State<NodeDaemonState>) -> impl IntoResponse {
    match docker::list_docker_images(&state.docker).await {
        Ok(images) => Json(serde_json::json!({"ok": true, "images": images})).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({"ok": false, "error": e.to_string()})),
        )
            .into_response(),
    }
}

#[derive(Deserialize)]
struct PullImageBody {
    image: String,
}

async fn v1_pull_image(
    State(state): State<NodeDaemonState>,
    Json(body): Json<PullImageBody>,
) -> impl IntoResponse {
    match docker::ensure_image(&state.docker, body.image.trim()).await {
        Ok(()) => Json(serde_json::json!({"ok": true})).into_response(),
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"ok": false, "error": e.to_string()})),
        )
            .into_response(),
    }
}

#[derive(Deserialize)]
struct FileQuery {
    container: String,
    path: Option<String>,
}

async fn v1_list_files(
    State(state): State<NodeDaemonState>,
    Query(q): Query<FileQuery>,
) -> impl IntoResponse {
    let base = state.data_dir.join(
        q.container
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
            .collect::<String>(),
    );
    let rel = q.path.unwrap_or_else(|| "/".to_string());
    let Some(target) = resolve_confined_path(&base, &rel, false) else {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"ok": false, "error": "Invalid path"})),
        )
            .into_response();
    };

    let mut entries = Vec::new();
    if let Ok(mut rd) = tokio::fs::read_dir(&target).await {
        while let Ok(Some(ent)) = rd.next_entry().await {
            let meta = ent.metadata().await.ok();
            entries.push(serde_json::json!({
                "name": ent.file_name().to_string_lossy(),
                "is_dir": meta.as_ref().map(|m| m.is_dir()).unwrap_or(false),
                "size_bytes": meta.as_ref().map(|m| m.len()).unwrap_or(0),
            }));
        }
    }
    Json(serde_json::json!({"ok": true, "entries": entries})).into_response()
}

pub fn build_node_router(state: NodeDaemonState) -> Router {
    Router::new()
        .route("/v1/health", get(v1_health))
        .route("/v1/containers", get(v1_list_containers).post(v1_create_container))
        .route("/v1/containers/{cid}/{action}", post(v1_power))
        .route("/v1/containers/{cid}/stats", get(v1_stats))
        .route("/v1/containers/{cid}/ws", get(v1_console_ws))
        .route("/v1/images", get(v1_list_images))
        .route("/v1/images/pull", post(v1_pull_image))
        .route("/v1/files", get(v1_list_files))
        .route_layer(middleware::from_fn_with_state(state.clone(), require_node_token))
        .with_state(state)
}

async fn execute_local_rpc(
    router: &Router,
    token: &str,
    method: &str,
    path: &str,
    body: Option<String>,
) -> (u16, String, String) {
    let http_method = Method::from_bytes(method.as_bytes()).unwrap_or(Method::GET);
    let mut builder = Request::builder()
        .method(http_method)
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {token}"));

    let req_body = if let Some(b) = body {
        builder = builder.header(header::CONTENT_TYPE, "application/json");
        Body::from(b)
    } else {
        Body::empty()
    };

    let req = match builder.body(req_body) {
        Ok(r) => r,
        Err(e) => {
            return (
                500,
                "application/json".to_string(),
                serde_json::json!({"ok": false, "error": e.to_string()}).to_string(),
            );
        }
    };

    match router.clone().oneshot(req).await {
        Ok(resp) => {
            let status = resp.status().as_u16();
            let ct = resp
                .headers()
                .get(header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("application/json")
                .to_string();
            let bytes = axum::body::to_bytes(resp.into_body(), 16 * 1024 * 1024)
                .await
                .unwrap_or_default();
            (status, ct, String::from_utf8_lossy(&bytes).to_string())
        }
        Err(e) => (
            500,
            "application/json".to_string(),
            serde_json::json!({"ok": false, "error": e.to_string()}).to_string(),
        ),
    }
}

/// Outbound reverse-tunnel worker: keeps a persistent WebSocket to the panel so nodes
/// behind NAT/CGNAT require zero inbound open ports.
pub async fn run_reverse_tunnel_loop(
    panel_url: String,
    state: NodeDaemonState,
    router: Router,
) {
    let base = panel_url.trim_end_matches('/');
    let ws_url = if let Some(rest) = base.strip_prefix("https://") {
        format!("wss://{rest}/api/nodes/tunnel")
    } else if let Some(rest) = base.strip_prefix("http://") {
        format!("ws://{rest}/api/nodes/tunnel")
    } else {
        format!("ws://{base}/api/nodes/tunnel")
    };

    let mut backoff = 2u64;
    loop {
        info!("Connecting outbound reverse tunnel to {}", ws_url);
        let req_res = ws_url.as_str().into_client_request().map(|mut req| {
            let headers = req.headers_mut();
            if let Ok(v) = format!("Bearer {}", state.token).parse() {
                headers.insert("Authorization", v);
            }
            if let Ok(v) = state.uid.parse() {
                headers.insert("X-Node-UID", v);
            }
            req
        });

        let req = match req_res {
            Ok(r) => r,
            Err(e) => {
                error!("Invalid reverse-tunnel URL {}: {}", ws_url, e);
                tokio::time::sleep(Duration::from_secs(10)).await;
                continue;
            }
        };

        match tokio_tungstenite::connect_async(req).await {
            Ok((ws_stream, _)) => {
                info!("Reverse tunnel connected to panel ({})", ws_url);
                backoff = 2;
                let (mut ws_tx, mut ws_rx) = ws_stream.split();
                let (out_tx, mut out_rx) = tokio::sync::mpsc::unbounded_channel::<WsMsg>();

                let send_task = tokio::spawn(async move {
                    while let Some(msg) = out_rx.recv().await {
                        if ws_tx.send(msg).await.is_err() {
                            break;
                        }
                    }
                });

                // Periodic heartbeat task
                let hb_state = state.clone();
                let hb_tx = out_tx.clone();
                let hb_task = tokio::spawn(async move {
                    loop {
                        let report = collect_health(&hb_state).await;
                        let frame = TunnelFrame::Heartbeat {
                            engine: report.engine,
                            agent_version: report.agent_version,
                            runtime_version: report.runtime_version,
                            os_info: report.os_info,
                            storage_fs: report.storage_fs,
                            memory_mb: report.memory_mb,
                            disk_mb: report.disk_mb,
                            cpu_cores: report.cpu_cores,
                        };
                        if let Ok(json) = serde_json::to_string(&frame) {
                            if hb_tx.send(WsMsg::Text(json.into())).is_err() {
                                break;
                            }
                        }
                        tokio::time::sleep(Duration::from_secs(10)).await;
                    }
                });

                while let Some(Ok(msg)) = ws_rx.next().await {
                    match msg {
                        WsMsg::Text(text) => {
                            if let Ok(frame) = serde_json::from_str::<TunnelFrame>(&text) {
                                match frame {
                                    TunnelFrame::Request {
                                        id,
                                        method,
                                        path,
                                        body,
                                    } => {
                                        let r = router.clone();
                                        let tok = state.token.clone();
                                        let tx = out_tx.clone();
                                        tokio::spawn(async move {
                                            let (status, content_type, resp_body) =
                                                execute_local_rpc(&r, &tok, &method, &path, body)
                                                    .await;
                                            let resp = TunnelFrame::Response {
                                                id,
                                                status,
                                                content_type,
                                                body: resp_body,
                                            };
                                            if let Ok(json) = serde_json::to_string(&resp) {
                                                let _ = tx.send(WsMsg::Text(json.into()));
                                            }
                                        });
                                    }
                                    TunnelFrame::Ping => {
                                        if let Ok(json) = serde_json::to_string(&TunnelFrame::Pong) {
                                            let _ = out_tx.send(WsMsg::Text(json.into()));
                                        }
                                    }
                                    _ => {}
                                }
                            }
                        }
                        WsMsg::Close(_) => break,
                        _ => {}
                    }
                }

                hb_task.abort();
                send_task.abort();
                warn!("Reverse tunnel disconnected from panel; reconnecting in {}s", backoff);
            }
            Err(e) => {
                warn!("Reverse tunnel connection failed: {} (retry in {}s)", e, backoff);
            }
        }

        tokio::time::sleep(Duration::from_secs(backoff)).await;
        backoff = (backoff * 2).min(30);
    }
}

/// Periodic HTTP heartbeat worker for direct-mode nodes.
pub async fn run_direct_heartbeat_loop(panel_url: String, state: NodeDaemonState) {
    let endpoint = format!("{}/api/nodes/heartbeat", panel_url.trim_end_matches('/'));
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .unwrap_or_default();

    loop {
        let report = collect_health(&state).await;
        let res = client
            .post(&endpoint)
            .header("Authorization", format!("Bearer {}", state.token))
            .header("X-Node-UID", &state.uid)
            .json(&report)
            .send()
            .await;

        if let Err(e) = res {
            warn!("Heartbeat POST {} failed: {}", endpoint, e);
        }
        tokio::time::sleep(Duration::from_secs(15)).await;
    }
}

pub fn make_daemon_state(
    uid: String,
    token: String,
    data_dir: PathBuf,
    rt: RuntimeHandle,
) -> Result<NodeDaemonState> {
    std::fs::create_dir_all(&data_dir)
        .with_context(|| format!("Failed to create NODE_DATA_DIR '{}'", data_dir.display()))?;
    let storage_fs = std::env::var("NODE_STORAGE_FS")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| detect_storage_fs(&data_dir));

    Ok(NodeDaemonState {
        uid,
        token,
        engine: rt.engine,
        socket_path: rt.socket_path,
        data_dir,
        storage_fs,
        docker: rt.client,
    })
}
