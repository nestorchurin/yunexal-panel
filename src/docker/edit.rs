use bollard::Docker;
use anyhow::{Result, Context};

// ── Container edit helpers ──────────────────────────────────────────────────

#[allow(dead_code)]
#[derive(Debug)]
pub struct ContainerFullConfig {
    pub image: String,
    /// Newline-joined "KEY=VALUE" strings.
    pub env: String,
    /// Newline-joined "host:container/proto" strings.
    pub ports: String,
    pub cpu: f64,
    pub memory_mb: i64,
    pub volume_binds: Vec<String>,
    pub labels: std::collections::HashMap<String, String>,
    pub state: String,
}

pub async fn inspect_full(docker: &Docker, id: &str) -> Result<ContainerFullConfig> {
    let c = docker
        .inspect_container(id, None::<bollard::query_parameters::InspectContainerOptions>)
        .await
        .context("Container not found")?;

    let image = c.config.as_ref().and_then(|cfg| cfg.image.clone()).unwrap_or_default();

    let env_vec: Vec<String> = c.config.as_ref()
        .and_then(|cfg| cfg.env.clone())
        .unwrap_or_default();
    let env = env_vec.join("\n");

    let mut port_lines: Vec<String> = Vec::new();
    if let Some(hc) = c.host_config.as_ref() {
        if let Some(pb) = hc.port_bindings.as_ref() {
            let mut pairs: Vec<_> = pb.iter().collect();
            pairs.sort_by_key(|(k, _)| (*k).clone());
            for (container_key, bindings_opt) in pairs {
                if let Some(bindings) = bindings_opt {
                    for binding in bindings {
                        let hp = binding.host_port.as_deref().unwrap_or("0");
                        port_lines.push(format!("{}:{}", hp, container_key));
                    }
                }
            }
        }
    }
    let ports = port_lines.join("\n");

    let cpu = c.host_config.as_ref()
        .and_then(|hc| hc.nano_cpus)
        .filter(|&n| n > 0)
        .map(|n| n as f64 / 1_000_000_000.0)
        .unwrap_or(0.0);

    let memory_mb = c.host_config.as_ref()
        .and_then(|hc| hc.memory)
        .filter(|&m| m > 0)
        .map(|m| m / (1024 * 1024))
        .unwrap_or(0);

    let volume_binds = c.host_config.as_ref()
        .and_then(|hc| hc.binds.clone())
        .unwrap_or_default();

    let labels = c.config.as_ref()
        .and_then(|cfg| cfg.labels.clone())
        .unwrap_or_default();

    let state = c.state.as_ref()
        .and_then(|s| s.status.as_ref())
        .map(|s| s.to_string())
        .unwrap_or_else(|| "unknown".to_string());

    Ok(ContainerFullConfig { image, env, ports, cpu, memory_mb, volume_binds, labels, state })
}

/// Returns deduplicated (host_port, container_port) pairs for a container.
pub async fn get_port_bindings(docker: &Docker, container_id: &str) -> Result<Vec<(u16, u16)>> {
    let cfg = inspect_full(docker, container_id).await?;
    let mut seen = std::collections::HashSet::new();
    let mut result = Vec::new();
    for line in cfg.ports.lines() {
        let line = line.trim();
        if line.is_empty() { continue; }
        if let Some((hp_str, rest)) = line.split_once(':') {
            let cp_str = rest.split('/').next().unwrap_or(rest);
            if let (Ok(hp), Ok(cp)) = (hp_str.trim().parse::<u16>(), cp_str.trim().parse::<u16>()) {
                if seen.insert((hp, cp)) {
                    result.push((hp, cp));
                }
            }
        }
    }
    result.sort();
    Ok(result)
}

fn parse_ports_to_bindings(
    ports_str: &str,
) -> std::collections::HashMap<String, Option<Vec<bollard::models::PortBinding>>> {
    let mut map = std::collections::HashMap::new();
    for line in ports_str.lines() {
        let line = line.trim();
        if line.is_empty() { continue; }
        let (host_part, rest) = match line.split_once(':') {
            Some(t) => t,
            None => continue,
        };
        let (container_part, proto) = match rest.split_once('/') {
            Some((c, p)) => (c, p),
            None => (rest, "tcp"),
        };
        let key = format!("{}/{}", container_part.trim(), proto.trim());
        map.insert(key, Some(vec![bollard::models::PortBinding {
            host_ip: Some("0.0.0.0".to_string()),
            host_port: Some(host_part.trim().to_string()),
        }]));
    }
    map
}

/// Updates CPU / memory limits in-place via `docker update`. Zero = remove limit.
pub async fn update_container_resources(id: &str, cpu: f64, memory_mb: i64) -> Result<()> {
    let cpu_str = format!("{:.4}", cpu.max(0.0));
    let mem_str = format!("{}m", memory_mb);
    let mem_swap_str = format!("{}m", memory_mb);
    let args: Vec<&str> = if memory_mb > 0 {
        vec!["update", "--cpus", &cpu_str, "--memory", &mem_str, "--memory-swap", &mem_swap_str, id]
    } else {
        vec!["update", "--cpus", &cpu_str, "--memory", "0", "--memory-swap", "0", id]
    };
    let output = tokio::process::Command::new(crate::runtime::cli_binary())
        .args(&args)
        .output()
        .await
        .context("Failed to spawn docker update")?;
    if !output.status.success() {
        // Retry without --memory-swap on kernels where swap accounting is disabled
        if memory_mb <= 0 {
            let fallback = tokio::process::Command::new(crate::runtime::cli_binary())
                .args(["update", "--cpus", &cpu_str, "--memory", "0", id])
                .output()
                .await
                .context("Failed to spawn docker update fallback")?;
            if fallback.status.success() {
                return Ok(());
            }
        }
        let stderr = String::from_utf8_lossy(&output.stderr);
        anyhow::bail!("docker update failed: {}", stderr);
    }
    Ok(())
}

/// Stops, removes, and recreates a container with updated config.
/// Returns the new container ID.
async fn recreate_with_updated_config_inner(
    docker: &Docker,
    old_id: &str,
    new_image: &str,
    new_env: &str,
    new_ports: &str,
    new_cpu: f64,
    new_memory_mb: i64,
    new_name: &str,
    volume_source_override: Option<&str>,
    disk_limit_override: Option<Option<String>>,
) -> Result<String> {
    let inspect = docker
        .inspect_container(old_id, None::<bollard::query_parameters::InspectContainerOptions>)
        .await
        .context("Container not found for recreate")?;

    let full_old_id = inspect.id.clone().unwrap_or_else(|| old_id.to_string());

    let mut host_config = inspect.host_config.clone().unwrap_or_default();
    host_config.nano_cpus  = if new_cpu > 0.0 { Some((new_cpu * 1_000_000_000.0) as i64) } else { None };
    host_config.memory     = if new_memory_mb > 0 { Some(new_memory_mb * 1024 * 1024) } else { None };
    host_config.memory_swap = if new_memory_mb > 0 { Some(new_memory_mb * 1024 * 1024) } else { None };
    let port_bindings = parse_ports_to_bindings(new_ports);
    host_config.port_bindings = if port_bindings.is_empty() { None } else { Some(port_bindings) };

    if let Some(new_source) = volume_source_override {
        let binds = host_config.binds.as_mut().ok_or_else(|| anyhow::anyhow!(
            "Container has no bind mounts to migrate"
        ))?;
        let first = binds.first_mut().ok_or_else(|| anyhow::anyhow!(
            "Container has no bind mounts to migrate"
        ))?;
        let mut parts = first.splitn(3, ':');
        let _old_source = parts.next().unwrap_or("");
        let target = parts.next().ok_or_else(|| anyhow::anyhow!(
            "Invalid bind format while migrating: {}",
            first
        ))?;
        let mode = parts.next();
        *first = if let Some(mode) = mode {
            format!("{}:{}:{}", new_source, target, mode)
        } else {
            format!("{}:{}", new_source, target)
        };
    }

    let env_vec: Vec<String> = new_env.lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect();

    // Preserve/normalize labels so recreated legacy containers stay discoverable.
    let mut labels = inspect.config.as_ref()
        .and_then(|cfg| cfg.labels.clone())
        .unwrap_or_default();

    labels.insert("yunexal.managed".to_string(), "true".to_string());

    if labels.get("yunexal.volume_dir").map(|v| v.trim().is_empty()).unwrap_or(true) {
        let legacy_volume = [
            "panel.volume_dir",
            "panel-volume-dir",
            "volume_key",
            "volume-dir",
            "volume_dir",
        ]
        .iter()
        .find_map(|k| labels.get(*k).cloned())
        .filter(|v| !v.trim().is_empty());

        if let Some(v) = legacy_volume {
            labels.insert("yunexal.volume_dir".to_string(), v);
        }
    }

    let volume_dir_from_bind = host_config.binds.as_ref()
        .and_then(|binds| binds.first())
        .and_then(|b| b.split(':').next())
        .and_then(|path| std::path::Path::new(path).file_name())
        .and_then(|name| name.to_str())
        .map(|s| s.to_string());

    if let Some(ref vdir) = volume_dir_from_bind {
        labels.insert("yunexal.volume_dir".to_string(), vdir.clone());
    } else if labels
        .get("yunexal.volume_dir")
        .map(|v| v.trim().is_empty())
        .unwrap_or(true)
    {
        labels.insert("yunexal.volume_dir".to_string(), full_old_id);
    }

    if let Some(limit) = disk_limit_override {
        match limit {
            Some(v) if !v.trim().is_empty() => {
                labels.insert("yunexal.disk_limit".to_string(), v.trim().to_string());
            }
            _ => {
                labels.remove("yunexal.disk_limit");
            }
        }
    }

    let old_cfg = inspect.config.as_ref();
    let new_config = bollard::models::ContainerCreateBody {
        image: Some(new_image.to_string()),
        env: if env_vec.is_empty() { None } else { Some(env_vec) },
        cmd: old_cfg.and_then(|c| c.cmd.clone()),
        entrypoint: old_cfg.and_then(|c| c.entrypoint.clone()),
        working_dir: old_cfg.and_then(|c| c.working_dir.clone()),
        user: old_cfg.and_then(|c| c.user.clone()),
        hostname: old_cfg.and_then(|c| c.hostname.clone()),
        domainname: old_cfg.and_then(|c| c.domainname.clone()),
        exposed_ports: old_cfg.and_then(|c| c.exposed_ports.clone()),
        healthcheck: old_cfg.and_then(|c| c.healthcheck.clone()),
        stop_signal: old_cfg.and_then(|c| c.stop_signal.clone()),
        stop_timeout: old_cfg.and_then(|c| c.stop_timeout),
        host_config: Some(host_config),
        labels: Some(labels),
        tty: Some(true),
        open_stdin: Some(true),
        attach_stdin: Some(true),
        attach_stdout: Some(true),
        attach_stderr: Some(true),
        ..Default::default()
    };

    // Only pull if the image is not already available locally
    if super::get_image_info(docker, new_image).await.is_err() {
        super::ensure_image(docker, new_image).await?;
    }

    let _ = super::stop_container(docker, old_id).await;

    // Safe swap: rename the old container before creating the new one so if creation fails
    // we roll back and preserve the user's original container intact.
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let backup_name = format!("{}-old-{}", new_name, ts);
    let renamed_old = docker
        .rename_container(
            old_id,
            bollard::query_parameters::RenameContainerOptions {
                name: backup_name.clone(),
            },
        )
        .await
        .is_ok();

    if !renamed_old {
        super::remove_container(docker, old_id).await?;
        return super::create_container(docker, new_name, new_config).await;
    }

    match super::create_container(docker, new_name, new_config).await {
        Ok(new_id) => {
            let _ = super::remove_container(docker, old_id).await;
            Ok(new_id)
        }
        Err(e) => {
            // Rollback: restore original container name
            let _ = docker
                .rename_container(
                    old_id,
                    bollard::query_parameters::RenameContainerOptions {
                        name: new_name.to_string(),
                    },
                )
                .await;
            Err(e)
        }
    }
}

pub async fn recreate_with_updated_config(
    docker: &Docker,
    old_id: &str,
    new_image: &str,
    new_env: &str,
    new_ports: &str,
    new_cpu: f64,
    new_memory_mb: i64,
    new_name: &str,
) -> Result<String> {
    recreate_with_updated_config_inner(
        docker,
        old_id,
        new_image,
        new_env,
        new_ports,
        new_cpu,
        new_memory_mb,
        new_name,
        None,
        None,
    )
    .await
}

pub async fn recreate_with_updated_config_and_disk_limit(
    docker: &Docker,
    old_id: &str,
    new_image: &str,
    new_env: &str,
    new_ports: &str,
    new_cpu: f64,
    new_memory_mb: i64,
    new_name: &str,
    disk_limit: Option<String>,
) -> Result<String> {
    recreate_with_updated_config_inner(
        docker,
        old_id,
        new_image,
        new_env,
        new_ports,
        new_cpu,
        new_memory_mb,
        new_name,
        None,
        Some(disk_limit),
    )
    .await
}

/// Same as `recreate_with_updated_config`, but rewrites the source path of the
/// first bind mount before recreation.
pub async fn recreate_with_updated_config_and_volume_source(
    docker: &Docker,
    old_id: &str,
    new_image: &str,
    new_env: &str,
    new_ports: &str,
    new_cpu: f64,
    new_memory_mb: i64,
    new_name: &str,
    new_volume_source: &str,
) -> Result<String> {
    recreate_with_updated_config_inner(
        docker,
        old_id,
        new_image,
        new_env,
        new_ports,
        new_cpu,
        new_memory_mb,
        new_name,
        Some(new_volume_source),
        None,
    )
    .await
}

#[allow(dead_code)]
pub async fn recreate_container_with_cmd(docker: &Docker, id: &str, new_cmd: Option<Vec<String>>) -> Result<()> {
    let inspect = super::get_container_inspect(docker, id).await?;
    
    let config = inspect.config.ok_or_else(|| anyhow::anyhow!("No config found"))?;
    let host_config = inspect.host_config.clone().unwrap_or_default();
    let name = inspect.name.unwrap_or_default().trim_start_matches('/').to_string();

    let new_config = bollard::models::ContainerCreateBody {
        image: config.image,
        cmd: new_cmd,
        env: config.env,
        host_config: Some(host_config),
        labels: config.labels,
        tty: Some(true),
        open_stdin: Some(true),
        attach_stdin: Some(true),
        attach_stdout: Some(true),
        attach_stderr: Some(true),
        ..Default::default()
    };
    
    // Stop and Remove
    let _ = super::stop_container(docker, id).await;
    let _ = super::remove_container(docker, id).await;
    
    // Create
    super::create_container(docker, &name, new_config).await?;
    
    // Start
    super::start_container(docker, &name).await?;
    Ok(())
}
