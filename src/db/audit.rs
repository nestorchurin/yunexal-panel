use anyhow::{Context, Result};
use sqlx::{FromRow, Pool, Sqlite};

#[derive(Debug, Clone, FromRow, serde::Serialize)]
pub struct AuditEntry {
    pub id: i64,
    pub actor: String,
    pub actor_role: String,
    pub action: String,
    pub target: String,
    pub detail: String,
    pub ip: String,
    pub user_agent: String,
    pub created_at: String,
}

pub async fn audit_log(
    pool: &Pool<Sqlite>,
    actor: &str,
    action: &str,
    target: &str,
    detail: &str,
    ip: &str,
    user_agent: &str,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO audit_log (actor, action, target, detail, ip, user_agent) VALUES (?, ?, ?, ?, ?, ?)",
    )
    .bind(actor)
    .bind(action)
    .bind(target)
    .bind(detail)
    .bind(ip)
    .bind(user_agent)
    .execute(pool)
    .await
    .context("Failed to insert audit log")?;
    Ok(())
}

fn append_search_clause(sql: &mut String, include_ip: bool) {
    if include_ip {
        sql.push_str(
            " AND (a.target LIKE ? OR a.detail LIKE ? OR a.actor LIKE ? OR a.action LIKE ? OR a.ip LIKE ?)",
        );
    } else {
        sql.push_str(
            " AND (a.target LIKE ? OR a.detail LIKE ? OR a.actor LIKE ? OR a.action LIKE ?)",
        );
    }
}

const SERVER_MATCH_WHERE: &str =
    "(a.target = ? OR a.detail = ? OR a.detail LIKE ? OR a.target = ? OR a.detail = ? OR a.detail LIKE ? OR a.detail LIKE ? OR a.detail LIKE ?)";

fn server_match_params(server_db_id: i64) -> [String; 8] {
    [
        format!("#{}", server_db_id),
        format!("#{}", server_db_id),
        format!("#{} %", server_db_id),
        format!("server={}", server_db_id),
        format!("server={}", server_db_id),
        format!("server={} %", server_db_id),
        format!("db_id={} %", server_db_id),
        format!("server_id={} %", server_db_id),
    ]
}

pub async fn audit_list(
    pool: &Pool<Sqlite>,
    limit: i64,
    offset: i64,
    action: &str,
    actor: &str,
    search: &str,
    include_ip_in_search: bool,
) -> Result<Vec<AuditEntry>> {
    let action_parts: Vec<&str> = action.split(',').filter(|s| !s.is_empty()).collect();
    let mut sql = String::from(
        "SELECT a.id, a.actor, COALESCE(u.role,'') as actor_role, a.action, a.target, a.detail, a.ip, COALESCE(a.user_agent,'') as user_agent, a.created_at \
         FROM audit_log a LEFT JOIN users u ON u.username = a.actor WHERE 1=1",
    );
    if !action_parts.is_empty() {
        let ph = action_parts.iter().map(|_| "?").collect::<Vec<_>>().join(", ");
        sql.push_str(&format!(" AND a.action IN ({})", ph));
    }
    if !actor.is_empty() {
        sql.push_str(" AND a.actor = ?");
    }
    if !search.is_empty() {
        append_search_clause(&mut sql, include_ip_in_search);
    }
    sql.push_str(" ORDER BY a.id DESC LIMIT ? OFFSET ?");

    let mut q = sqlx::query_as::<_, AuditEntry>(sqlx::AssertSqlSafe(sql.as_str()));
    for a in &action_parts {
        q = q.bind(*a);
    }
    if !actor.is_empty() {
        q = q.bind(actor);
    }
    if !search.is_empty() {
        let pat = format!("%{}%", search);
        q = q.bind(pat.clone()).bind(pat.clone()).bind(pat.clone()).bind(pat.clone());
        if include_ip_in_search {
            q = q.bind(pat);
        }
    }
    q = q.bind(limit).bind(offset);

    let rows = q.fetch_all(pool).await.context("Failed to list audit log")?;
    Ok(rows)
}

pub async fn audit_count(
    pool: &Pool<Sqlite>,
    action: &str,
    actor: &str,
    search: &str,
    include_ip_in_search: bool,
) -> Result<i64> {
    let action_parts: Vec<&str> = action.split(',').filter(|s| !s.is_empty()).collect();
    let mut sql = String::from(
        "SELECT COUNT(*) FROM audit_log a LEFT JOIN users u ON u.username = a.actor WHERE 1=1",
    );
    if !action_parts.is_empty() {
        let ph = action_parts.iter().map(|_| "?").collect::<Vec<_>>().join(", ");
        sql.push_str(&format!(" AND a.action IN ({})", ph));
    }
    if !actor.is_empty() {
        sql.push_str(" AND a.actor = ?");
    }
    if !search.is_empty() {
        append_search_clause(&mut sql, include_ip_in_search);
    }

    let mut q = sqlx::query_scalar::<_, i64>(sqlx::AssertSqlSafe(sql.as_str()));
    for a in &action_parts {
        q = q.bind(*a);
    }
    if !actor.is_empty() {
        q = q.bind(actor);
    }
    if !search.is_empty() {
        let pat = format!("%{}%", search);
        q = q.bind(pat.clone()).bind(pat.clone()).bind(pat.clone()).bind(pat.clone());
        if include_ip_in_search {
            q = q.bind(pat);
        }
    }

    let count = q.fetch_one(pool).await.context("Failed to count audit log")?;
    Ok(count)
}

pub async fn audit_list_for_server(
    pool: &Pool<Sqlite>,
    server_db_id: i64,
    limit: i64,
    offset: i64,
    action: &str,
    actor: &str,
    search: &str,
    include_ip_in_search: bool,
) -> Result<Vec<AuditEntry>> {
    let action_parts: Vec<&str> = action.split(',').filter(|s| !s.is_empty()).collect();
    let params = server_match_params(server_db_id);

    let mut sql = format!(
        "SELECT a.id, a.actor, COALESCE(u.role,'') as actor_role, a.action, a.target, a.detail, a.ip, COALESCE(a.user_agent,'') as user_agent, a.created_at \
         FROM audit_log a LEFT JOIN users u ON u.username = a.actor \
         WHERE {}",
        SERVER_MATCH_WHERE
    );
    if !action_parts.is_empty() {
        let ph = action_parts.iter().map(|_| "?").collect::<Vec<_>>().join(", ");
        sql.push_str(&format!(" AND a.action IN ({})", ph));
    }
    if !actor.is_empty() {
        sql.push_str(" AND a.actor = ?");
    }
    if !search.is_empty() {
        append_search_clause(&mut sql, include_ip_in_search);
    }
    sql.push_str(" ORDER BY a.id DESC LIMIT ? OFFSET ?");

    let mut q = sqlx::query_as::<_, AuditEntry>(sqlx::AssertSqlSafe(sql.as_str()));
    for p in &params {
        q = q.bind(p);
    }
    for a in &action_parts {
        q = q.bind(*a);
    }
    if !actor.is_empty() {
        q = q.bind(actor);
    }
    if !search.is_empty() {
        let pat = format!("%{}%", search);
        q = q.bind(pat.clone()).bind(pat.clone()).bind(pat.clone()).bind(pat.clone());
        if include_ip_in_search {
            q = q.bind(pat);
        }
    }
    q = q.bind(limit).bind(offset);

    let rows = q
        .fetch_all(pool)
        .await
        .context("Failed to list server audit log")?;
    Ok(rows)
}

pub async fn audit_list_all_for_server(
    pool: &Pool<Sqlite>,
    server_db_id: i64,
    action: &str,
    actor: &str,
    search: &str,
    include_ip_in_search: bool,
) -> Result<Vec<AuditEntry>> {
    let action_parts: Vec<&str> = action.split(',').filter(|s| !s.is_empty()).collect();
    let params = server_match_params(server_db_id);

    let mut sql = format!(
        "SELECT a.id, a.actor, COALESCE(u.role,'') as actor_role, a.action, a.target, a.detail, a.ip, COALESCE(a.user_agent,'') as user_agent, a.created_at \
         FROM audit_log a LEFT JOIN users u ON u.username = a.actor \
         WHERE {}",
        SERVER_MATCH_WHERE
    );
    if !action_parts.is_empty() {
        let ph = action_parts.iter().map(|_| "?").collect::<Vec<_>>().join(", ");
        sql.push_str(&format!(" AND a.action IN ({})", ph));
    }
    if !actor.is_empty() {
        sql.push_str(" AND a.actor = ?");
    }
    if !search.is_empty() {
        append_search_clause(&mut sql, include_ip_in_search);
    }
    sql.push_str(" ORDER BY a.id ASC");

    let mut q = sqlx::query_as::<_, AuditEntry>(sqlx::AssertSqlSafe(sql.as_str()));
    for p in &params {
        q = q.bind(p);
    }
    for a in &action_parts {
        q = q.bind(*a);
    }
    if !actor.is_empty() {
        q = q.bind(actor);
    }
    if !search.is_empty() {
        let pat = format!("%{}%", search);
        q = q.bind(pat.clone()).bind(pat.clone()).bind(pat.clone()).bind(pat.clone());
        if include_ip_in_search {
            q = q.bind(pat);
        }
    }

    let rows = q
        .fetch_all(pool)
        .await
        .context("Failed to list full server audit log")?;
    Ok(rows)
}

pub async fn audit_count_for_server(
    pool: &Pool<Sqlite>,
    server_db_id: i64,
    action: &str,
    actor: &str,
    search: &str,
    include_ip_in_search: bool,
) -> Result<i64> {
    let action_parts: Vec<&str> = action.split(',').filter(|s| !s.is_empty()).collect();
    let params = server_match_params(server_db_id);

    let mut sql = format!(
        "SELECT COUNT(*) \
         FROM audit_log a LEFT JOIN users u ON u.username = a.actor \
         WHERE {}",
        SERVER_MATCH_WHERE
    );
    if !action_parts.is_empty() {
        let ph = action_parts.iter().map(|_| "?").collect::<Vec<_>>().join(", ");
        sql.push_str(&format!(" AND a.action IN ({})", ph));
    }
    if !actor.is_empty() {
        sql.push_str(" AND a.actor = ?");
    }
    if !search.is_empty() {
        append_search_clause(&mut sql, include_ip_in_search);
    }

    let mut q = sqlx::query_scalar::<_, i64>(sqlx::AssertSqlSafe(sql.as_str()));
    for p in &params {
        q = q.bind(p);
    }
    for a in &action_parts {
        q = q.bind(*a);
    }
    if !actor.is_empty() {
        q = q.bind(actor);
    }
    if !search.is_empty() {
        let pat = format!("%{}%", search);
        q = q.bind(pat.clone()).bind(pat.clone()).bind(pat.clone()).bind(pat.clone());
        if include_ip_in_search {
            q = q.bind(pat);
        }
    }

    let count = q
        .fetch_one(pool)
        .await
        .context("Failed to count server audit log")?;
    Ok(count)
}
