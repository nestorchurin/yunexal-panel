use std::collections::HashMap;
use std::net::IpAddr;
use std::time::{Duration, Instant};

use bollard::Docker;
use sqlx::{Pool, Sqlite};
use tracing::{info, warn};

use crate::path_guard::is_non_global_ip;
use crate::{db, docker};

/// Redacts the path/query/fragment of a webhook URL so secret tokens (e.g. Discord/Slack webhooks)
/// are not leaked into audit logs.
pub fn redact_webhook_url_for_audit(raw: &str) -> String {
    match reqwest::Url::parse(raw.trim()) {
        Ok(u) => {
            let scheme = u.scheme();
            let host = u.host_str().unwrap_or("unknown");
            if let Some(port) = u.port() {
                format!("{scheme}://{host}:{port}/***")
            } else {
                format!("{scheme}://{host}/***")
            }
        }
        Err(_) => "[invalid-url]".to_string(),
    }
}

/// Synchronous syntax + host-level validation of a webhook URL (blocks obvious SSRF targets).
pub fn validate_webhook_url_syntax(raw: &str) -> Result<reqwest::Url, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Webhook URL is empty".to_string());
    }
    if trimmed.len() > 1024 {
        return Err("Webhook URL is too long".to_string());
    }

    let parsed = reqwest::Url::parse(trimmed)
        .map_err(|_| "Webhook URL must be a valid absolute URL".to_string())?;

    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return Err("Webhook URL must use http or https".to_string());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("Webhook URL must not embed credentials".to_string());
    }

    let host = parsed
        .host_str()
        .ok_or_else(|| "Webhook URL must include a host".to_string())?
        .trim_end_matches('.')
        .to_ascii_lowercase();

    if host.is_empty()
        || host == "localhost"
        || host.ends_with(".localhost")
        || host.ends_with(".local")
        || host.ends_with(".internal")
    {
        return Err("Webhook URL cannot target localhost or internal hostnames".to_string());
    }

    // Strip IPv6 brackets if present before parsing as IpAddr.
    let ip_candidate = host.trim_start_matches('[').trim_end_matches(']');
    if let Ok(ip) = ip_candidate.parse::<IpAddr>() {
        if is_non_global_ip(ip) {
            return Err("Webhook URL cannot target private, loopback, or link-local IPs".to_string());
        }
    }

    Ok(parsed)
}

/// Full SSRF-safe validation: checks URL syntax AND resolves DNS to ensure every target IP is public.
pub async fn validate_webhook_url(raw: &str) -> Result<reqwest::Url, String> {
    let parsed = validate_webhook_url_syntax(raw)?;
    let host = parsed
        .host_str()
        .ok_or_else(|| "Webhook URL must include a host".to_string())?
        .trim_start_matches('[')
        .trim_end_matches(']');
    let port = parsed.port_or_known_default().unwrap_or(443);

    let addrs = tokio::net::lookup_host((host, port))
        .await
        .map_err(|e| format!("Cannot resolve webhook host: {e}"))?;

    let mut resolved_any = false;
    for sock in addrs {
        resolved_any = true;
        if is_non_global_ip(sock.ip()) {
            return Err(
                "Webhook host resolves to a private, loopback, or link-local IP address".to_string(),
            );
        }
    }

    if !resolved_any {
        return Err("Webhook host did not resolve to any IP address".to_string());
    }

    Ok(parsed)
}

fn build_http_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .user_agent("yunexal-panel")
        .timeout(Duration::from_secs(8))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))
}

/// Sends a webhook payload compatible with Discord (`content`), Slack (`text`), and custom JSON endpoints.
async fn post_webhook(
    url: &reqwest::Url,
    event: &str,
    title: &str,
    message: &str,
    details: serde_json::Value,
) -> Result<u16, String> {
    let client = build_http_client()?;
    let summary = format!("**{}** — {}", title, message);
    let payload = serde_json::json!({
        "event": event,
        "title": title,
        "message": message,
        "content": summary,
        "text": format!("{title}: {message}"),
        "details": details,
        "source": "yunexal-panel",
        "timestamp": chrono::Utc::now().to_rfc3339(),
    });

    let resp = client
        .post(url.clone())
        .json(&payload)
        .send()
        .await
        .map_err(|e| format!("Webhook request failed: {e}"))?;

    let status = resp.status();
    if status.is_success() {
        Ok(status.as_u16())
    } else {
        Err(format!("Webhook returned HTTP {}", status))
    }
}

/// Sends a test notification using the configured panel webhook settings.
pub async fn send_test_webhook(pool: &Pool<Sqlite>, custom_message: Option<&str>) -> Result<(u16, String), String> {
    if !db::get_panel_setting_bool(pool, "notifications_enabled").await {
        return Err("Notifications are disabled".to_string());
    }
    let webhook_url = db::get_panel_setting(pool, "notifications_webhook_url").await;
    let webhook_url = webhook_url.trim().to_string();
    if webhook_url.is_empty() {
        return Err("Webhook URL is not configured".to_string());
    }

    let parsed = validate_webhook_url(&webhook_url).await?;
    let msg = custom_message
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Test notification from Yunexal Panel");

    let status = post_webhook(
        &parsed,
        "panel.notification.test",
        "Yunexal Panel Notification Test",
        msg,
        serde_json::json!({}),
    )
    .await?;

    Ok((status, webhook_url))
}

/// Fires a webhook notification in the background if notifications and the specific event toggle are enabled.
pub fn dispatch_event(
    pool: Pool<Sqlite>,
    toggle_key: &'static str,
    event: &'static str,
    title: String,
    message: String,
    details: serde_json::Value,
) {
    tokio::spawn(async move {
        if !db::get_panel_setting_bool(&pool, "notifications_enabled").await {
            return;
        }
        if !db::get_panel_setting_bool(&pool, toggle_key).await {
            return;
        }
        let webhook_url = db::get_panel_setting(&pool, "notifications_webhook_url").await;
        let webhook_url = webhook_url.trim().to_string();
        if webhook_url.is_empty() {
            return;
        }
        let parsed = match validate_webhook_url(&webhook_url).await {
            Ok(u) => u,
            Err(e) => {
                warn!("Notification '{}' skipped (invalid webhook URL): {}", event, e);
                return;
            }
        };
        if let Err(e) = post_webhook(&parsed, event, &title, &message, details).await {
            warn!("Notification '{}' delivery failed: {}", event, e);
        }
    });
}

/// Background monitor that drives `notifications_on_server_down` and `notifications_on_disk_high`.
pub async fn start_monitor(pool: Pool<Sqlite>, docker_client: Docker) {
    info!("Notification monitor started");
    let mut interval = tokio::time::interval(Duration::from_secs(60));
    let mut last_states: HashMap<String, String> = HashMap::new();
    let mut last_disk_alert: Option<Instant> = None;
    let mut tick_count: u64 = 0;

    loop {
        interval.tick().await;
        tick_count = tick_count.wrapping_add(1);

        if !db::get_panel_setting_bool(&pool, "notifications_enabled").await {
            continue;
        }

        // 1. Server unexpected stop / crash check (every 60s)
        if db::get_panel_setting_bool(&pool, "notifications_on_server_down").await {
            if let Ok(containers) = docker::list_containers_fast(&docker_client).await {
                let info_map = db::get_server_info_map(&pool).await.unwrap_or_default();
                let mut current_ids = std::collections::HashSet::with_capacity(containers.len());
                for c in containers {
                    current_ids.insert(c.id.clone());
                    let prev = last_states.insert(c.id.clone(), c.state.clone());
                    if let Some(prev_state) = prev {
                        if prev_state == "running" && c.state != "running" {
                            let (db_id, display_name) = info_map
                                .get(&c.id)
                                .map(|(id, name, _)| (*id, name.clone()))
                                .unwrap_or((0, c.name.clone()));
                            dispatch_event(
                                pool.clone(),
                                "notifications_on_server_down",
                                "server.down",
                                format!("Server stopped: {}", display_name),
                                format!(
                                    "Container '{}' (#{}) transitioned from running to '{}'.",
                                    display_name, db_id, c.state
                                ),
                                serde_json::json!({
                                    "server_id": db_id,
                                    "server_name": display_name,
                                    "container_id": c.short_id,
                                    "state": c.state,
                                }),
                            );
                        }
                    }
                }
                last_states.retain(|id, _| current_ids.contains(id));
            }
        } else {
            last_states.clear();
        }

        // 2. High disk usage check (every 5 minutes, 6h alert cooldown)
        if tick_count % 5 == 0 && db::get_panel_setting_bool(&pool, "notifications_on_disk_high").await {
            let cooldown_ok = last_disk_alert
                .map(|t| t.elapsed() >= Duration::from_secs(6 * 3600))
                .unwrap_or(true);
            if cooldown_ok {
                let storage_path = {
                    let configured = db::get_panel_setting(&pool, "container_storage_path").await;
                    if configured.trim().is_empty() {
                        std::env::current_dir()
                            .unwrap_or_else(|_| std::path::PathBuf::from("/"))
                            .to_string_lossy()
                            .to_string()
                    } else {
                        configured.trim().to_string()
                    }
                };

                if let Some((used_pct, avail_gb, total_gb)) = check_disk_usage(&storage_path).await {
                    if used_pct >= 90 {
                        last_disk_alert = Some(Instant::now());
                        dispatch_event(
                            pool.clone(),
                            "notifications_on_disk_high",
                            "storage.disk_high",
                            format!("High disk usage ({}%)", used_pct),
                            format!(
                                "Storage path '{}' is at {}% capacity ({:.1} GB free / {:.1} GB total).",
                                storage_path, used_pct, avail_gb, total_gb
                            ),
                            serde_json::json!({
                                "path": storage_path,
                                "used_pct": used_pct,
                                "avail_gb": format!("{:.1}", avail_gb),
                                "total_gb": format!("{:.1}", total_gb),
                            }),
                        );
                    }
                }
            }
        }
    }
}

async fn check_disk_usage(path: &str) -> Option<(u64, f64, f64)> {
    let out = tokio::process::Command::new("df")
        .args(["-B1", "--output=size,used,avail", path])
        .output()
        .await
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    let line = stdout.lines().nth(1)?;
    let mut parts = line.split_whitespace();
    let total: u64 = parts.next()?.parse().ok()?;
    let used: u64 = parts.next()?.parse().ok()?;
    let avail: u64 = parts.next()?.parse().ok()?;
    if total == 0 {
        return None;
    }
    let pct = used.saturating_mul(100) / total;
    Some((
        pct,
        avail as f64 / 1_073_741_824.0,
        total as f64 / 1_073_741_824.0,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn webhook_validation_rejects_ssrf_targets() {
        assert!(validate_webhook_url_syntax("http://127.0.0.1:3000/hook").is_err());
        assert!(validate_webhook_url_syntax("http://localhost/hook").is_err());
        assert!(validate_webhook_url_syntax("http://169.254.169.254/latest/meta-data").is_err());
        assert!(validate_webhook_url_syntax("http://192.168.1.1/admin").is_err());
        assert!(validate_webhook_url_syntax("http://10.20.0.1/internal").is_err());
        assert!(validate_webhook_url_syntax("http://[::1]:8080/hook").is_err());
        assert!(validate_webhook_url_syntax("file:///etc/passwd").is_err());
        assert!(validate_webhook_url_syntax("https://user:pass@discord.com/api/webhooks/1/2").is_err());
        assert!(validate_webhook_url_syntax("https://discord.com/api/webhooks/123/abc").is_ok());
    }
}
