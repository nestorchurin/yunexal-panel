use anyhow::{Context, Result};
use bollard::Docker;

// ── Bandwidth limiting via Linux tc ──────────────────────────────────────────

/// Path to the file that persists the bandwidth limit for a container.
fn bw_file_path(full_id: &str) -> std::path::PathBuf {
    let cwd = std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."));
    cwd.join("bw").join(full_id)
}

/// Returns the stored bandwidth limit in Mbit/s, or `None` for unlimited.
pub async fn get_bandwidth_limit(docker: &Docker, id: &str) -> Result<Option<u32>> {
    let c = docker.inspect_container(id, None).await.context("Container not found")?;
    let full_id = c.id.unwrap_or_default();
    match tokio::fs::read_to_string(bw_file_path(&full_id)).await {
        Ok(s) => Ok(s.trim().parse().ok()),
        Err(_) => Ok(None),
    }
}

/// Tries to apply `tc` directly via `nsenter -t <pid> -n tc ...` (no container spawn, works offline).
async fn try_nsenter_tc(pid: i64, limit_mbit: Option<u32>) -> bool {
    if pid <= 0 {
        return false;
    }
    let pid_str = pid.to_string();
    let args: Vec<String> = match limit_mbit {
        Some(mbit) => vec![
            "-t".into(),
            pid_str,
            "-n".into(),
            "tc".into(),
            "qdisc".into(),
            "replace".into(),
            "dev".into(),
            "eth0".into(),
            "root".into(),
            "tbf".into(),
            "rate".into(),
            format!("{mbit}mbit"),
            "burst".into(),
            "32kbit".into(),
            "latency".into(),
            "400ms".into(),
        ],
        None => vec![
            "-t".into(),
            pid_str,
            "-n".into(),
            "tc".into(),
            "qdisc".into(),
            "del".into(),
            "dev".into(),
            "eth0".into(),
            "root".into(),
        ],
    };

    match tokio::process::Command::new("nsenter")
        .args(&args)
        .output()
        .await
    {
        Ok(out) => {
            if out.status.success() {
                true
            } else if limit_mbit.is_none() {
                // `tc qdisc del` returns non-zero if no qdisc was attached yet
                let stderr = String::from_utf8_lossy(&out.stderr);
                stderr.contains("Cannot delete qdisc") || stderr.contains("No such file")
            } else {
                false
            }
        }
        Err(_) => false,
    }
}

/// Applies a tc TBF rate limit on the container's network interface and persists it to disk.
/// Pass `limit_mbit = None` to remove the limit entirely.
pub async fn set_bandwidth_limit(docker: &Docker, id: &str, limit_mbit: Option<u32>) -> Result<()> {
    let c = docker.inspect_container(id, None).await.context("Container not found")?;
    let full_id = c.id.as_deref().unwrap_or("").to_string();
    let running = c.state.as_ref().and_then(|s| s.running).unwrap_or(false);
    let pid = c.state.as_ref().and_then(|s| s.pid).unwrap_or(0);

    // Always persist / remove the limit record first so reapply works on next start.
    match limit_mbit {
        Some(mbit) => {
            let bw_path = bw_file_path(&full_id);
            if let Some(parent) = bw_path.parent() {
                tokio::fs::create_dir_all(parent).await?;
            }
            tokio::fs::write(&bw_path, mbit.to_string()).await?;
        }
        None => {
            let _ = tokio::fs::remove_file(bw_file_path(&full_id)).await;
        }
    }

    if !running {
        return Ok(());
    }

    // Fast path: host nsenter + tc (offline-safe, millisecond latency)
    if try_nsenter_tc(pid, limit_mbit).await {
        return Ok(());
    }

    // Fallback: Alpine helper container
    let tc_cmd = match limit_mbit {
        Some(mbit) => format!(
            "apk add -q --no-cache iproute2 && tc qdisc replace dev eth0 root tbf rate {mbit}mbit burst 32kbit latency 400ms",
        ),
        None => "apk add -q --no-cache iproute2 && tc qdisc del dev eth0 root 2>/dev/null || true".to_string(),
    };

    let network_arg = format!("container:{}", full_id);
    let status = tokio::process::Command::new(crate::runtime::cli_binary())
        .args([
            "run",
            "--rm",
            "--cap-add",
            "NET_ADMIN",
            "--network",
            &network_arg,
            "alpine",
            "sh",
            "-c",
            &tc_cmd,
        ])
        .status()
        .await
        .context("Failed to spawn docker run for tc — is docker in PATH?")?;

    if !status.success() {
        return Err(anyhow::anyhow!(
            "Bandwidth tc command failed (exit {:?})",
            status.code()
        ));
    }

    Ok(())
}

/// Re-applies the stored bandwidth limit from disk (call after container start).
pub async fn reapply_bandwidth_limit(docker: &Docker, id: &str) {
    if let Ok(Some(mbit)) = get_bandwidth_limit(docker, id).await {
        if let Err(e) = set_bandwidth_limit(docker, id, Some(mbit)).await {
            tracing::warn!("Could not re-apply bandwidth limit for {}: {}", id, e);
        }
    }
}

// ── Container Network Isolation ──────────────────────────────────────────────

/// Private IPv4 CIDRs that managed containers must never reach.
const ISOLATED_CIDRS_V4: &[&str] = &[
    "10.0.0.0/8",
    "172.16.0.0/12",
    "192.168.0.0/16",
    "127.0.0.0/8",
    "169.254.0.0/16", // link-local / cloud metadata
    "100.64.0.0/10",  // CGNAT / shared-address space
];

/// Private IPv6 CIDRs that managed containers must never reach.
const ISOLATED_CIDRS_V6: &[&str] = &[
    "::1/128",
    "fc00::/7",  // unique local
    "fe80::/10", // link-local
];

/// Creates a per-container isolated Docker bridge network named `yunexal-{container_name}`.
pub async fn create_isolated_network(docker: &Docker, container_name: &str) -> Result<(String, String)> {
    use bollard::models::NetworkCreateRequest;

    let network_name = format!("yunexal-{}", container_name);

    // Remove any stale network with the same name first (idempotent).
    let _ = docker.remove_network(&network_name).await;

    let mut opts = std::collections::HashMap::new();
    opts.insert("com.docker.network.bridge.enable_icc".to_string(), "false".to_string());
    opts.insert("com.docker.network.bridge.enable_ip_masquerade".to_string(), "true".to_string());

    let resp = docker
        .create_network(NetworkCreateRequest {
            name: network_name.clone(),
            driver: Some("bridge".to_string()),
            options: Some(opts),
            ..Default::default()
        })
        .await
        .context("Failed to create isolated Docker network")?;

    let network_id = resp.id;
    let bridge = format!("br-{}", &network_id[..network_id.len().min(12)]);

    Ok((network_name, bridge))
}

async fn ensure_iptables_drop_rule(bin: &str, bridge: &str, cidr: &str) {
    // Check first with `-C` so restarts never insert duplicate rules.
    let exists = tokio::process::Command::new(bin)
        .args(["-C", "DOCKER-USER", "-i", bridge, "-d", cidr, "-j", "DROP"])
        .output()
        .await
        .map(|o| o.status.success())
        .unwrap_or(false);
    if !exists {
        let _ = tokio::process::Command::new(bin)
            .args(["-I", "DOCKER-USER", "-i", bridge, "-d", cidr, "-j", "DROP"])
            .output()
            .await;
    }
}

async fn delete_all_iptables_drop_rules(bin: &str, bridge: &str, cidr: &str) {
    // Drain any duplicate rules left by older versions (capped at 16 iterations).
    for _ in 0..16 {
        let removed = tokio::process::Command::new(bin)
            .args(["-D", "DOCKER-USER", "-i", bridge, "-d", cidr, "-j", "DROP"])
            .output()
            .await
            .map(|o| o.status.success())
            .unwrap_or(false);
        if !removed {
            break;
        }
    }
}

/// Inserts idempotent iptables/ip6tables `DROP` rules into `DOCKER-USER`.
pub async fn apply_isolation_rules(bridge: &str) {
    for cidr in ISOLATED_CIDRS_V4 {
        ensure_iptables_drop_rule("iptables", bridge, cidr).await;
    }
    for cidr in ISOLATED_CIDRS_V6 {
        ensure_iptables_drop_rule("ip6tables", bridge, cidr).await;
    }
}

/// Removes all iptables/ip6tables `DROP` rules from `DOCKER-USER` for `bridge`.
pub async fn remove_isolation_rules(bridge: &str) {
    for cidr in ISOLATED_CIDRS_V4 {
        delete_all_iptables_drop_rules("iptables", bridge, cidr).await;
    }
    for cidr in ISOLATED_CIDRS_V6 {
        delete_all_iptables_drop_rules("ip6tables", bridge, cidr).await;
    }
}

/// Reads the `yunexal.network` label stored on the container at creation time.
pub async fn get_container_network_label(docker: &Docker, container_id: &str) -> Option<String> {
    let inspect = super::get_container_inspect(docker, container_id).await.ok()?;
    inspect.config?.labels?.get("yunexal.network").cloned()
}

/// Returns the Linux bridge interface name for a Docker network (by name or ID).
pub async fn get_bridge_for_network(docker: &Docker, network_name: &str) -> Option<String> {
    let inspect = docker
        .inspect_network(network_name, None::<bollard::query_parameters::InspectNetworkOptions>)
        .await
        .ok()?;
    let id = inspect.id?;
    Some(format!("br-{}", &id[..id.len().min(12)]))
}

/// Re-applies RFC1918 isolation rules for a container that is being (re)started.
pub async fn reapply_isolation_rules(docker: &Docker, container_id: &str) {
    let Some(net_name) = get_container_network_label(docker, container_id).await else { return; };
    let Some(bridge) = get_bridge_for_network(docker, &net_name).await else { return; };
    apply_isolation_rules(&bridge).await;
}

/// Removes the container's dedicated network and its iptables rules.
///
/// **Must be called BEFORE `remove_container`** so that the `yunexal.network`
/// label is still readable from the container inspect.
pub async fn cleanup_isolation(docker: &Docker, container_id: &str) {
    use bollard::models::NetworkDisconnectRequest;

    let Some(net_name) = get_container_network_label(docker, container_id).await else { return; };

    if let Some(bridge) = get_bridge_for_network(docker, &net_name).await {
        remove_isolation_rules(&bridge).await;
    }

    let _ = docker
        .disconnect_network(
            &net_name,
            NetworkDisconnectRequest {
                container: container_id.to_string(),
                force: Some(true),
            },
        )
        .await;
    let _ = docker.remove_network(&net_name).await;
}
