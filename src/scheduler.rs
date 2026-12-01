use bollard::Docker;
use chrono::Utc;
use serde::Deserialize;
use sqlx::{Pool, Sqlite};
use std::time::Duration;
use tracing::{error, info, warn};

use crate::db;
use crate::db::schedules::{self, Schedule};
use crate::docker;
use crate::path_guard::{sanitize_backup_prefix, truncate_utf8};

pub async fn start(pool: Pool<Sqlite>, docker: Docker) {
    info!("Scheduler started");
    let mut interval = tokio::time::interval(Duration::from_secs(30));
    loop {
        interval.tick().await;
        tick(&pool, &docker).await;
    }
}

async fn tick(pool: &Pool<Sqlite>, docker: &Docker) {
    let due = match schedules::list_due_schedules(pool).await {
        Ok(v) => v,
        Err(e) => {
            error!("Scheduler: failed to list due schedules: {e}");
            return;
        }
    };

    for s in due {
        let now = Utc::now().format("%Y-%m-%d %H:%M:%S").to_string();
        let next_run = schedules::compute_next_run(&s.cron_expression);

        if let Err(e) = schedules::update_schedule_after_run(pool, s.id, &now, next_run).await {
            warn!("Scheduler: failed to bump next_run_at for schedule {}: {e}", s.id);
        }

        let pool2 = pool.clone();
        let docker2 = docker.clone();
        tokio::spawn(async move {
            execute(&pool2, &docker2, s).await;
        });
    }
}

pub async fn execute_manual(pool: &Pool<Sqlite>, docker: &Docker, schedule: Schedule) {
    execute(pool, docker, schedule).await;
}

async fn execute(pool: &Pool<Sqlite>, docker: &Docker, schedule: Schedule) {
    let container_id = match db::get_container_id_by_server_id(pool, schedule.server_id).await {
        Ok(Some(cid)) => cid,
        Ok(None) => {
            error!("Scheduler: server {} not found", schedule.server_id);
            return;
        }
        Err(e) => {
            error!("Scheduler: DB error for server {}: {e}", schedule.server_id);
            return;
        }
    };

    let run_id = match schedules::insert_run(pool, schedule.id, "running", None).await {
        Ok(id) => id,
        Err(e) => {
            error!("Scheduler: failed to insert run for schedule {}: {e}", schedule.id);
            return;
        }
    };

    let max_backups = db::get_server_max_backups(pool, schedule.server_id).await;

    let result: Result<String, String> = match schedule.task_type.as_str() {
        "command" => run_command(docker, &container_id, &schedule.task_payload)
            .await
            .map_err(|e| e.to_string()),
        "power" => run_power(docker, &container_id, &schedule.task_payload)
            .await
            .map_err(|e| e.to_string()),
        "backup" => run_backup(docker, &container_id, &schedule.task_payload, Some(max_backups))
            .await
            .map_err(|e| e.to_string()),
        "script" => run_script(docker, &container_id, &schedule.task_payload, max_backups)
            .await
            .map_err(|e| e.to_string()),
        other => Err(format!("Unknown task type: {other}")),
    };

    let (status, output) = match result {
        Ok(msg) => ("success", msg),
        Err(e) => ("error", e),
    };

    if let Err(e) = schedules::finish_run(pool, run_id, status, &output).await {
        error!("Scheduler: failed to finish run {run_id}: {e}");
    }

    let max_runs = schedules::get_server_max_schedule_runs(pool, schedule.server_id).await;
    let _ = schedules::prune_runs(pool, schedule.server_id, max_runs).await;

    let detail = format!(
        "server={} type={} status={}",
        schedule.server_id, schedule.task_type, status
    );
    let _ = db::audit_log(
        pool,
        "scheduler",
        "schedule.run",
        &schedule.name,
        &detail,
        "127.0.0.1",
        "scheduler",
    )
    .await;
}

async fn run_command(
    docker: &Docker,
    container_id: &str,
    task_payload: &str,
) -> anyhow::Result<String> {
    let payload: serde_json::Value =
        serde_json::from_str(task_payload).unwrap_or(serde_json::json!({}));
    let cmd_str = payload
        .get("cmd")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();

    run_command_text(docker, container_id, &cmd_str).await
}

async fn run_command_text(
    docker: &Docker,
    container_id: &str,
    cmd_str: &str,
) -> anyhow::Result<String> {
    use bollard::exec::{CreateExecOptions, StartExecOptions};
    use futures_util::StreamExt;

    if cmd_str.is_empty() {
        return Err(anyhow::anyhow!("Empty command"));
    }

    let exec_id = docker
        .create_exec(
            container_id,
            CreateExecOptions {
                attach_stdout: Some(true),
                attach_stderr: Some(true),
                cmd: Some(vec!["sh", "-c", cmd_str]),
                ..Default::default()
            },
        )
        .await?
        .id;

    let mut output = String::new();
    if let bollard::exec::StartExecResults::Attached {
        output: mut stream, ..
    } = docker.start_exec(&exec_id, None::<StartExecOptions>).await?
    {
        while let Some(chunk) = stream.next().await {
            match chunk? {
                bollard::container::LogOutput::StdOut { message }
                | bollard::container::LogOutput::StdErr { message } => {
                    if output.len() < 16 * 1024 {
                        output.push_str(&String::from_utf8_lossy(&message));
                    }
                }
                _ => {}
            }
        }
    }

    let output = output.trim().to_string();
    let summary = if output.len() > 500 {
        format!("{}…", truncate_utf8(&output, 500))
    } else {
        output
    };
    Ok(if summary.is_empty() { "OK".into() } else { summary })
}

async fn run_power(
    docker: &Docker,
    container_id: &str,
    task_payload: &str,
) -> anyhow::Result<String> {
    let payload: serde_json::Value =
        serde_json::from_str(task_payload).unwrap_or(serde_json::json!({}));
    let action = payload
        .get("action")
        .and_then(|v| v.as_str())
        .unwrap_or("restart");

    run_power_action(docker, container_id, action).await
}

async fn run_power_action(
    docker: &Docker,
    container_id: &str,
    action: &str,
) -> anyhow::Result<String> {
    match action {
        "start" => {
            docker::start_container(docker, container_id).await?;
            docker::reapply_bandwidth_limit(docker, container_id).await;
            docker::reapply_isolation_rules(docker, container_id).await;
        }
        "stop" => docker::stop_container(docker, container_id).await?,
        "restart" => {
            let _ = docker::stop_container(docker, container_id).await;
            docker::start_container(docker, container_id).await?;
            docker::reapply_bandwidth_limit(docker, container_id).await;
            docker::reapply_isolation_rules(docker, container_id).await;
        }
        "kill" => docker::kill_container(docker, container_id).await?,
        other => return Err(anyhow::anyhow!("Unknown power action: {other}")),
    }

    Ok(format!("{action} completed"))
}

pub async fn run_backup(
    docker: &Docker,
    container_id: &str,
    task_payload: &str,
    retention_limit: Option<i64>,
) -> anyhow::Result<String> {
    let payload: serde_json::Value =
        serde_json::from_str(task_payload).unwrap_or(serde_json::json!({}));
    let prefix = payload
        .get("prefix")
        .and_then(|v| v.as_str())
        .unwrap_or("backup");

    run_backup_prefix(docker, container_id, prefix, retention_limit).await
}

async fn run_backup_prefix(
    docker: &Docker,
    container_id: &str,
    raw_prefix: &str,
    retention_limit: Option<i64>,
) -> anyhow::Result<String> {
    let volume_dir = docker::get_volume_dir(docker, container_id)
        .await
        .map_err(|e| anyhow::anyhow!("get_volume_dir: {e}"))?;
    let prefix = sanitize_backup_prefix(raw_prefix);

    tokio::task::spawn_blocking(move || -> anyhow::Result<String> {
        use flate2::write::GzEncoder;
        use flate2::Compression;
        use std::fs;

        let volume_path = docker::volume_dir_to_path(&volume_dir);
        let backups_dir = docker::backup_dir_for_volume(&volume_path);
        fs::create_dir_all(&backups_dir)?;

        let ts = Utc::now().format("%Y%m%d-%H%M%S");
        let short_name = format!("{prefix}-{ts}.tar.gz");
        let filename = backups_dir.join(&short_name);

        let file = fs::File::create(&filename)?;
        let gz = GzEncoder::new(file, Compression::default());
        let mut archive = tar::Builder::new(gz);
        // CRITICAL: Never follow symlinks when archiving container volumes (prevents host file exfiltration).
        archive.follow_symlinks(false);

        for entry in fs::read_dir(&volume_path)? {
            let entry = entry?;
            let name = entry.file_name();
            let path = entry.path();
            let rel = name.to_string_lossy().into_owned();
            let meta = fs::symlink_metadata(&path)?;
            if meta.file_type().is_dir() {
                archive.append_dir_all(&rel, &path)?;
            } else {
                archive.append_path_with_name(&path, &rel)?;
            }
        }

        let gz = archive.into_inner()?;
        gz.finish()?;

        // Enforce retention limit (oldest-first) for scheduled backups
        if let Some(limit) = retention_limit {
            if limit > 0 {
                prune_oldest_backups(&backups_dir, limit as usize);
            }
        }

        let meta = fs::metadata(&filename)?;
        let size_mb = meta.len() as f64 / 1_048_576.0;
        Ok(format!("{} ({:.1} MB)", short_name, size_mb))
    })
    .await?
}

fn prune_oldest_backups(backups_dir: &std::path::Path, max_backups: usize) {
    let Ok(rd) = std::fs::read_dir(backups_dir) else {
        return;
    };
    let mut entries: Vec<(std::time::SystemTime, std::path::PathBuf)> = rd
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().ends_with(".tar.gz"))
        .filter_map(|e| {
            let mtime = e.metadata().ok()?.modified().ok()?;
            Some((mtime, e.path()))
        })
        .collect();
    if entries.len() <= max_backups {
        return;
    }
    entries.sort_by_key(|(mtime, _)| *mtime);
    let to_remove = entries.len() - max_backups;
    for (_, path) in entries.into_iter().take(to_remove) {
        let _ = std::fs::remove_file(path);
    }
}

#[derive(Debug, Deserialize)]
struct ScriptPayload {
    steps: Vec<ScriptStep>,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum ScriptStep {
    Command { cmd: String },
    Power { action: String },
    Backup { #[serde(default)] prefix: String },
    Delay { seconds: u64 },
}

async fn run_script(
    docker: &Docker,
    container_id: &str,
    task_payload: &str,
    max_backups: i64,
) -> anyhow::Result<String> {
    let payload: ScriptPayload = serde_json::from_str(task_payload)
        .map_err(|e| anyhow::anyhow!("Invalid script payload: {e}"))?;
    if payload.steps.is_empty() {
        return Err(anyhow::anyhow!("Script needs at least one step"));
    }

    let mut transcript = Vec::new();
    for (index, step) in payload.steps.into_iter().take(25).enumerate() {
        let step_no = index + 1;
        match step {
            ScriptStep::Command { cmd } => {
                transcript.push(format!("[step {step_no}] command: {cmd}"));
                let output = run_command_text(docker, container_id, &cmd)
                    .await
                    .map_err(|e| anyhow::anyhow!("[step {step_no}] command failed: {e}"))?;
                transcript.push(output);
            }
            ScriptStep::Power { action } => {
                transcript.push(format!("[step {step_no}] power: {action}"));
                let output = run_power_action(docker, container_id, &action)
                    .await
                    .map_err(|e| anyhow::anyhow!("[step {step_no}] power failed: {e}"))?;
                transcript.push(output);
            }
            ScriptStep::Backup { prefix } => {
                let safe_prefix = sanitize_backup_prefix(&prefix);
                transcript.push(format!("[step {step_no}] backup: {safe_prefix}"));
                let output = run_backup_prefix(docker, container_id, &safe_prefix, Some(max_backups))
                    .await
                    .map_err(|e| anyhow::anyhow!("[step {step_no}] backup failed: {e}"))?;
                transcript.push(output);
            }
            ScriptStep::Delay { seconds } => {
                let clamped = seconds.clamp(1, 3600);
                transcript.push(format!("[step {step_no}] delay: {clamped}s"));
                tokio::time::sleep(Duration::from_secs(clamped)).await;
            }
        }
    }

    Ok(transcript.join("\n"))
}
