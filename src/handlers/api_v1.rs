use axum::{
    extract::{Path, State},
    http::StatusCode,
    response::IntoResponse,
    Json,
};
use axum_extra::extract::cookie::PrivateCookieJar;
use std::collections::HashMap;
use tracing::error;

use crate::state::AppState;
use crate::{auth, db, docker};

use super::admin::{default_role_color, host_mem_info, host_proc_info, host_zram_info, ZramInfo};

/// GET /api/meta — public panel metadata for login screen & SDK discovery.
pub async fn api_meta(State(state): State<AppState>) -> impl IntoResponse {
    let panel_name = {
        let v = db::get_panel_setting(&state.db, "panel_name").await;
        if v.trim().is_empty() {
            "Yunexal Panel".to_string()
        } else {
            v
        }
    };
    let panel_accent = {
        let v = db::get_panel_setting(&state.db, "panel_accent").await;
        if v.trim().is_empty() {
            "#3b82f6".to_string()
        } else {
            v
        }
    };
    Json(serde_json::json!({
        "ok": true,
        "panel_name": panel_name,
        "panel_accent": panel_accent,
        "panel_version": env!("CARGO_PKG_VERSION"),
        "sdk_version": "1",
    }))
}

/// GET /api/me — authenticated user profile, role policy map, and panel settings.
pub async fn api_me(
    State(state): State<AppState>,
    jar: PrivateCookieJar,
) -> impl IntoResponse {
    let Some(user) = auth::current_user(&state, &jar).await else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({"ok": false, "error": "Authentication required"})),
        )
            .into_response();
    };

    let policy_rows = db::list_role_permission_policy(&state.db, &user.role)
        .await
        .unwrap_or_default();
    let mut permissions: HashMap<String, String> = HashMap::new();
    for row in policy_rows {
        permissions.insert(row.permission, row.mode);
    }

    let role_color = db::list_roles(&state.db)
        .await
        .ok()
        .and_then(|rows| {
            rows.into_iter()
                .find(|r| r.name == user.role)
                .and_then(|r| db::normalize_role_color(&r.color))
        })
        .unwrap_or_else(|| default_role_color(&user.role).to_string());

    let is_root = user.role == "root";
    let is_admin = auth::role_has_read_permission(&state, &user.role, "admin.access").await;
    let panel_name = {
        let v = db::get_panel_setting(&state.db, "panel_name").await;
        if v.trim().is_empty() {
            "Yunexal Panel".to_string()
        } else {
            v
        }
    };
    let panel_accent = {
        let v = db::get_panel_setting(&state.db, "panel_accent").await;
        if v.trim().is_empty() {
            "#3b82f6".to_string()
        } else {
            v
        }
    };
    let sftp_enabled = db::get_panel_setting_bool(&state.db, "sftp_enabled").await;
    let sftp_port = {
        let v = db::get_panel_setting(&state.db, "sftp_port").await;
        if v.trim().is_empty() {
            "2022".to_string()
        } else {
            v
        }
    };

    Json(serde_json::json!({
        "ok": true,
        "user": {
            "id": user.id,
            "uid": user.uid,
            "nickname": user.nickname,
            "username": user.username,
            "role": user.role,
            "role_color": role_color,
            "is_admin": is_admin,
            "is_root": is_root,
            "created_at": user.created_at,
        },
        "permissions": permissions,
        "panel": {
            "name": panel_name,
            "accent": panel_accent,
            "version": env!("CARGO_PKG_VERSION"),
            "sftp_enabled": sftp_enabled,
            "sftp_port": sftp_port,
        }
    }))
    .into_response()
}

/// GET /api/servers/{id} — detailed server state & current user's effective capability matrix.
pub async fn api_server_detail(
    State(state): State<AppState>,
    jar: PrivateCookieJar,
    Path(db_id): Path<i64>,
) -> impl IntoResponse {
    if !auth::can_access_server(&state, &jar, db_id).await {
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({"ok": false, "error": "Access denied"})),
        )
            .into_response();
    }

    let Some((docker_id, db_name)) = db::get_server_info_by_db_id(&state.db, db_id)
        .await
        .ok()
        .flatten()
    else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({"ok": false, "error": "Server not found"})),
        )
            .into_response();
    };

    let container = match docker::get_container(&state.docker, &docker_id).await {
        Ok(mut c) => {
            c.db_id = db_id;
            c.name = db_name.clone();
            c
        }
        Err(e) => {
            error!("api_server_detail get_container {}: {}", docker_id, e);
            docker::ContainerInfo {
                id: docker_id.clone(),
                short_id: docker_id.chars().take(12).collect(),
                name: db_name.clone(),
                status: "Unavailable".to_string(),
                state: "unknown".to_string(),
                cpu_usage: "-".to_string(),
                ram_usage: "-".to_string(),
                db_id,
                owner: String::new(),
            }
        }
    };

    let user = auth::current_user(&state, &jar).await;
    let is_admin = auth::is_admin_session(&state, &jar).await;
    let owner_id = db::get_server_owner_by_db_id(&state.db, db_id)
        .await
        .ok()
        .flatten()
        .unwrap_or(-1);
    let is_owner = user.as_ref().map(|u| u.id == owner_id).unwrap_or(false);

    let mut caps = serde_json::Map::new();
    for perm in db::SERVER_MEMBER_PERMISSIONS {
        let can_read = auth::can_access_server_permission(&state, &jar, db_id, perm, false).await;
        let can_write = auth::can_access_server_permission(&state, &jar, db_id, perm, true).await;
        let mode = if can_write {
            "write"
        } else if can_read {
            "read"
        } else {
            "none"
        };
        caps.insert((*perm).to_string(), serde_json::json!(mode));
    }

    let sftp_enabled = db::get_panel_setting_bool(&state.db, "sftp_enabled").await;
    let sftp_port = {
        let v = db::get_panel_setting(&state.db, "sftp_port").await;
        if v.trim().is_empty() {
            "2022".to_string()
        } else {
            v
        }
    };
    let username = user.map(|u| u.username).unwrap_or_default();
    let max_backups = db::get_server_max_backups(&state.db, db_id).await;
    let max_schedule_runs = db::schedules::get_server_max_schedule_runs(&state.db, db_id).await;

    Json(serde_json::json!({
        "ok": true,
        "id": db_id,
        "container": {
            "id": container.id,
            "short_id": container.short_id,
            "name": container.name,
            "state": container.state,
            "status": container.status,
            "db_id": container.db_id,
        },
        "is_admin": is_admin,
        "is_owner": is_owner,
        "can_edit_keys": is_admin || is_owner,
        "permissions": caps,
        "sftp_enabled": sftp_enabled,
        "sftp_port": sftp_port,
        "sftp_username_hint": format!("{db_id}.{username}"),
        "max_backups": max_backups,
        "max_schedule_runs": max_schedule_runs,
    }))
    .into_response()
}

/// GET /api/servers/{id}/networking — JSON view of ports, bandwidth, and UFW flags.
pub async fn api_server_networking(
    State(state): State<AppState>,
    jar: PrivateCookieJar,
    Path(db_id): Path<i64>,
) -> impl IntoResponse {
    if !auth::can_access_server_permission(&state, &jar, db_id, "networking", false).await {
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({"ok": false, "error": "Access denied"})),
        )
            .into_response();
    }

    let Some(docker_id) = db::get_container_id_by_server_id(&state.db, db_id)
        .await
        .ok()
        .flatten()
    else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({"ok": false, "error": "Server not found"})),
        )
            .into_response();
    };

    let bandwidth_mbit = docker::get_bandwidth_limit(&state.docker, &docker_id)
        .await
        .unwrap_or(None);
    let docker_ports: std::collections::HashSet<(u16, u16)> =
        docker::get_port_bindings(&state.docker, &docker_id)
            .await
            .unwrap_or_default()
            .into_iter()
            .collect();
    let db_ports = db::get_port_tags(&state.db, db_id)
        .await
        .unwrap_or_default();
    let mut all_ports: std::collections::BTreeMap<(u16, u16), (String, bool, bool)> =
        std::collections::BTreeMap::new();
    for ((hp, cp), (tag, enabled, ufw_blocked)) in &db_ports {
        all_ports.insert((*hp as u16, *cp as u16), (tag.clone(), *enabled, *ufw_blocked));
    }
    for (hp, cp) in &docker_ports {
        all_ports
            .entry((*hp, *cp))
            .or_insert_with(|| (String::new(), true, false));
    }

    let ports: Vec<serde_json::Value> = all_ports
        .into_iter()
        .map(|((hp, cp), (tag, enabled, ufw_blocked))| {
            serde_json::json!({
                "host_port": hp,
                "container_port": cp,
                "tag": tag,
                "enabled": enabled,
                "ufw_blocked": ufw_blocked,
            })
        })
        .collect();

    let ufw_enabled = db::get_panel_setting_bool(&state.db, "ufw_enabled").await;
    let bandwidth_enabled = db::get_panel_setting_bool(&state.db, "bandwidth_enabled").await;
    let is_admin = auth::is_admin_session(&state, &jar).await;

    Json(serde_json::json!({
        "ok": true,
        "bandwidth_mbit": bandwidth_mbit,
        "ufw_enabled": ufw_enabled,
        "bandwidth_enabled": bandwidth_enabled,
        "is_admin": is_admin,
        "ports": ports,
    }))
    .into_response()
}

/// GET /api/admin/users — list panel users (display-safe, no password hashes).
pub async fn api_admin_users_list(
    State(state): State<AppState>,
    jar: PrivateCookieJar,
) -> impl IntoResponse {
    let Some(user) = auth::current_user(&state, &jar).await else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({"ok": false, "error": "Authentication required"})),
        )
            .into_response();
    };
    let can_view = auth::role_has_read_permission(&state, &user.role, "tab.users").await
        || auth::role_has_read_permission(&state, &user.role, "users.manage").await
        || auth::role_has_read_permission(&state, &user.role, "servers.create").await
        || auth::role_has_read_permission(&state, &user.role, "servers.edit").await;
    if !can_view {
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({"ok": false, "error": "Insufficient permissions"})),
        )
            .into_response();
    }

    match db::list_users(&state.db).await {
        Ok(users) => {
            let list: Vec<serde_json::Value> = users
                .into_iter()
                .map(|u| {
                    serde_json::json!({
                        "id": u.id,
                        "uid": u.uid,
                        "nickname": u.nickname,
                        "username": u.username,
                        "role": u.role,
                        "created_at": u.created_at,
                    })
                })
                .collect();
            Json(serde_json::json!({"ok": true, "users": list})).into_response()
        }
        Err(e) => {
            error!("api_admin_users_list: {}", e);
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"ok": false, "error": "Failed to list users"})),
            )
                .into_response()
        }
    }
}

/// GET /api/admin/bootstrap — consolidated JSON state for the Admin Control Plane SPA.
pub async fn api_admin_bootstrap(
    State(state): State<AppState>,
    jar: PrivateCookieJar,
) -> impl IntoResponse {
    let Some(user) = auth::current_user(&state, &jar).await else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({"ok": false, "error": "Authentication required"})),
        )
            .into_response();
    };
    let is_root = user.role == "root";

    let containers = docker::list_containers_fast(&state.docker)
        .await
        .unwrap_or_default();
    let total_containers = containers.len();
    let running_containers = containers.iter().filter(|c| c.state == "running").count();
    let stopped_containers = total_containers - running_containers;

    let (docker_version, docker_api_version) = match state.docker.version().await {
        Ok(v) => (
            v.version.unwrap_or_else(|| "unknown".to_string()),
            v.api_version.unwrap_or_else(|| "unknown".to_string()),
        ),
        Err(_) => ("unknown".to_string(), "unknown".to_string()),
    };

    let (docker_os, docker_arch, docker_mem_gb, docker_cpus, docker_storage_driver) =
        match state.docker.info().await {
            Ok(info) => (
                info.operating_system.unwrap_or_else(|| "unknown".to_string()),
                info.architecture.unwrap_or_else(|| "unknown".to_string()),
                format!("{:.1}", info.mem_total.unwrap_or(0) as f64 / 1_073_741_824.0),
                info.ncpu.unwrap_or(0),
                info.driver.unwrap_or_else(|| "unknown".to_string()),
            ),
            Err(_) => (
                "unknown".to_string(),
                "unknown".to_string(),
                "?".to_string(),
                0,
                "unknown".to_string(),
            ),
        };

    let panel_memory_mb = tokio::fs::read_to_string("/proc/self/status")
        .await
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with("VmRSS:"))
                .and_then(|l| l.split_whitespace().nth(1))
                .and_then(|v| v.parse::<u64>().ok())
        })
        .map(|kb| format!("{:.1} MB", kb as f64 / 1024.0))
        .unwrap_or_else(|| "N/A".to_string());

    let (kernel_version, host_uptime, host_load_avg) = host_proc_info().await;
    let (host_ram_used_gb, host_ram_total_gb, host_swap_used_gb, host_swap_total_gb) =
        host_mem_info().await;
    let ZramInfo {
        active: zram_active,
        devices: zram_devices,
        disk_mb: zram_disk_mb,
        orig_mb: zram_orig_mb,
        compr_mb: zram_compr_mb,
        ratio: zram_ratio,
        algorithm: zram_algorithm,
    } = host_zram_info().await;

    let users_count = db::user_count(&state.db).await.unwrap_or(0);
    let all_nodes = db::list_nodes(&state.db).await.unwrap_or_default();
    let nodes_total = all_nodes.len();
    let nodes_online = all_nodes
        .iter()
        .filter(|n| n.status == "online" || state.node_tunnels.is_connected(n.id))
        .count();
    let has_service_api_key = !db::get_service_api_key(&state.db, &state.db_key)
        .await
        .trim()
        .is_empty();
    let panel_name = {
        let v = db::get_panel_setting(&state.db, "panel_name").await;
        if v.trim().is_empty() { "Yunexal Panel".to_string() } else { v }
    };
    let panel_accent = {
        let v = db::get_panel_setting(&state.db, "panel_accent").await;
        if v.trim().is_empty() { "#3b82f6".to_string() } else { v }
    };
    let docker_default_quota = {
        let v = db::get_panel_setting(&state.db, "docker_default_quota").await;
        if v.trim().is_empty() { "15".to_string() } else { v }
    };
    let sftp_port = {
        let v = db::get_panel_setting(&state.db, "sftp_port").await;
        if v.trim().is_empty() { "2022".to_string() } else { v }
    };
    let notif_webhook_url = if is_root {
        db::get_panel_setting(&state.db, "notifications_webhook_url").await
    } else {
        String::new()
    };
    let notif_email_to = if is_root {
        db::get_panel_setting(&state.db, "notifications_email_to").await
    } else {
        String::new()
    };

    Json(serde_json::json!({
        "ok": true,
        "summary": {
            "total_containers": total_containers,
            "running_containers": running_containers,
            "stopped_containers": stopped_containers,
            "users_count": users_count,
            "nodes_total": nodes_total,
            "nodes_online": nodes_online,
        },
        "docker": {
            "engine": state.runtime_engine.as_str(),
            "available": state.runtime_available,
            "version": docker_version,
            "api_version": docker_api_version,
            "os": docker_os,
            "arch": docker_arch,
            "mem_gb": docker_mem_gb,
            "cpus": docker_cpus,
            "storage_driver": docker_storage_driver,
        },
        "host": {
            "kernel": kernel_version,
            "uptime": host_uptime,
            "load_avg": host_load_avg,
            "ram_used_gb": host_ram_used_gb,
            "ram_total_gb": host_ram_total_gb,
            "swap_used_gb": host_swap_used_gb,
            "swap_total_gb": host_swap_total_gb,
        },
        "zram": {
            "active": zram_active,
            "devices": zram_devices,
            "disk_mb": zram_disk_mb,
            "orig_mb": zram_orig_mb,
            "compr_mb": zram_compr_mb,
            "ratio": zram_ratio,
            "algorithm": zram_algorithm,
        },
        "panel": {
            "version": env!("CARGO_PKG_VERSION"),
            "mode": state.panel_mode.as_str(),
            "engine": state.runtime_engine.as_str(),
            "listen_addr": state.listen_addr,
            "memory_mb": panel_memory_mb,
            "name": panel_name,
            "accent": panel_accent,
        },
        "settings": {
            "ufw_enabled": db::get_panel_setting_bool(&state.db, "ufw_enabled").await,
            "bandwidth_enabled": db::get_panel_setting_bool(&state.db, "bandwidth_enabled").await,
            "docker_default_quota": docker_default_quota,
            "container_storage_path": db::get_panel_setting(&state.db, "container_storage_path").await,
            "storage_unsafe_override": db::get_panel_setting_bool(&state.db, "storage_unsafe_override").await,
            "sftp_enabled": db::get_panel_setting_bool(&state.db, "sftp_enabled").await,
            "sftp_port": sftp_port,
            "has_service_api_key": has_service_api_key,
        },
        "notifications": {
            "enabled": db::get_panel_setting_bool(&state.db, "notifications_enabled").await,
            "webhook_url": notif_webhook_url,
            "email_to": notif_email_to,
            "on_server_down": db::get_panel_setting_bool(&state.db, "notifications_on_server_down").await,
            "on_disk_high": db::get_panel_setting_bool(&state.db, "notifications_on_disk_high").await,
            "on_user_create": db::get_panel_setting_bool(&state.db, "notifications_on_user_create").await,
        },
    }))
    .into_response()
}

/// GET /api/admin/servers/{id} — JSON data for Admin Container Editor.
pub async fn api_admin_server_detail(
    State(state): State<AppState>,
    Path(db_id): Path<i64>,
) -> impl IntoResponse {
    let Some((docker_id, db_name)) = db::get_server_info_by_db_id(&state.db, db_id)
        .await
        .ok()
        .flatten()
    else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({"ok": false, "error": "Server not found"})),
        )
            .into_response();
    };

    let container = match docker::get_container(&state.docker, &docker_id).await {
        Ok(mut c) => {
            c.name = db_name;
            c.db_id = db_id;
            c
        }
        Err(e) => {
            return (
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({"ok": false, "error": format!("Container not found: {e}")})),
            )
                .into_response();
        }
    };

    let full_config = match docker::inspect_full(&state.docker, &container.id).await {
        Ok(c) => c,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"ok": false, "error": format!("Inspect failed: {e}")})),
            )
                .into_response();
        }
    };

    let current_storage_source = match docker::get_volume_dir(&state.docker, &container.id).await {
        Ok(v) if !v.trim().is_empty() => {
            let raw = v.trim();
            let path = if std::path::Path::new(raw).is_absolute() {
                std::path::PathBuf::from(raw)
            } else {
                docker::volume_dir_to_path(raw)
            };
            path.to_string_lossy().to_string()
        }
        _ => String::new(),
    };
    let current_storage_base = std::path::Path::new(&current_storage_source)
        .parent()
        .and_then(|p| p.to_str())
        .unwrap_or("")
        .to_string();

    let owner_id = db::get_server_owner(&state.db, &container.id)
        .await
        .ok()
        .flatten()
        .unwrap_or(0);
    let disk_limit = full_config
        .labels
        .get("yunexal.disk_limit")
        .map(|v| v.trim().to_string())
        .unwrap_or_default();
    let bandwidth_mbit = docker::get_bandwidth_limit(&state.docker, &container.id)
        .await
        .ok()
        .flatten()
        .map(|v| v.to_string())
        .unwrap_or_default();
    let max_schedule_runs = db::schedules::get_server_max_schedule_runs(&state.db, db_id).await;
    let max_backups = db::get_server_max_backups(&state.db, db_id).await;

    let users: Vec<serde_json::Value> = db::list_users(&state.db)
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|u| {
            serde_json::json!({
                "id": u.id,
                "uid": u.uid,
                "nickname": u.nickname,
                "username": u.username,
                "role": u.role,
            })
        })
        .collect();

    Json(serde_json::json!({
        "ok": true,
        "id": db_id,
        "container": {
            "id": container.id,
            "short_id": container.short_id,
            "name": container.name,
            "state": container.state,
            "status": container.status,
            "db_id": container.db_id,
        },
        "edit": {
            "name": container.name,
            "image": full_config.image,
            "env": full_config.env,
            "ports": full_config.ports,
            "cpu": full_config.cpu,
            "memory_mb": full_config.memory_mb,
            "disk_limit": disk_limit,
            "bandwidth_mbit": bandwidth_mbit,
            "owner_id": owner_id,
            "max_schedule_runs": max_schedule_runs,
            "max_backups": max_backups,
        },
        "current_storage_source": current_storage_source,
        "current_storage_base": current_storage_base,
        "users": users,
    }))
    .into_response()
}

/// GET /api/openapi.json — OpenAPI 3.1 machine-readable specification for SDKs and integrations.
pub async fn api_openapi_spec() -> impl IntoResponse {
    const ROUTES: &[(&str, &str, &str, bool)] = &[
        ("/api/meta", "get", "Public panel metadata and version", true),
        ("/api/me", "get", "Authenticated user profile and RBAC permissions", false),
        ("/api/auth/login", "post", "Authenticate with username/UID and password", true),
        ("/api/auth/logout", "post", "Revoke current session cookie", false),
        ("/api/auth/service-login", "post", "Exchange API key for session cookie", true),
        ("/api/dashboard", "get", "List accessible containers", false),
        ("/api/user/change-password", "post", "Change own password and invalidate sessions", false),
        ("/api/user/devices", "get", "List active device sessions", false),
        ("/api/user/devices/logout", "post", "Revoke a remote device session", false),
        ("/api/servers/create", "post", "Create a Docker server container", false),
        ("/api/servers/{id}", "get", "Get server details and effective permissions", false),
        ("/api/servers/{id}/start", "post", "Start server container", false),
        ("/api/servers/{id}/stop", "post", "Stop server container", false),
        ("/api/servers/{id}/restart", "post", "Restart server container", false),
        ("/api/servers/{id}/kill", "post", "Force-kill server container", false),
        ("/api/servers/{id}/rename", "post", "Rename server display name", false),
        ("/api/servers/{id}/delete", "post", "Delete container, volume, backups, and DB record", false),
        ("/api/servers/{id}/stats", "get", "Point-in-time CPU/RAM/Net/Block stats", false),
        ("/api/servers/{id}/disk", "get", "Volume disk usage and quota", false),
        ("/api/servers/{id}/factory-reset", "post", "Wipe volume and re-seed image files", false),
        ("/api/servers/{id}/env", "get", "Read environment variables and visibility rules", false),
        ("/api/servers/{id}/env", "post", "Update environment variables and recreate container", false),
        ("/api/servers/{id}/env/permissions", "post", "Set user visibility/editability for an ENV key", false),
        ("/api/servers/{id}/networking", "get", "List port mappings, bandwidth limit, and UFW status", false),
        ("/api/servers/{id}/bandwidth", "get", "Get bandwidth limit (Mbit/s)", false),
        ("/api/servers/{id}/bandwidth", "post", "Set bandwidth limit (Mbit/s)", false),
        ("/api/servers/{id}/ports/add", "post", "Add host-to-container port mapping", false),
        ("/api/servers/{id}/ports/remove", "post", "Remove port mapping", false),
        ("/api/servers/{id}/ports/tag", "post", "Update port tag", false),
        ("/api/servers/{id}/ports/toggle", "post", "Enable or disable a port mapping", false),
        ("/api/servers/{id}/ports/ufw", "post", "Block or unblock port via UFW", false),
        ("/api/servers/{id}/files/list-json", "get", "List directory entries in server volume", false),
        ("/api/servers/{id}/files/read", "get", "Read text file content (up to 5 MiB)", false),
        ("/api/servers/{id}/files/save", "post", "Save text file content", false),
        ("/api/servers/{id}/files/create", "post", "Create file or directory", false),
        ("/api/servers/{id}/files/delete", "post", "Delete file or directory", false),
        ("/api/servers/{id}/files/bulk-delete", "post", "Delete multiple paths", false),
        ("/api/servers/{id}/files/rename", "post", "Rename file or directory", false),
        ("/api/servers/{id}/files/copy", "post", "Copy file or directory", false),
        ("/api/servers/{id}/files/move", "post", "Move file or directory", false),
        ("/api/servers/{id}/files/upload", "post", "Multipart file upload", false),
        ("/api/servers/{id}/files/upload-chunk", "post", "Upload large-file chunk", false),
        ("/api/servers/{id}/files/upload-complete", "post", "Finalize chunked upload", false),
        ("/api/servers/{id}/files/archive", "post", "Create .tar.gz archive", false),
        ("/api/servers/{id}/files/extract", "post", "Extract archive", false),
        ("/api/servers/{id}/files/download", "get", "Download file", false),
        ("/api/servers/{id}/files/download-bulk", "post", "Download selected paths as archive", false),
        ("/api/servers/{id}/backups", "get", "List server backups", false),
        ("/api/servers/{id}/backups/create", "post", "Create .tar.gz volume backup", false),
        ("/api/servers/{id}/backups/restore", "post", "Upload and restore .tar.gz backup", false),
        ("/api/servers/{id}/backups/{filename}/download", "get", "Download backup archive", false),
        ("/api/servers/{id}/backups/{filename}/delete", "post", "Delete backup archive", false),
        ("/api/servers/{id}/schedules", "get", "List schedules", false),
        ("/api/servers/{id}/schedules", "post", "Create schedule", false),
        ("/api/servers/{id}/schedules/{sid}/update", "post", "Update schedule", false),
        ("/api/servers/{id}/schedules/{sid}/delete", "post", "Delete schedule", false),
        ("/api/servers/{id}/schedules/{sid}/toggle", "post", "Toggle schedule enabled state", false),
        ("/api/servers/{id}/schedules/{sid}/runs", "get", "List schedule run history", false),
        ("/api/servers/{id}/schedules/{sid}/run-now", "post", "Trigger immediate schedule execution", false),
        ("/api/servers/{id}/members", "get", "List server members and permissions", false),
        ("/api/servers/{id}/members/add", "post", "Add server member by UID", false),
        ("/api/servers/{id}/members/{user_id}/permissions", "post", "Set member permission mode", false),
        ("/api/servers/{id}/members/{user_id}/remove", "post", "Remove server member", false),
        ("/api/servers/{id}/audit", "get", "Paginated server audit log", false),
        ("/api/servers/{id}/audit/download", "get", "Export server audit log as plain text", false),
        ("/api/admin/bootstrap", "get", "Consolidated admin overview, host, Docker, settings, and notifications state", false),
        ("/api/admin/overview", "get", "Live admin summary metrics", false),
        ("/api/admin/containers", "get", "List all managed containers", false),
        ("/api/admin/stop-all", "post", "Stop all running containers", false),
        ("/api/admin/servers/{id}", "get", "Inspect container configuration for editing", false),
        ("/api/admin/servers/{id}/edit", "post", "Edit container config, resources, ports, ENV, quotas", false),
        ("/api/admin/users", "get", "List all users", false),
        ("/api/admin/users", "post", "Create user", false),
        ("/api/admin/users/{id}/delete", "post", "Delete user", false),
        ("/api/admin/users/{id}/set-password", "post", "Reset user password", false),
        ("/api/admin/users/{id}/set-role", "post", "Change user role", false),
        ("/api/admin/roles", "get", "List roles and permission policies", false),
        ("/api/admin/roles", "post", "Create custom role", false),
        ("/api/admin/roles/{name}/permissions", "post", "Update role permission policy and color", false),
        ("/api/admin/roles/{name}/delete", "post", "Delete custom role", false),
        ("/api/admin/images", "get", "List Docker images", false),
        ("/api/admin/images/pull", "post", "Pull Docker image", false),
        ("/api/admin/images/{ref}/delete", "post", "Delete Docker image", false),
        ("/api/admin/images/{ref}/duplicate", "post", "Duplicate Docker image", false),
        ("/api/admin/images/{ref}/env", "get", "Get image ENV overrides", false),
        ("/api/admin/images/{ref}/env", "post", "Set image ENV overrides", false),
        ("/api/admin/audit", "get", "Global paginated audit log", false),
        ("/api/admin/settings", "post", "Update root panel setting", false),
        ("/api/admin/notifications/test", "post", "Send SSRF-validated test webhook", false),
        ("/api/admin/ufw/status", "get", "Get host UFW status", false),
        ("/api/admin/ufw/toggle", "post", "Enable or disable host UFW", false),
        ("/api/admin/storage/stats", "get", "Host and Docker disk stats", false),
        ("/api/admin/storage/daemon", "post", "Update Docker overlay2.size quota", false),
        ("/api/admin/storage/mounts", "get", "List ext4 mount points", false),
        ("/api/admin/storage/disks", "get", "List eligible non-system partitions", false),
        ("/api/admin/storage/change-fs", "post", "Format partition to ext4", false),
        ("/api/admin/storage/migrate", "post", "Migrate container volume across disks", false),
        ("/api/admin/db-integrity", "post", "Clean orphaned DB records (fails closed if Docker down)", false),
        ("/api/admin/theme/favicon", "post", "Upload custom favicon", false),
        ("/api/admin/updates/check", "get", "Check GitHub releases for updates", false),
        ("/api/admin/updates/apply", "post", "Download, SHA-256 verify, and apply release binary (root only)", false),
        ("/api/nodes/heartbeat", "post", "Receive telemetry heartbeat from a yunexal-node daemon", true),
        ("/api/nodes/tunnel", "get", "WebSocket outbound reverse-tunnel endpoint for NAT-behind yunexal-node daemons", true),
        ("/api/admin/nodes", "get", "List cluster nodes (Docker & Podman, direct & reverse-tunnel)", false),
        ("/api/admin/nodes", "post", "Register a new cluster node and generate deployment token/config", false),
        ("/api/admin/nodes/{id}/update", "post", "Update cluster node metadata or maintenance mode", false),
        ("/api/admin/nodes/{id}/delete", "post", "Remove an empty cluster node", false),
        ("/api/admin/nodes/{id}/rotate-token", "post", "Rotate node bearer authentication token", false),
        ("/api/admin/nodes/{id}/config", "get", "Fetch ready-to-deploy yunexal-node .env configuration", false),
        ("/api/admin/nodes/{id}/ping", "post", "Probe node /v1/health via direct HTTP or active reverse tunnel", false),
        ("/api/blueprints", "get", "List built-in and custom container blueprints (Docker & Podman)", false),
        ("/api/blueprints/{id}/export", "get", "Export a blueprint as YAML", false),
        ("/api/admin/blueprints", "post", "Create a custom container blueprint", false),
        ("/api/admin/blueprints/{id}/update", "post", "Update a container blueprint", false),
        ("/api/admin/blueprints/{id}/delete", "post", "Delete a container blueprint", false),
    ];

    let mut paths = serde_json::Map::new();
    for (path, method, summary, is_public) in ROUTES {
        let entry = paths
            .entry((*path).to_string())
            .or_insert_with(|| serde_json::Value::Object(serde_json::Map::new()));
        if let Some(obj) = entry.as_object_mut() {
            let mut op = serde_json::Map::new();
            op.insert("summary".to_string(), serde_json::json!(summary));
            if *is_public {
                op.insert("security".to_string(), serde_json::json!([]));
            }
            obj.insert((*method).to_string(), serde_json::Value::Object(op));
        }
    }

    Json(serde_json::json!({
        "openapi": "3.1.0",
        "info": {
            "title": "Yunexal Panel API",
            "version": env!("CARGO_PKG_VERSION"),
            "description": "Control-plane HTTP and WebSocket API for Docker server management, RBAC, files, backups, schedules, networking, and host operations."
        },
        "components": {
            "securitySchemes": {
                "BearerApiKey": {
                    "type": "http",
                    "scheme": "bearer",
                    "description": "Service API key (YUNEXAL_API_KEY / PANEL_API_KEY / panel_settings.service_api_key). Optional X-Act-As header selects target username or UID."
                },
                "ApiKeyHeader": {
                    "type": "apiKey",
                    "in": "header",
                    "name": "X-API-Key"
                },
                "SessionCookie": {
                    "type": "apiKey",
                    "in": "cookie",
                    "name": "session"
                }
            }
        },
        "security": [
            { "BearerApiKey": [] },
            { "ApiKeyHeader": [] },
            { "SessionCookie": [] }
        ],
        "paths": paths
    }))
}
