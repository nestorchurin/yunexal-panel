use anyhow::{Context, Result};
use bollard::Docker;
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::OnceLock;
use tracing::{info, warn};

/// Supported container runtime engines.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ContainerEngine {
    Docker,
    Podman,
}

impl ContainerEngine {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Docker => "docker",
            Self::Podman => "podman",
        }
    }

    pub fn cli_bin(&self) -> &'static str {
        match self {
            Self::Docker => "docker",
            Self::Podman => "podman",
        }
    }

    pub fn display_name(&self) -> &'static str {
        match self {
            Self::Docker => "Docker",
            Self::Podman => "Podman",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "docker" => Some(Self::Docker),
            "podman" => Some(Self::Podman),
            _ => None,
        }
    }
}

/// Operating mode of this `yunexal-panel` instance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PanelMode {
    /// Monolithic single-host panel talking directly to local Docker or Podman (can still manage remote nodes).
    Lite,
    /// Pure control plane: no local container engine required, manages remote `yunexal-node` daemons.
    Panel,
    /// Full stack on one host: control plane + local `yunexal-node` daemon + remote nodes.
    Hybrid,
}

impl PanelMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Lite => "lite",
            Self::Panel => "panel",
            Self::Hybrid => "hybrid",
        }
    }

    pub fn from_env() -> Self {
        match std::env::var("PANEL_MODE")
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase()
            .as_str()
        {
            "panel" | "control-plane" | "panel-only" => Self::Panel,
            "hybrid" | "panel+node" | "full" => Self::Hybrid,
            _ => Self::Lite,
        }
    }
}

#[derive(Debug, Clone)]
pub struct RuntimeHandle {
    pub engine: ContainerEngine,
    pub socket_path: String,
    pub client: Docker,
    pub available: bool,
}

static ACTIVE_ENGINE: OnceLock<ContainerEngine> = OnceLock::new();
static ACTIVE_SOCKET: OnceLock<String> = OnceLock::new();

/// Register the process-wide container runtime choice.
pub fn set_active_runtime(engine: ContainerEngine, socket: String) {
    let _ = ACTIVE_ENGINE.set(engine);
    let _ = ACTIVE_SOCKET.set(socket);
}

/// Active container engine for this process (defaults to Docker if unset).
pub fn active_engine() -> ContainerEngine {
    *ACTIVE_ENGINE.get().unwrap_or(&ContainerEngine::Docker)
}

/// CLI executable matching the active container runtime (`"docker"` or `"podman"`).
pub fn cli_binary() -> &'static str {
    active_engine().cli_bin()
}

/// Active container socket path.
pub fn active_socket() -> String {
    ACTIVE_SOCKET
        .get()
        .cloned()
        .unwrap_or_else(|| "/var/run/docker.sock".to_string())
}

fn candidate_podman_sockets() -> Vec<String> {
    let mut out = vec![
        "/run/podman/podman.sock".to_string(),
        "/var/run/podman/podman.sock".to_string(),
    ];
    if let Ok(xdg) = std::env::var("XDG_RUNTIME_DIR") {
        if !xdg.trim().is_empty() {
            out.push(format!("{}/podman/podman.sock", xdg.trim_end_matches('/')));
        }
    }
    out
}

fn candidate_docker_sockets() -> Vec<String> {
    vec![
        "/var/run/docker.sock".to_string(),
        "/run/docker.sock".to_string(),
    ]
}

fn connect_unix_socket(socket_path: &str) -> Result<Docker> {
    let clean = socket_path
        .strip_prefix("unix://")
        .unwrap_or(socket_path);
    Docker::connect_with_unix(clean, 120, bollard::API_DEFAULT_VERSION)
        .with_context(|| format!("Failed to connect to container socket '{}'", clean))
}

/// Creates a disconnected dummy Bollard client for `PANEL_MODE=panel` (control-plane only hosts
/// with no local Docker/Podman installed).
pub fn dummy_client() -> Docker {
    Docker::connect_with_http("http://127.0.0.1:1", 1, bollard::API_DEFAULT_VERSION)
        .expect("construct inert bollard client")
}

/// Connect to the configured or auto-detected container engine (Docker or Podman).
///
/// Environment variables:
/// - `CONTAINER_ENGINE`: `docker` | `podman` | `auto` (default `auto`)
/// - `CONTAINER_SOCKET` / `DOCKER_HOST`: explicit Unix socket path (e.g. `/run/podman/podman.sock`)
pub async fn connect_runtime(allow_missing: bool) -> Result<RuntimeHandle> {
    let explicit_engine = std::env::var("CONTAINER_ENGINE").ok();
    let explicit_socket = std::env::var("CONTAINER_SOCKET")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            std::env::var("DOCKER_HOST")
                .ok()
                .filter(|s| s.starts_with("unix://"))
        });

    let requested = explicit_engine
        .as_deref()
        .and_then(ContainerEngine::parse);

    // 1. Explicit socket override
    if let Some(sock) = explicit_socket {
        let clean = sock.strip_prefix("unix://").unwrap_or(&sock).to_string();
        let engine = requested.unwrap_or_else(|| {
            if clean.contains("podman") {
                ContainerEngine::Podman
            } else {
                ContainerEngine::Docker
            }
        });
        match connect_unix_socket(&clean) {
            Ok(client) => {
                let reachable = client.ping().await.is_ok();
                set_active_runtime(engine, clean.clone());
                info!(
                    "Container runtime initialized: engine={} socket={} reachable={}",
                    engine.as_str(),
                    clean,
                    reachable
                );
                return Ok(RuntimeHandle {
                    engine,
                    socket_path: clean,
                    client,
                    available: reachable,
                });
            }
            Err(e) if !allow_missing => return Err(e),
            Err(e) => warn!("Explicit container socket failed ({}): {}", clean, e),
        }
    }

    // 2. Build ordered probe list based on requested engine
    let probes: Vec<(ContainerEngine, String)> = match requested {
        Some(ContainerEngine::Podman) => candidate_podman_sockets()
            .into_iter()
            .map(|s| (ContainerEngine::Podman, s))
            .collect(),
        Some(ContainerEngine::Docker) => candidate_docker_sockets()
            .into_iter()
            .map(|s| (ContainerEngine::Docker, s))
            .collect(),
        None => {
            let mut v: Vec<(ContainerEngine, String)> = candidate_docker_sockets()
                .into_iter()
                .map(|s| (ContainerEngine::Docker, s))
                .collect();
            v.extend(
                candidate_podman_sockets()
                    .into_iter()
                    .map(|s| (ContainerEngine::Podman, s)),
            );
            v
        }
    };

    for (engine, sock) in &probes {
        if Path::new(sock).exists() {
            if let Ok(client) = connect_unix_socket(sock) {
                let reachable = client.ping().await.is_ok();
                if reachable {
                    set_active_runtime(*engine, sock.clone());
                    info!(
                        "Container runtime detected: engine={} socket={}",
                        engine.as_str(),
                        sock
                    );
                    return Ok(RuntimeHandle {
                        engine: *engine,
                        socket_path: sock.clone(),
                        client,
                        available: true,
                    });
                }
            }
        }
    }

    // Fallback to bollard default if Docker requested or auto
    if requested != Some(ContainerEngine::Podman) {
        if let Ok(client) = Docker::connect_with_socket_defaults() {
            let reachable = client.ping().await.is_ok();
            if reachable {
                set_active_runtime(ContainerEngine::Docker, "/var/run/docker.sock".to_string());
                return Ok(RuntimeHandle {
                    engine: ContainerEngine::Docker,
                    socket_path: "/var/run/docker.sock".to_string(),
                    client,
                    available: true,
                });
            }
        }
    }

    if allow_missing {
        let fallback_engine = requested.unwrap_or(ContainerEngine::Docker);
        let fallback_sock = probes
            .first()
            .map(|(_, s)| s.clone())
            .unwrap_or_else(|| "/var/run/docker.sock".to_string());
        set_active_runtime(fallback_engine, fallback_sock.clone());
        warn!(
            "No local container engine socket reachable; starting in control-plane mode (engine={}).",
            fallback_engine.as_str()
        );
        return Ok(RuntimeHandle {
            engine: fallback_engine,
            socket_path: fallback_sock,
            client: dummy_client(),
            available: false,
        });
    }

    anyhow::bail!(
        "No reachable container engine socket found. Start Docker (/var/run/docker.sock) or Podman (/run/podman/podman.sock), or set PANEL_MODE=panel for control-plane-only operation."
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn engine_parsing_and_cli_names() {
        assert_eq!(ContainerEngine::parse("docker"), Some(ContainerEngine::Docker));
        assert_eq!(ContainerEngine::parse("Podman"), Some(ContainerEngine::Podman));
        assert_eq!(ContainerEngine::parse("unknown"), None);
        assert_eq!(ContainerEngine::Docker.cli_bin(), "docker");
        assert_eq!(ContainerEngine::Podman.cli_bin(), "podman");
    }
}
