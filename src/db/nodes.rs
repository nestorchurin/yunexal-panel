use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::{FromRow, Pool, Sqlite};

#[derive(Debug, Clone, FromRow, Serialize, Deserialize)]
pub struct NodeRecord {
    pub id: i64,
    pub uid: String,
    pub name: String,
    pub location: String,
    pub fqdn: String,
    pub scheme: String,
    pub daemon_port: i64,
    pub sftp_port: i64,
    /// `direct` | `tunnel` | `local`
    pub connection_mode: String,
    /// `docker` | `podman` | `auto`
    pub engine: String,
    #[serde(skip_serializing)]
    pub token_hash: String,
    #[serde(skip_serializing)]
    pub token_enc: String,
    pub memory_mb: i64,
    pub disk_mb: i64,
    pub cpu_cores: i64,
    pub maintenance_mode: bool,
    pub status: String,
    pub last_heartbeat_at: Option<String>,
    pub agent_version: String,
    pub runtime_version: String,
    pub os_info: String,
    pub storage_fs: String,
    pub created_at: String,
}

#[derive(Debug, Clone, FromRow, Serialize, Deserialize)]
pub struct BlueprintRecord {
    pub id: i64,
    pub slug: String,
    pub name: String,
    pub category: String,
    pub description: String,
    /// `both` | `docker` | `podman`
    pub engine_compat: String,
    pub image: String,
    pub compose_yaml: String,
    pub default_ports: String,
    pub default_env: String,
    pub default_cpu: f64,
    pub default_memory_mb: i64,
    pub default_disk_limit: String,
    pub is_builtin: bool,
    pub created_at: String,
}

pub fn hash_node_token(raw_token: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(raw_token.as_bytes());
    let digest = hasher.finalize();
    digest.iter().map(|b| format!("{:02x}", b)).collect()
}

pub async fn init_nodes_and_blueprints_schema(pool: &Pool<Sqlite>) -> Result<()> {
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS nodes (
            id                INTEGER PRIMARY KEY AUTOINCREMENT,
            uid               TEXT NOT NULL UNIQUE,
            name              TEXT NOT NULL UNIQUE,
            location          TEXT NOT NULL DEFAULT 'default',
            fqdn              TEXT NOT NULL DEFAULT '',
            scheme            TEXT NOT NULL DEFAULT 'http',
            daemon_port       INTEGER NOT NULL DEFAULT 8443,
            sftp_port         INTEGER NOT NULL DEFAULT 2022,
            connection_mode   TEXT NOT NULL DEFAULT 'direct',
            engine            TEXT NOT NULL DEFAULT 'docker',
            token_hash        TEXT NOT NULL,
            token_enc         TEXT NOT NULL,
            memory_mb         INTEGER NOT NULL DEFAULT 0,
            disk_mb           INTEGER NOT NULL DEFAULT 0,
            cpu_cores         INTEGER NOT NULL DEFAULT 0,
            maintenance_mode  INTEGER NOT NULL DEFAULT 0,
            status            TEXT NOT NULL DEFAULT 'pairing',
            last_heartbeat_at TEXT,
            agent_version     TEXT NOT NULL DEFAULT '',
            runtime_version   TEXT NOT NULL DEFAULT '',
            os_info           TEXT NOT NULL DEFAULT '',
            storage_fs        TEXT NOT NULL DEFAULT '',
            created_at        TEXT NOT NULL DEFAULT (datetime('now'))
        );
        "#,
    )
    .execute(pool)
    .await
    .context("Failed to create nodes table")?;

    // Link servers to optional remote node (NULL = local engine in Lite mode)
    let _ = sqlx::query("ALTER TABLE servers ADD COLUMN node_id INTEGER REFERENCES nodes(id) ON DELETE SET NULL")
        .execute(pool)
        .await;

    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS blueprints (
            id                 INTEGER PRIMARY KEY AUTOINCREMENT,
            slug               TEXT NOT NULL UNIQUE,
            name               TEXT NOT NULL,
            category           TEXT NOT NULL DEFAULT 'utility',
            description        TEXT NOT NULL DEFAULT '',
            engine_compat      TEXT NOT NULL DEFAULT 'both',
            image              TEXT NOT NULL,
            compose_yaml       TEXT NOT NULL,
            default_ports      TEXT NOT NULL DEFAULT '',
            default_env        TEXT NOT NULL DEFAULT '',
            default_cpu        REAL NOT NULL DEFAULT 1.0,
            default_memory_mb  INTEGER NOT NULL DEFAULT 512,
            default_disk_limit TEXT NOT NULL DEFAULT '',
            is_builtin         INTEGER NOT NULL DEFAULT 0,
            created_at         TEXT NOT NULL DEFAULT (datetime('now'))
        );
        "#,
    )
    .execute(pool)
    .await
    .context("Failed to create blueprints table")?;

    seed_builtin_blueprints(pool).await?;
    Ok(())
}

async fn seed_builtin_blueprints(pool: &Pool<Sqlite>) -> Result<()> {
    struct Builtin<'a> {
        slug: &'a str,
        name: &'a str,
        category: &'a str,
        description: &'a str,
        engine_compat: &'a str,
        image: &'a str,
        ports: &'a str,
        env: &'a str,
        cpu: f64,
        mem: i64,
        disk: &'a str,
    }

    const ITEMS: &[Builtin<'_>] = &[
        Builtin {
            slug: "minecraft-paper",
            name: "Minecraft Paper",
            category: "game",
            description: "PaperMC Java server with configurable version, RAM, and EULA.",
            engine_compat: "both",
            image: "itzg/minecraft-server:latest",
            ports: "25565:25565/tcp",
            env: "EULA=TRUE\nTYPE=PAPER\nMEMORY=2G\nDIFFICULTY=normal",
            cpu: 2.0,
            mem: 3072,
            disk: "20G",
        },
        Builtin {
            slug: "valheim-dedicated",
            name: "Valheim Dedicated",
            category: "game",
            description: "Valheim dedicated server over UDP 2456-2457.",
            engine_compat: "both",
            image: "lloesche/valheim-server:latest",
            ports: "2456:2456/udp\n2457:2457/udp",
            env: "SERVER_NAME=Yunexal Valheim\nWORLD_NAME=Dedicated\nSERVER_PASS=changeme",
            cpu: 2.0,
            mem: 4096,
            disk: "15G",
        },
        Builtin {
            slug: "factorio-headless",
            name: "Factorio Headless",
            category: "game",
            description: "Factorio multiplayer headless server with RCON port.",
            engine_compat: "both",
            image: "factoriotools/factorio:stable",
            ports: "34197:34197/udp\n27015:27015/tcp",
            env: "UPDATE_MODS_ON_START=false",
            cpu: 2.0,
            mem: 2048,
            disk: "10G",
        },
        Builtin {
            slug: "postgres-16",
            name: "PostgreSQL 16",
            category: "database",
            description: "PostgreSQL 16 Alpine database instance.",
            engine_compat: "both",
            image: "postgres:16-alpine",
            ports: "5432:5432/tcp",
            env: "POSTGRES_USER=app\nPOSTGRES_PASSWORD=changeme\nPOSTGRES_DB=app",
            cpu: 1.0,
            mem: 1024,
            disk: "10G",
        },
        Builtin {
            slug: "redis-7",
            name: "Redis 7",
            category: "database",
            description: "In-memory Redis 7 cache and queue broker on Alpine.",
            engine_compat: "both",
            image: "redis:7-alpine",
            ports: "6379:6379/tcp",
            env: "",
            cpu: 1.0,
            mem: 512,
            disk: "5G",
        },
        Builtin {
            slug: "nodejs-22",
            name: "Node.js 22 Runtime",
            category: "runtime",
            description: "Generic Node.js 22 LTS container for bots, APIs, and web apps.",
            engine_compat: "both",
            image: "node:22-alpine",
            ports: "3000:3000/tcp",
            env: "NODE_ENV=production\nPORT=3000",
            cpu: 1.0,
            mem: 512,
            disk: "5G",
        },
        Builtin {
            slug: "python-312",
            name: "Python 3.12 Runtime",
            category: "runtime",
            description: "Minimal Python 3.12 Alpine container for services and workers.",
            engine_compat: "both",
            image: "python:3.12-alpine",
            ports: "8000:8000/tcp",
            env: "PYTHONUNBUFFERED=1",
            cpu: 1.0,
            mem: 512,
            disk: "5G",
        },
        Builtin {
            slug: "nginx-web",
            name: "Nginx Reverse Proxy / Static",
            category: "web",
            description: "Lightweight Alpine Nginx server for static sites or upstream proxies.",
            engine_compat: "both",
            image: "nginx:alpine",
            ports: "8080:80/tcp",
            env: "",
            cpu: 0.5,
            mem: 256,
            disk: "2G",
        },
    ];

    for item in ITEMS {
        let mut yaml = format!(
            "image: {}\nrestart: unless-stopped\ncpus: {}\nmem_limit: {}m\n",
            item.image, item.cpu, item.mem
        );
        if !item.disk.is_empty() {
            yaml.push_str(&format!("disk_limit: {}\n", item.disk));
        }
        let port_lines: Vec<&str> = item
            .ports
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        if !port_lines.is_empty() {
            yaml.push_str("ports:\n");
            for p in port_lines {
                yaml.push_str(&format!("  - \"{}\"\n", p));
            }
        }
        let env_lines: Vec<&str> = item
            .env
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        if !env_lines.is_empty() {
            yaml.push_str("environment:\n");
            for e in env_lines {
                yaml.push_str(&format!("  - {:?}\n", e));
            }
        }

        let _ = sqlx::query(
            r#"
            INSERT OR IGNORE INTO blueprints
                (slug, name, category, description, engine_compat, image, compose_yaml,
                 default_ports, default_env, default_cpu, default_memory_mb, default_disk_limit, is_builtin)
            VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 1)
            "#,
        )
        .bind(item.slug)
        .bind(item.name)
        .bind(item.category)
        .bind(item.description)
        .bind(item.engine_compat)
        .bind(item.image)
        .bind(&yaml)
        .bind(item.ports)
        .bind(item.env)
        .bind(item.cpu)
        .bind(item.mem)
        .bind(item.disk)
        .execute(pool)
        .await;
    }

    Ok(())
}

// ── Node CRUD ────────────────────────────────────────────────────────────────

#[allow(clippy::too_many_arguments)]
pub async fn create_node(
    pool: &Pool<Sqlite>,
    uid: &str,
    name: &str,
    location: &str,
    fqdn: &str,
    scheme: &str,
    daemon_port: i64,
    sftp_port: i64,
    connection_mode: &str,
    engine: &str,
    token_hash: &str,
    token_enc: &str,
    memory_mb: i64,
    disk_mb: i64,
    cpu_cores: i64,
) -> Result<i64> {
    let id: i64 = sqlx::query_scalar(
        r#"
        INSERT INTO nodes
            (uid, name, location, fqdn, scheme, daemon_port, sftp_port,
             connection_mode, engine, token_hash, token_enc, memory_mb, disk_mb, cpu_cores, status)
        VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 'pairing')
        RETURNING id
        "#,
    )
    .bind(uid)
    .bind(name)
    .bind(location)
    .bind(fqdn)
    .bind(scheme)
    .bind(daemon_port)
    .bind(sftp_port)
    .bind(connection_mode)
    .bind(engine)
    .bind(token_hash)
    .bind(token_enc)
    .bind(memory_mb)
    .bind(disk_mb)
    .bind(cpu_cores)
    .fetch_one(pool)
    .await
    .context("Failed to insert node")?;
    Ok(id)
}

pub async fn list_nodes(pool: &Pool<Sqlite>) -> Result<Vec<NodeRecord>> {
    sqlx::query_as::<_, NodeRecord>("SELECT * FROM nodes ORDER BY id ASC")
        .fetch_all(pool)
        .await
        .context("Failed to list nodes")
}

pub async fn get_node(pool: &Pool<Sqlite>, id: i64) -> Result<Option<NodeRecord>> {
    sqlx::query_as::<_, NodeRecord>("SELECT * FROM nodes WHERE id = ?")
        .bind(id)
        .fetch_optional(pool)
        .await
        .context("Failed to get node by id")
}

pub async fn get_node_by_uid(pool: &Pool<Sqlite>, uid: &str) -> Result<Option<NodeRecord>> {
    sqlx::query_as::<_, NodeRecord>("SELECT * FROM nodes WHERE uid = ?")
        .bind(uid)
        .fetch_optional(pool)
        .await
        .context("Failed to get node by uid")
}

#[allow(clippy::too_many_arguments)]
pub async fn update_node(
    pool: &Pool<Sqlite>,
    id: i64,
    name: &str,
    location: &str,
    fqdn: &str,
    scheme: &str,
    daemon_port: i64,
    sftp_port: i64,
    connection_mode: &str,
    engine: &str,
    memory_mb: i64,
    disk_mb: i64,
    cpu_cores: i64,
    maintenance_mode: bool,
) -> Result<()> {
    sqlx::query(
        r#"
        UPDATE nodes SET
            name = ?, location = ?, fqdn = ?, scheme = ?,
            daemon_port = ?, sftp_port = ?, connection_mode = ?,
            engine = ?, memory_mb = ?, disk_mb = ?, cpu_cores = ?,
            maintenance_mode = ?
        WHERE id = ?
        "#,
    )
    .bind(name)
    .bind(location)
    .bind(fqdn)
    .bind(scheme)
    .bind(daemon_port)
    .bind(sftp_port)
    .bind(connection_mode)
    .bind(engine)
    .bind(memory_mb)
    .bind(disk_mb)
    .bind(cpu_cores)
    .bind(if maintenance_mode { 1i64 } else { 0i64 })
    .bind(id)
    .execute(pool)
    .await
    .context("Failed to update node")?;
    Ok(())
}

pub async fn rotate_node_token(
    pool: &Pool<Sqlite>,
    id: i64,
    token_hash: &str,
    token_enc: &str,
) -> Result<()> {
    sqlx::query("UPDATE nodes SET token_hash = ?, token_enc = ? WHERE id = ?")
        .bind(token_hash)
        .bind(token_enc)
        .bind(id)
        .execute(pool)
        .await
        .context("Failed to rotate node token")?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub async fn record_node_heartbeat(
    pool: &Pool<Sqlite>,
    id: i64,
    engine: &str,
    agent_version: &str,
    runtime_version: &str,
    os_info: &str,
    storage_fs: &str,
    memory_mb: i64,
    disk_mb: i64,
    cpu_cores: i64,
) -> Result<()> {
    sqlx::query(
        r#"
        UPDATE nodes SET
            status = 'online',
            last_heartbeat_at = datetime('now'),
            engine = CASE WHEN ? != '' THEN ? ELSE engine END,
            agent_version = CASE WHEN ? != '' THEN ? ELSE agent_version END,
            runtime_version = CASE WHEN ? != '' THEN ? ELSE runtime_version END,
            os_info = CASE WHEN ? != '' THEN ? ELSE os_info END,
            storage_fs = CASE WHEN ? != '' THEN ? ELSE storage_fs END,
            memory_mb = CASE WHEN ? > 0 THEN ? ELSE memory_mb END,
            disk_mb = CASE WHEN ? > 0 THEN ? ELSE disk_mb END,
            cpu_cores = CASE WHEN ? > 0 THEN ? ELSE cpu_cores END
        WHERE id = ?
        "#,
    )
    .bind(engine).bind(engine)
    .bind(agent_version).bind(agent_version)
    .bind(runtime_version).bind(runtime_version)
    .bind(os_info).bind(os_info)
    .bind(storage_fs).bind(storage_fs)
    .bind(memory_mb).bind(memory_mb)
    .bind(disk_mb).bind(disk_mb)
    .bind(cpu_cores).bind(cpu_cores)
    .bind(id)
    .execute(pool)
    .await
    .context("Failed to record node heartbeat")?;
    Ok(())
}

pub async fn set_node_status(pool: &Pool<Sqlite>, id: i64, status: &str) -> Result<()> {
    sqlx::query("UPDATE nodes SET status = ? WHERE id = ?")
        .bind(status)
        .bind(id)
        .execute(pool)
        .await
        .context("Failed to set node status")?;
    Ok(())
}

pub async fn delete_node(pool: &Pool<Sqlite>, id: i64) -> Result<()> {
    sqlx::query("DELETE FROM nodes WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await
        .context("Failed to delete node")?;
    Ok(())
}

pub async fn count_servers_on_node(pool: &Pool<Sqlite>, node_id: i64) -> i64 {
    sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM servers WHERE node_id = ?")
        .bind(node_id)
        .fetch_one(pool)
        .await
        .unwrap_or(0)
}

pub async fn set_server_node_id(pool: &Pool<Sqlite>, server_id: i64, node_id: Option<i64>) -> Result<()> {
    sqlx::query("UPDATE servers SET node_id = ? WHERE id = ?")
        .bind(node_id)
        .bind(server_id)
        .execute(pool)
        .await
        .context("Failed to set server node_id")?;
    Ok(())
}

pub async fn get_server_node_id(pool: &Pool<Sqlite>, server_id: i64) -> Option<i64> {
    sqlx::query_scalar::<_, Option<i64>>("SELECT node_id FROM servers WHERE id = ?")
        .bind(server_id)
        .fetch_optional(pool)
        .await
        .ok()
        .flatten()
        .flatten()
}

// ── Blueprints CRUD ──────────────────────────────────────────────────────────

pub async fn list_blueprints(pool: &Pool<Sqlite>) -> Result<Vec<BlueprintRecord>> {
    sqlx::query_as::<_, BlueprintRecord>(
        "SELECT * FROM blueprints ORDER BY is_builtin DESC, category ASC, name ASC",
    )
    .fetch_all(pool)
    .await
    .context("Failed to list blueprints")
}

pub async fn get_blueprint(pool: &Pool<Sqlite>, id: i64) -> Result<Option<BlueprintRecord>> {
    sqlx::query_as::<_, BlueprintRecord>("SELECT * FROM blueprints WHERE id = ?")
        .bind(id)
        .fetch_optional(pool)
        .await
        .context("Failed to get blueprint")
}

#[allow(clippy::too_many_arguments)]
pub async fn create_blueprint(
    pool: &Pool<Sqlite>,
    slug: &str,
    name: &str,
    category: &str,
    description: &str,
    engine_compat: &str,
    image: &str,
    compose_yaml: &str,
    default_ports: &str,
    default_env: &str,
    default_cpu: f64,
    default_memory_mb: i64,
    default_disk_limit: &str,
) -> Result<i64> {
    let id: i64 = sqlx::query_scalar(
        r#"
        INSERT INTO blueprints
            (slug, name, category, description, engine_compat, image, compose_yaml,
             default_ports, default_env, default_cpu, default_memory_mb, default_disk_limit, is_builtin)
        VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 0)
        RETURNING id
        "#,
    )
    .bind(slug)
    .bind(name)
    .bind(category)
    .bind(description)
    .bind(engine_compat)
    .bind(image)
    .bind(compose_yaml)
    .bind(default_ports)
    .bind(default_env)
    .bind(default_cpu)
    .bind(default_memory_mb)
    .bind(default_disk_limit)
    .fetch_one(pool)
    .await
    .context("Failed to create blueprint")?;
    Ok(id)
}

#[allow(clippy::too_many_arguments)]
pub async fn update_blueprint(
    pool: &Pool<Sqlite>,
    id: i64,
    name: &str,
    category: &str,
    description: &str,
    engine_compat: &str,
    image: &str,
    compose_yaml: &str,
    default_ports: &str,
    default_env: &str,
    default_cpu: f64,
    default_memory_mb: i64,
    default_disk_limit: &str,
) -> Result<()> {
    sqlx::query(
        r#"
        UPDATE blueprints SET
            name = ?, category = ?, description = ?, engine_compat = ?, image = ?,
            compose_yaml = ?, default_ports = ?, default_env = ?,
            default_cpu = ?, default_memory_mb = ?, default_disk_limit = ?
        WHERE id = ?
        "#,
    )
    .bind(name)
    .bind(category)
    .bind(description)
    .bind(engine_compat)
    .bind(image)
    .bind(compose_yaml)
    .bind(default_ports)
    .bind(default_env)
    .bind(default_cpu)
    .bind(default_memory_mb)
    .bind(default_disk_limit)
    .bind(id)
    .execute(pool)
    .await
    .context("Failed to update blueprint")?;
    Ok(())
}

pub async fn delete_blueprint(pool: &Pool<Sqlite>, id: i64) -> Result<()> {
    sqlx::query("DELETE FROM blueprints WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await
        .context("Failed to delete blueprint")?;
    Ok(())
}
