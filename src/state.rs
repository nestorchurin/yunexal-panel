use bollard::Docker;
use sqlx::{Pool, Sqlite};
use dashmap::DashMap;
use std::sync::Arc;
use std::time::Instant;
use axum::extract::FromRef;
use axum_extra::extract::cookie::Key;
use crate::nodes::NodeTunnelRegistry;
use crate::runtime::{ContainerEngine, PanelMode};

/// Per-IP login attempt tracker: (failed_count, last_attempt_time).
pub type LoginAttempts = Arc<DashMap<String, (u32, Instant)>>;

/// Maximum failed login attempts before lockout.
pub const MAX_LOGIN_ATTEMPTS: u32 = 5;
/// Lockout window in seconds — attempts reset after this.
pub const LOGIN_WINDOW_SECS: u64 = 60;
/// Threshold at which expired entries are pruned from `login_attempts`.
const LOGIN_MAP_PRUNE_THRESHOLD: usize = 256;
/// Hard upper bound to prevent unbounded memory growth under distributed IP floods.
const LOGIN_MAP_MAX_ENTRIES: usize = 4096;

#[derive(Clone)]
pub struct AppState {
    pub db: Pool<Sqlite>,
    pub docker: Docker,
    #[allow(dead_code)]
    pub cache: Arc<DashMap<String, String>>,
    pub cookie_key: Key,
    /// Derived AES-256 key for column encryption (SHA-256 of COOKIE_SECRET).
    pub db_key: [u8; 32],
    /// The address the server is listening on, e.g. "0.0.0.0:3000".
    pub listen_addr: String,
    /// Per-IP failed-login counter for brute-force protection.
    pub login_attempts: LoginAttempts,
    /// Active outbound WebSocket reverse tunnels from remote `yunexal-node` daemons.
    pub node_tunnels: NodeTunnelRegistry,
    /// Panel operating mode (`lite` | `panel` | `hybrid`).
    pub panel_mode: PanelMode,
    /// Active local container runtime engine (`docker` | `podman`).
    pub runtime_engine: ContainerEngine,
    /// Whether the local container engine socket is reachable.
    pub runtime_available: bool,
}

impl AppState {
    pub fn new(
        db: Pool<Sqlite>,
        docker: Docker,
        cookie_key: Key,
        db_key: [u8; 32],
        listen_addr: String,
    ) -> Self {
        Self {
            db,
            docker,
            cache: Arc::new(DashMap::new()),
            cookie_key,
            db_key,
            listen_addr,
            login_attempts: Arc::new(DashMap::new()),
            node_tunnels: NodeTunnelRegistry::new(),
            panel_mode: PanelMode::Lite,
            runtime_engine: ContainerEngine::Docker,
            runtime_available: true,
        }
    }

    pub fn with_runtime(
        mut self,
        panel_mode: PanelMode,
        runtime_engine: ContainerEngine,
        runtime_available: bool,
    ) -> Self {
        self.panel_mode = panel_mode;
        self.runtime_engine = runtime_engine;
        self.runtime_available = runtime_available;
        self
    }

    /// Evicts expired IP lockout entries so the map cannot grow without bound.
    fn prune_expired_attempts(&self, now: Instant) {
        self.login_attempts
            .retain(|_, (_, last)| now.duration_since(*last).as_secs() <= LOGIN_WINDOW_SECS);
        if self.login_attempts.len() >= LOGIN_MAP_MAX_ENTRIES {
            // Still at cap after pruning expired entries — drop unlocked entries first.
            self.login_attempts
                .retain(|_, (count, _)| *count >= MAX_LOGIN_ATTEMPTS);
        }
    }

    /// Record a failed login attempt for the given IP. Returns true if now locked out.
    pub fn record_failed_login(&self, ip: &str) -> bool {
        let now = Instant::now();
        if self.login_attempts.len() >= LOGIN_MAP_PRUNE_THRESHOLD {
            self.prune_expired_attempts(now);
        }
        let mut entry = self.login_attempts.entry(ip.to_string()).or_insert((0, now));
        let (count, last) = entry.value_mut();
        if now.duration_since(*last).as_secs() > LOGIN_WINDOW_SECS {
            // Window expired — reset counter.
            *count = 1;
            *last = now;
        } else {
            *count += 1;
            *last = now;
        }
        *count >= MAX_LOGIN_ATTEMPTS
    }

    /// Returns true if the IP is currently rate-limited.
    pub fn is_login_locked(&self, ip: &str) -> bool {
        if let Some(entry) = self.login_attempts.get(ip) {
            let (count, last) = entry.value();
            if *count >= MAX_LOGIN_ATTEMPTS {
                return Instant::now().duration_since(*last).as_secs() <= LOGIN_WINDOW_SECS;
            }
        }
        false
    }

    /// Clear the failed-login counter for the given IP (on successful login).
    pub fn clear_login_attempts(&self, ip: &str) {
        self.login_attempts.remove(ip);
    }
}

// Allows PrivateCookieJar to extract Key from AppState.
impl FromRef<AppState> for Key {
    fn from_ref(state: &AppState) -> Key {
        state.cookie_key.clone()
    }
}
