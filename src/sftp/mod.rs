mod session;

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use anyhow::Result;
use russh::server::{Auth, Msg, Server as RusshServer, Session};
use russh::{Channel, ChannelId};
use sqlx::SqlitePool;
use tokio::sync::Mutex;
use tracing::{info, warn};

use crate::state::{LoginAttempts, LOGIN_WINDOW_SECS, MAX_LOGIN_ATTEMPTS};
use crate::{db, docker, password};

// ── SSH session (per connection) ──────────────────────────────────────────────

struct SshSession {
    pool: SqlitePool,
    docker: bollard::Docker,
    login_attempts: LoginAttempts,
    remote_ip: String,
    volume_path: Option<PathBuf>,
    can_write: bool,
    channels: Arc<Mutex<HashMap<ChannelId, Channel<Msg>>>>,
}

impl SshSession {
    async fn take_channel(&mut self, id: ChannelId) -> Option<Channel<Msg>> {
        self.channels.lock().await.remove(&id)
    }

    fn is_ip_locked(&self) -> bool {
        if let Some(entry) = self.login_attempts.get(&self.remote_ip) {
            let (count, last) = entry.value();
            if *count >= MAX_LOGIN_ATTEMPTS {
                return Instant::now().duration_since(*last).as_secs() <= LOGIN_WINDOW_SECS;
            }
        }
        false
    }

    fn record_failed(&self) -> bool {
        let now = Instant::now();
        if self.login_attempts.len() >= 256 {
            self.login_attempts
                .retain(|_, (_, last)| now.duration_since(*last).as_secs() <= LOGIN_WINDOW_SECS);
        }
        let mut entry = self
            .login_attempts
            .entry(self.remote_ip.clone())
            .or_insert((0, now));
        let (count, last) = entry.value_mut();
        if now.duration_since(*last).as_secs() > LOGIN_WINDOW_SECS {
            *count = 1;
            *last = now;
        } else {
            *count += 1;
            *last = now;
        }
        *count >= MAX_LOGIN_ATTEMPTS
    }

    fn clear_attempts(&self) {
        self.login_attempts.remove(&self.remote_ip);
    }
}

impl russh::server::Handler for SshSession {
    type Error = anyhow::Error;

    async fn auth_password(&mut self, user: &str, pw: &str) -> Result<Auth, Self::Error> {
        if self.is_ip_locked() {
            warn!("SFTP auth rate-limited for IP {}", self.remote_ip);
            let _ = db::audit_log(
                &self.pool,
                user,
                "sftp.login_locked",
                "",
                "",
                &self.remote_ip,
                "sftp",
            )
            .await;
            return Ok(Auth::reject());
        }

        let Some((server_id_str, username)) = user.split_once('.') else {
            password::verify_dummy_async(pw.to_string()).await;
            self.record_failed();
            return Ok(Auth::reject());
        };
        let Ok(server_id) = server_id_str.parse::<i64>() else {
            password::verify_dummy_async(pw.to_string()).await;
            self.record_failed();
            return Ok(Auth::reject());
        };

        let info = match db::get_sftp_auth_info(&self.pool, server_id, username).await {
            Ok(Some(i)) => i,
            Ok(None) => {
                password::verify_dummy_async(pw.to_string()).await;
                self.record_failed();
                let _ = db::audit_log(
                    &self.pool,
                    username,
                    "sftp.login_failed",
                    &format!("#{}", server_id),
                    "unknown_user_or_server",
                    &self.remote_ip,
                    "sftp",
                )
                .await;
                return Ok(Auth::reject());
            }
            Err(e) => {
                warn!("SFTP auth DB error: {e}");
                return Ok(Auth::reject());
            }
        };

        if !info.can_read {
            password::verify_dummy_async(pw.to_string()).await;
            self.record_failed();
            let _ = db::audit_log(
                &self.pool,
                username,
                "sftp.login_failed",
                &format!("#{}", server_id),
                "no_files_permission",
                &self.remote_ip,
                "sftp",
            )
            .await;
            return Ok(Auth::reject());
        }

        if !password::verify_async(pw.to_string(), info.password_hash.clone()).await {
            self.record_failed();
            let _ = db::audit_log(
                &self.pool,
                username,
                "sftp.login_failed",
                &format!("#{}", server_id),
                "bad_password",
                &self.remote_ip,
                "sftp",
            )
            .await;
            return Ok(Auth::reject());
        }

        let volume_dir = match docker::get_volume_dir(&self.docker, &info.container_id).await {
            Ok(d) => d,
            Err(e) => {
                warn!("SFTP volume_dir error: {e}");
                return Ok(Auth::reject());
            }
        };
        self.clear_attempts();
        self.volume_path = Some(docker::volume_dir_to_path(&volume_dir));
        self.can_write = info.can_write;
        let _ = db::audit_log(
            &self.pool,
            username,
            "sftp.login",
            &format!("#{}", server_id),
            if info.can_write { "rw" } else { "ro" },
            &self.remote_ip,
            "sftp",
        )
        .await;
        info!("SFTP auth ok: {username} → server {server_id} (write={})", info.can_write);
        Ok(Auth::Accept)
    }

    async fn channel_open_session(
        &mut self,
        channel: Channel<Msg>,
        _session: &mut Session,
    ) -> Result<bool, Self::Error> {
        self.channels.lock().await.insert(channel.id(), channel);
        Ok(true)
    }

    async fn channel_eof(&mut self, channel: ChannelId, session: &mut Session) -> Result<(), Self::Error> {
        session.close(channel)?;
        Ok(())
    }

    async fn subsystem_request(
        &mut self,
        channel_id: ChannelId,
        name: &str,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        if name != "sftp" {
            session.channel_failure(channel_id)?;
            return Ok(());
        }

        let Some(volume_path) = self.volume_path.clone() else {
            session.channel_failure(channel_id)?;
            return Ok(());
        };

        let Some(channel) = self.take_channel(channel_id).await else {
            session.channel_failure(channel_id)?;
            return Ok(());
        };

        session.channel_success(channel_id)?;
        let sftp_session = session::SftpSession::new(volume_path, self.can_write);
        tokio::spawn(async move {
            russh_sftp::server::run(channel.into_stream(), sftp_session).await;
        });
        Ok(())
    }
}

// ── Server factory ────────────────────────────────────────────────────────────

struct SftpServerFactory {
    pool: SqlitePool,
    docker: bollard::Docker,
    login_attempts: LoginAttempts,
}

impl RusshServer for SftpServerFactory {
    type Handler = SshSession;

    fn new_client(&mut self, addr: Option<SocketAddr>) -> Self::Handler {
        let remote_ip = addr
            .map(|a| a.ip().to_string())
            .unwrap_or_else(|| "unknown".to_string());
        SshSession {
            pool: self.pool.clone(),
            docker: self.docker.clone(),
            login_attempts: self.login_attempts.clone(),
            remote_ip,
            volume_path: None,
            can_write: false,
            channels: Arc::new(Mutex::new(HashMap::new())),
        }
    }
}

// ── Public entry point ────────────────────────────────────────────────────────

pub async fn start(
    pool: SqlitePool,
    docker: bollard::Docker,
    login_attempts: LoginAttempts,
    port: u16,
    host_key_pem: String,
) -> Result<()> {
    let private_key = russh::keys::PrivateKey::from_openssh(&host_key_pem)
        .map_err(|e| anyhow::anyhow!("SFTP host key parse error: {e}"))?;

    let config = Arc::new(russh::server::Config {
        auth_rejection_time: std::time::Duration::from_secs(1),
        auth_rejection_time_initial: Some(std::time::Duration::from_secs(0)),
        keys: vec![private_key],
        ..Default::default()
    });

    let mut factory = SftpServerFactory {
        pool,
        docker,
        login_attempts,
    };
    info!("SFTP server listening on 0.0.0.0:{port}");
    factory.run_on_address(config, ("0.0.0.0", port)).await?;
    Ok(())
}

/// Generate a new Ed25519 host key and return it as OpenSSH PEM string.
pub fn generate_host_key() -> Result<String> {
    let key = russh::keys::PrivateKey::random(
        &mut rand::rng(),
        russh::keys::Algorithm::Ed25519,
    )
    .map_err(|e| anyhow::anyhow!("Key generation error: {e}"))?;

    let pem = key
        .to_openssh(russh::keys::ssh_key::LineEnding::LF)
        .map_err(|e| anyhow::anyhow!("Key serialization error: {e}"))?;

    Ok(pem.to_string())
}
