use anyhow::{Context, Result};
use tracing::{info, warn};
use axum_extra::extract::cookie::Key;
use yunexal_panel::{crypto, db, docker, handlers, notifications, password, runtime, scheduler, sftp};
use yunexal_panel::state::AppState;

async fn auto_migrate_legacy_labels(pool: &sqlx::Pool<sqlx::Sqlite>, docker_client: &bollard::Docker) {
    let servers = match db::list_servers_with_container_ids(pool).await {
        Ok(rows) => rows,
        Err(e) => {
            warn!("Skipping startup legacy migration: failed to list servers: {}", e);
            return;
        }
    };

    let mut migrated = 0u64;
    let mut failed = 0u64;

    for (db_id, container_id, name) in servers {
        match docker::ensure_management_labels(docker_client, &container_id).await {
            Ok(true) => {
                migrated += 1;
                let _ = db::audit_log(
                    pool,
                    "system",
                    "container.label_autofix",
                    &name,
                    &format!("db_id={} container_id={}", db_id, container_id),
                    "127.0.0.1",
                    "startup",
                )
                .await;
            }
            Ok(false) => {}
            Err(e) => {
                failed += 1;
                warn!(
                    "Legacy label migration failed for db_id={} container={}: {}",
                    db_id,
                    container_id,
                    e
                );
            }
        }
    }

    if migrated > 0 || failed > 0 {
        info!(
            "Startup legacy migration finished: migrated={} failed={}",
            migrated,
            failed
        );
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    // 1. Load .env
    dotenvy::dotenv().ok();

    // 2. Initialize logging
    tracing_subscriber::fmt()
        .with_env_filter("yunexal_panel=debug,tower_http=debug,axum=debug")
        .init();

    // Check for --seed flag: seed DB then exit (used by setup.sh)
    let seed_only = std::env::args().any(|a| a == "--seed");

    if seed_only {
        // Credentials are only needed here, during initial setup.
        let auth_username = std::env::var("PANEL_USERNAME")
            .context("PANEL_USERNAME not set")?;
        let auth_password = std::env::var("PANEL_PASSWORD")
            .context("PANEL_PASSWORD not set")?;
        let auth_role = std::env::var("PANEL_ROLE")
            .unwrap_or_else(|_| "admin".to_string());

        let pool = db::init_db().await.context("Database initialization failed")?;
        let hashed = password::hash(&auth_password)
            .context("Failed to hash password")?;
        db::seed_root_user(&pool, &auth_username, &hashed, &auth_role).await?;
        println!("✓ Database seeded: user '{}' with role '{}'.", auth_username, auth_role);
        return Ok(());
    }

    info!("Starting Yunexal Panel...");

    // 3. Read config from env
    let panel_port: u16 = std::env::var("PANEL_PORT")
        .unwrap_or_else(|_| "3000".to_string())
        .parse()
        .context("PANEL_PORT must be a valid port number")?;
    let listen_addr = format!("0.0.0.0:{}", panel_port);

    let cookie_secret = std::env::var("COOKIE_SECRET")
        .context("COOKIE_SECRET not set in .env")?;
    // Key::from requires ≥64 bytes; our hex-encoded 64-byte secret is 128 ASCII chars → 128 bytes.
    let cookie_key = Key::from(cookie_secret.as_bytes());
    let db_key = crypto::derive_db_key(&cookie_secret);

    // 4. Initialize Database
    let pool = db::init_db().await.context("Database initialization failed")?;

    // Verify the DB encryption key matches the canary — fails hard if COOKIE_SECRET was rotated
    // without re-encrypting the DB first.
    db::verify_or_init_canary(&pool, &db_key)
        .await
        .context("DB encryption key check failed — run: yunexal-setup --rekey --old-secret <prev>")?;

    match db::migrate_legacy_encrypted_values(&pool, &db_key).await {
        Ok(count) if count > 0 => {
            info!("DB encryption migration applied to {} legacy row(s).", count);
        }
        Ok(_) => {}
        Err(e) => {
            warn!("DB encryption migration skipped due to error: {}", e);
        }
    }

    // 5. Initialize Container Engine (Docker or Podman; optional in `panel` control-plane-only mode)
    let panel_mode = runtime::PanelMode::from_env();
    let rt = runtime::connect_runtime(panel_mode == runtime::PanelMode::Panel)
        .await
        .context("Container engine init failed")?;
    let docker_client = rt.client.clone();

    if rt.available {
        if let Ok(version) = docker_client.version().await {
            info!(
                "Connected to {} ({}): {:?}",
                rt.engine.display_name(),
                rt.socket_path,
                version.version.unwrap_or_default()
            );
        }
        auto_migrate_legacy_labels(&pool, &docker_client).await;
    } else {
        info!(
            "Running in PANEL_MODE={} without a local container engine; managing remote yunexal-node daemons.",
            panel_mode.as_str()
        );
    }

    // 6. Create App State
    let state = AppState::new(
        pool.clone(),
        docker_client.clone(),
        cookie_key,
        db_key,
        listen_addr.clone(),
    )
    .with_runtime(panel_mode, rt.engine, rt.available);

    // Spawn background scheduler
    {
        let sched_pool = pool.clone();
        let sched_docker = docker_client.clone();
        tokio::spawn(async move {
            scheduler::start(sched_pool, sched_docker).await;
        });
    }

    // Spawn background notification monitor (server_down, disk_high)
    {
        let notif_pool = pool.clone();
        let notif_docker = docker_client.clone();
        tokio::spawn(async move {
            notifications::start_monitor(notif_pool, notif_docker).await;
        });
    }

    // 7. Start SFTP server (if enabled)
    if db::get_panel_setting_bool(&pool, "sftp_enabled").await {
        let sftp_port: u16 = db::get_panel_setting(&pool, "sftp_port")
            .await
            .parse()
            .unwrap_or(2022);

        let host_key_pem = match db::get_sftp_host_key(&pool, &db_key).await {
            Some(pem) => pem,
            None => {
                match sftp::generate_host_key() {
                    Ok(pem) => {
                        if let Err(e) = db::set_sftp_host_key(&pool, &pem, &db_key).await {
                            warn!("Could not persist SFTP host key: {e}");
                        }
                        pem
                    }
                    Err(e) => {
                        warn!("SFTP disabled: could not generate host key: {e}");
                        String::new()
                    }
                }
            }
        };

        if !host_key_pem.is_empty() {
            let sftp_pool = pool.clone();
            let sftp_docker = docker_client.clone();
            let sftp_attempts = state.login_attempts.clone();
            tokio::spawn(async move {
                if let Err(e) = sftp::start(sftp_pool, sftp_docker, sftp_attempts, sftp_port, host_key_pem).await {
                    warn!("SFTP server error: {e}");
                }
            });
        }
    }

    // 7. Setup Router
    let app = handlers::create_router(state);

    // 8. Run Server
    let listener = tokio::net::TcpListener::bind(&listen_addr).await?;
    info!("Server running on http://{}", listen_addr);

    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .await?;

    Ok(())
}
