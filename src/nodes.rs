use anyhow::{anyhow, Context, Result};
use dashmap::DashMap;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};

use crate::crypto;
use crate::db::NodeRecord;

/// JSON frame exchanged between Panel and `yunexal-node` over the outbound reverse WebSocket tunnel.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum TunnelFrame {
    Heartbeat {
        engine: String,
        agent_version: String,
        runtime_version: String,
        os_info: String,
        storage_fs: String,
        memory_mb: i64,
        disk_mb: i64,
        cpu_cores: i64,
    },
    Request {
        id: String,
        method: String,
        path: String,
        body: Option<String>,
    },
    Response {
        id: String,
        status: u16,
        content_type: String,
        body: String,
    },
    Ping,
    Pong,
}

#[derive(Debug, Clone)]
pub struct NodeRpcResponse {
    pub status: u16,
    pub content_type: String,
    pub body: String,
}

/// Tracks active outbound reverse-tunnel WebSocket connections from remote `yunexal-node` daemons.
#[derive(Clone, Default)]
pub struct NodeTunnelRegistry {
    senders: Arc<DashMap<i64, mpsc::UnboundedSender<TunnelFrame>>>,
    pending: Arc<DashMap<String, oneshot::Sender<NodeRpcResponse>>>,
}

impl NodeTunnelRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&self, node_id: i64, tx: mpsc::UnboundedSender<TunnelFrame>) {
        self.senders.insert(node_id, tx);
    }

    pub fn unregister(&self, node_id: i64) {
        self.senders.remove(&node_id);
    }

    pub fn is_connected(&self, node_id: i64) -> bool {
        self.senders.contains_key(&node_id)
    }

    pub fn connected_count(&self) -> usize {
        self.senders.len()
    }

    pub fn complete_response(&self, id: &str, resp: NodeRpcResponse) {
        if let Some((_, tx)) = self.pending.remove(id) {
            let _ = tx.send(resp);
        }
    }

    pub async fn call(
        &self,
        node_id: i64,
        method: &str,
        path: &str,
        body: Option<String>,
    ) -> Result<NodeRpcResponse> {
        let tx = self
            .senders
            .get(&node_id)
            .map(|r| r.value().clone())
            .ok_or_else(|| anyhow!("Node #{node_id} reverse tunnel is not connected"))?;

        let req_id = format!(
            "rpc_{:x}_{:x}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0),
            rand::random::<u32>()
        );

        let (resp_tx, resp_rx) = oneshot::channel();
        self.pending.insert(req_id.clone(), resp_tx);

        if tx
            .send(TunnelFrame::Request {
                id: req_id.clone(),
                method: method.to_uppercase(),
                path: path.to_string(),
                body,
            })
            .is_err()
        {
            self.pending.remove(&req_id);
            self.senders.remove(&node_id);
            return Err(anyhow!("Node #{node_id} tunnel closed while sending request"));
        }

        match tokio::time::timeout(Duration::from_secs(30), resp_rx).await {
            Ok(Ok(resp)) => Ok(resp),
            Ok(Err(_)) => {
                self.pending.remove(&req_id);
                Err(anyhow!("Node #{node_id} closed before answering RPC"))
            }
            Err(_) => {
                self.pending.remove(&req_id);
                Err(anyhow!("Timed out waiting for node #{node_id} RPC response"))
            }
        }
    }
}

/// Dispatch an HTTP API call to a node via its active outbound reverse tunnel (if connected)
/// or directly to `{scheme}://{fqdn}:{daemon_port}{path}`.
pub async fn dispatch_node_request(
    tunnels: &NodeTunnelRegistry,
    db_key: &[u8; 32],
    node: &NodeRecord,
    method: &str,
    path: &str,
    json_body: Option<serde_json::Value>,
) -> Result<NodeRpcResponse> {
    let body_str = json_body.as_ref().map(|v| v.to_string());

    if tunnels.is_connected(node.id) {
        return tunnels.call(node.id, method, path, body_str).await;
    }

    if node.connection_mode == "tunnel" {
        return Err(anyhow!(
            "Node '{}' uses reverse-tunnel mode and is currently disconnected",
            node.name
        ));
    }

    if node.fqdn.trim().is_empty() {
        return Err(anyhow!(
            "Node '{}' has no FQDN/IP configured for direct connection",
            node.name
        ));
    }

    let token = crypto::decrypt(&node.token_enc, db_key)
        .context("Failed to decrypt node bearer token")?;

    let scheme = if node.scheme == "https" { "https" } else { "http" };
    let url = format!("{}://{}:{}{}", scheme, node.fqdn.trim(), node.daemon_port, path);

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
        .context("Failed to build node HTTP client")?;

    let req_method = reqwest::Method::from_bytes(method.as_bytes())
        .unwrap_or(reqwest::Method::GET);

    let mut req = client
        .request(req_method, &url)
        .header("Authorization", format!("Bearer {}", token))
        .header("Accept", "application/json");

    if let Some(b) = body_str {
        req = req
            .header("Content-Type", "application/json")
            .body(b);
    }

    let resp = req
        .send()
        .await
        .with_context(|| format!("Failed to reach node '{}' at {}", node.name, url))?;

    let status = resp.status().as_u16();
    let content_type = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("application/json")
        .to_string();
    let body = resp.text().await.unwrap_or_default();

    Ok(NodeRpcResponse {
        status,
        content_type,
        body,
    })
}
