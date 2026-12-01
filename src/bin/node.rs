use anyhow::{Context, Result};
use std::path::PathBuf;
use tracing::info;
use yunexal_panel::{node_daemon, runtime};

#[tokio::main]
async fn main() -> Result<()> {
    dotenvy::dotenv().ok();

    tracing_subscriber::fmt()
        .with_env_filter(
            std::env::var("RUST_LOG").unwrap_or_else(|_| "yunexal_node=info,yunexal_panel=info".into()),
        )
        .init();

    let node_uid = std::env::var("NODE_UID")
        .context("NODE_UID is required (copy from Yunexal Panel -> Admin -> Nodes)")?;
    let node_token = std::env::var("NODE_TOKEN")
        .context("NODE_TOKEN is required (copy from Yunexal Panel -> Admin -> Nodes)")?;
    let listen_addr = std::env::var("NODE_LISTEN").unwrap_or_else(|_| "0.0.0.0:8443".to_string());
    let panel_url = std::env::var("PANEL_URL").unwrap_or_default();
    let conn_mode = std::env::var("NODE_CONNECTION_MODE")
        .unwrap_or_else(|_| "direct".to_string())
        .to_ascii_lowercase();
    let data_dir = PathBuf::from(
        std::env::var("NODE_DATA_DIR").unwrap_or_else(|_| "/var/lib/yunexal/volumes".to_string()),
    );

    info!(
        "Starting Yunexal Node daemon v{} (uid={}, mode={})",
        env!("CARGO_PKG_VERSION"),
        node_uid,
        conn_mode
    );

    let rt = runtime::connect_runtime(false)
        .await
        .context("Container engine init failed (start Docker or Podman socket first)")?;

    info!(
        "Attached container engine: {} ({})",
        rt.engine.display_name(),
        rt.socket_path
    );

    let state = node_daemon::make_daemon_state(node_uid, node_token, data_dir, rt)?;
    let router = node_daemon::build_node_router(state.clone());

    if !panel_url.trim().is_empty() {
        if conn_mode == "tunnel" || conn_mode == "both" {
            let p_url = panel_url.clone();
            let t_state = state.clone();
            let t_router = router.clone();
            tokio::spawn(async move {
                node_daemon::run_reverse_tunnel_loop(p_url, t_state, t_router).await;
            });
        } else {
            let p_url = panel_url.clone();
            let h_state = state.clone();
            tokio::spawn(async move {
                node_daemon::run_direct_heartbeat_loop(p_url, h_state).await;
            });
        }
    }

    if conn_mode == "tunnel" {
        info!("Running in outbound reverse-tunnel-only mode (no inbound HTTP port opened).");
        tokio::signal::ctrl_c().await?;
        return Ok(());
    }

    let listener = tokio::net::TcpListener::bind(&listen_addr)
        .await
        .with_context(|| format!("Failed to bind NODE_LISTEN '{}'", listen_addr))?;
    info!("Yunexal Node API listening on http://{}", listen_addr);

    axum::serve(listener, router).await?;
    Ok(())
}
