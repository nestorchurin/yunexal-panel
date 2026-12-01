use std::collections::HashMap;
use std::net::SocketAddr;

use axum_extra::extract::cookie::Key;
use bollard::Docker;
use reqwest::header::{CONTENT_TYPE, COOKIE};
use reqwest::StatusCode;
use tokio::net::TcpListener;
use yunexal_panel::{db, handlers, password, state::AppState};

struct TestApp {
    base_url: String,
    state: AppState,
    client: reqwest::Client,
}

async fn spawn_test_app() -> TestApp {
    let pool = db::init_db_with_url("sqlite::memory:")
        .await
        .expect("init in-memory sqlite");

    // Non-routable Docker HTTP endpoint so tests never depend on a local Docker daemon
    // (and fail fast when testing Docker-unavailable error paths).
    let docker = Docker::connect_with_http("http://127.0.0.1:1", 1, bollard::API_DEFAULT_VERSION)
        .expect("construct dummy docker client");

    let cookie_key = Key::generate();
    let db_key = [0x42u8; 32];
    let state = AppState::new(pool, docker, cookie_key, db_key, "127.0.0.1:0".to_string());

    let app = handlers::create_router(state.clone());
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind ephemeral port");
    let addr = listener.local_addr().expect("local_addr");

    tokio::spawn(async move {
        axum::serve(
            listener,
            app.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await
        .expect("serve test app");
    });

    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .expect("reqwest client");

    TestApp {
        base_url: format!("http://{addr}"),
        state,
        client,
    }
}

async fn seed_user(state: &AppState, username: &str, pw: &str, role: &str) -> i64 {
    let hash = password::hash_async(pw.to_string())
        .await
        .expect("hash password");
    let prefix: String = username.chars().take(6).collect();
    let uid = format!("uid_{prefix:0<6}01");
    db::create_user(&state.db, &uid, username, username, &hash, role)
        .await
        .expect("create user")
}

async fn login_cookie(app: &TestApp, username: &str, pw: &str) -> String {
    let body = format!(
        "username={}&password={}",
        urlencoding::encode(username),
        urlencoding::encode(pw)
    );
    let resp = app
        .client
        .post(format!("{}/login", app.base_url))
        .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(body)
        .send()
        .await
        .expect("login request");
    assert_eq!(
        resp.status(),
        StatusCode::SEE_OTHER,
        "login failed for {username}"
    );
    extract_session_cookie(&resp)
}

fn extract_session_cookie(resp: &reqwest::Response) -> String {
    for val in resp.headers().get_all(reqwest::header::SET_COOKIE) {
        if let Ok(s) = val.to_str() {
            if let Some(pair) = s.split(';').next() {
                if pair.starts_with("session=") {
                    return pair.to_string();
                }
            }
        }
    }
    panic!("missing session Set-Cookie header");
}

#[tokio::test]
async fn admin_cannot_reset_root_password_or_escalate_role_privileges() {
    let app = spawn_test_app().await;
    let root_id = seed_user(&app.state, "rootuser", "RootPass123!", "root").await;
    let _admin_id = seed_user(&app.state, "adminuser", "AdminPass123!", "admin").await;
    let normal_id = seed_user(&app.state, "normaluser", "UserPass123!", "user").await;

    let root_before = db::find_user_by_id(&app.state.db, root_id)
        .await
        .unwrap()
        .unwrap();

    let admin_cookie = login_cookie(&app, "adminuser", "AdminPass123!").await;

    // P0.1: admin must NOT be able to change root's password.
    let resp = app
        .client
        .post(format!(
            "{}/api/admin/users/{}/set-password",
            app.base_url, root_id
        ))
        .header(COOKIE, &admin_cookie)
        .json(&serde_json::json!({"new_password": "HackedPassword123!"}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);

    let root_after = db::find_user_by_id(&app.state.db, root_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        root_before.password_hash, root_after.password_hash,
        "root password hash must remain untouched"
    );

    // P0.2: admin must NOT be able to grant permissions it does not itself hold (privilege ceiling).
    let mut escalate_policy = HashMap::new();
    escalate_policy.insert("storage.manage".to_string(), "write".to_string());
    escalate_policy.insert("audit.view_ip".to_string(), "write".to_string());
    let resp = app
        .client
        .post(format!("{}/api/admin/roles/user/permissions", app.base_url))
        .header(COOKIE, &admin_cookie)
        .json(&serde_json::json!({
            "permissions": escalate_policy,
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);

    // Root CAN reset a non-root user's password.
    let root_cookie = login_cookie(&app, "rootuser", "RootPass123!").await;
    let resp = app
        .client
        .post(format!(
            "{}/api/admin/users/{}/set-password",
            app.base_url, normal_id
        ))
        .header(COOKIE, &root_cookie)
        .json(&serde_json::json!({"new_password": "NewUserPass456!"}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
}

#[tokio::test]
async fn read_only_admin_role_is_blocked_from_write_endpoints() {
    let app = spawn_test_app().await;
    let _root_id = seed_user(&app.state, "rootuser", "RootPass123!", "root").await;
    let victim_id = seed_user(&app.state, "victim", "VictimPass123!", "user").await;

    db::create_role(&app.state.db, "readonly_ops", "Read-only operator")
        .await
        .unwrap();
    let mut policy = HashMap::new();
    policy.insert("admin.access".to_string(), "read".to_string());
    policy.insert("tab.users".to_string(), "read".to_string());
    policy.insert("users.manage".to_string(), "read".to_string());
    policy.insert("tab.audit".to_string(), "read".to_string());
    policy.insert("audit.read".to_string(), "read".to_string());
    db::replace_role_permission_policy(&app.state.db, "readonly_ops", &policy)
        .await
        .unwrap();

    let _ro_id = seed_user(&app.state, "ro_user", "ReadOnlyPass123!", "readonly_ops").await;
    let ro_cookie = login_cookie(&app, "ro_user", "ReadOnlyPass123!").await;

    // GET on audit log succeeds with read mode.
    let get_resp = app
        .client
        .get(format!("{}/api/admin/audit", app.base_url))
        .header(COOKIE, &ro_cookie)
        .send()
        .await
        .unwrap();
    assert_eq!(get_resp.status(), StatusCode::OK);

    // POST to create a user MUST be rejected with 403 JSON (read mode != write mode).
    let post_resp = app
        .client
        .post(format!("{}/api/admin/users", app.base_url))
        .header(COOKIE, &ro_cookie)
        .json(&serde_json::json!({
            "username": "sneaky",
            "password": "SneakyPassword123!",
            "role": "user"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(post_resp.status(), StatusCode::FORBIDDEN);

    // POST to delete a user MUST be rejected with 403.
    let del_resp = app
        .client
        .post(format!(
            "{}/api/admin/users/{}/delete",
            app.base_url, victim_id
        ))
        .header(COOKIE, &ro_cookie)
        .send()
        .await
        .unwrap();
    assert_eq!(del_resp.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn admin_role_names_and_delete_role_policy_cleanup() {
    let app = spawn_test_app().await;
    let _root_id = seed_user(&app.state, "rootuser", "RootPass123!", "root").await;
    let root_cookie = login_cookie(&app, "rootuser", "RootPass123!").await;

    // Previously broken due to wrong SQL column name `permission_key`.
    let admin_roles = db::get_admin_role_names(&app.state.db).await;
    assert!(
        admin_roles.iter().any(|r| r == "admin"),
        "admin role must be detected by get_admin_role_names, got {admin_roles:?}"
    );

    // Create custom role, give it admin.access, delete it, recreate it -> must NOT inherit old permissions.
    db::create_role(&app.state.db, "tempmod", "Temporary")
        .await
        .unwrap();
    let mut policy = HashMap::new();
    policy.insert("admin.access".to_string(), "write".to_string());
    policy.insert("users.manage".to_string(), "write".to_string());
    db::replace_role_permission_policy(&app.state.db, "tempmod", &policy)
        .await
        .unwrap();

    let admin_roles_with_temp = db::get_admin_role_names(&app.state.db).await;
    assert!(admin_roles_with_temp.iter().any(|r| r == "tempmod"));

    let del = app
        .client
        .post(format!("{}/api/admin/roles/tempmod/delete", app.base_url))
        .header(COOKIE, &root_cookie)
        .send()
        .await
        .unwrap();
    assert_eq!(del.status(), StatusCode::OK);

    db::create_role(&app.state.db, "tempmod", "Recreated")
        .await
        .unwrap();
    let fresh_policy = db::list_role_permission_policy(&app.state.db, "tempmod")
        .await
        .unwrap();
    assert!(
        fresh_policy.iter().all(|row| row.mode == "none"),
        "recreated role must not inherit stale policy: {fresh_policy:?}"
    );
}

#[tokio::test]
async fn foreign_keys_and_server_delete_cleanup() {
    let app = spawn_test_app().await;
    let fk_enabled: i64 = sqlx::query_scalar("PRAGMA foreign_keys")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(fk_enabled, 1, "SQLite foreign_keys PRAGMA must be enabled");

    let owner_id = seed_user(&app.state, "owner", "OwnerPass123!", "user").await;
    let member_id = seed_user(&app.state, "member", "MemberPass123!", "user").await;

    let cid = "deadbeef1234567890abcdef1234567890abcdef1234567890abcdef12345678";
    let server_id = db::register_server(&app.state.db, cid, "srv-cleanup", owner_id)
        .await
        .unwrap();

    db::add_server_member_with_defaults(&app.state.db, server_id, member_id)
        .await
        .unwrap();
    db::set_port_tag(&app.state.db, server_id, 25565, 25565, "Game")
        .await
        .unwrap();
    db::set_env_permission(&app.state.db, server_id, "MEMORY", true, true)
        .await
        .unwrap();
    let sched_id = db::schedules::create_schedule(
        &app.state.db,
        server_id,
        "nightly",
        "0 3 * * *",
        "power",
        r#"{"action":"restart"}"#,
    )
    .await
    .unwrap();
    let _run_id = db::schedules::insert_run(&app.state.db, sched_id, "success", Some("ok"))
        .await
        .unwrap();

    db::delete_server_by_container_id(&app.state.db, cid)
        .await
        .unwrap();

    for table in [
        "servers",
        "server_user_permissions",
        "server_ports",
        "server_env_permissions",
        "schedules",
        "schedule_runs",
    ] {
        let count: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT COUNT(*) FROM {table}"
        )))
        .fetch_one(&app.state.db)
        .await
        .unwrap();
        assert_eq!(count, 0, "table {table} should have 0 orphaned rows");
    }
}

#[tokio::test]
async fn audit_ip_masking_and_search_oracle_closed() {
    let app = spawn_test_app().await;
    let _root_id = seed_user(&app.state, "rootuser", "RootPass123!", "root").await;
    let _admin_id = seed_user(&app.state, "adminuser", "AdminPass123!", "admin").await;

    db::audit_log(
        &app.state.db,
        "rootuser",
        "auth.login",
        "rootuser",
        "secret-session",
        "198.51.100.77",
        "TestAgent",
    )
    .await
    .unwrap();

    let admin_cookie = login_cookie(&app, "adminuser", "AdminPass123!").await;

    // Without audit.view_ip, admin gets ip=null on entries...
    let list_resp: serde_json::Value = app
        .client
        .get(format!("{}/api/admin/audit", app.base_url))
        .header(COOKIE, &admin_cookie)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let entries = list_resp["entries"].as_array().unwrap();
    assert!(!entries.is_empty());
    assert!(entries.iter().all(|e| e["ip"].is_null()));

    // ...and searching for root's IP returns ZERO results (no IP search oracle).
    let oracle_resp: serde_json::Value = app
        .client
        .get(format!(
            "{}/api/admin/audit?search=198.51.100.77",
            app.base_url
        ))
        .header(COOKIE, &admin_cookie)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(oracle_resp["total"].as_i64().unwrap(), 0);

    // Root CAN search and see the IP.
    let root_cookie = login_cookie(&app, "rootuser", "RootPass123!").await;
    let root_resp: serde_json::Value = app
        .client
        .get(format!(
            "{}/api/admin/audit?search=198.51.100.77",
            app.base_url
        ))
        .header(COOKIE, &root_cookie)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(root_resp["total"].as_i64().unwrap(), 1);
    assert_eq!(
        root_resp["entries"][0]["ip"].as_str(),
        Some("198.51.100.77")
    );
}

#[tokio::test]
async fn service_login_uid_works_rate_limits_and_settings_redact_secrets_and_block_ssrf() {
    let app = spawn_test_app().await;
    let _root_id = seed_user(&app.state, "rootuser", "RootPass123!", "root").await;
    let svc_admin_id = seed_user(&app.state, "svcadmin", "AdminPass123!", "admin").await;
    let svc_admin = db::find_user_by_id(&app.state.db, svc_admin_id)
        .await
        .unwrap()
        .unwrap();

    let root_cookie = login_cookie(&app, "rootuser", "RootPass123!").await;

    // 1. Setting service_api_key must NOT leak the plaintext key into audit_log.
    let secret_key = "super-secret-integration-key-9999";
    let set_key_resp = app
        .client
        .post(format!("{}/api/admin/settings", app.base_url))
        .header(COOKIE, &root_cookie)
        .json(&serde_json::json!({"key": "service_api_key", "value": secret_key}))
        .send()
        .await
        .unwrap();
    assert_eq!(set_key_resp.status(), StatusCode::OK);

    let audit_rows = db::audit_list(&app.state.db, 10, 0, "panel.setting", "", "", false)
        .await
        .unwrap();
    assert!(
        audit_rows.iter().all(|r| !r.detail.contains(secret_key)),
        "service_api_key must be redacted in audit_log"
    );
    assert!(audit_rows.iter().any(|r| r.detail == "[redacted]"));

    // 2. SSRF URL in notifications_webhook_url must be rejected.
    let ssrf_resp = app
        .client
        .post(format!("{}/api/admin/settings", app.base_url))
        .header(COOKIE, &root_cookie)
        .json(&serde_json::json!({
            "key": "notifications_webhook_url",
            "value": "http://169.254.169.254/latest/meta-data"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(ssrf_resp.status(), StatusCode::BAD_REQUEST);

    // 3. Service login with UID must issue a valid session cookie for canonical `svc_admin.username`.
    let svc_resp = app
        .client
        .post(format!("{}/api/auth/service-login", app.base_url))
        .header("X-API-Key", secret_key)
        .json(&serde_json::json!({
            "username": svc_admin.uid,
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(svc_resp.status(), StatusCode::OK);
    let svc_cookie = extract_session_cookie(&svc_resp);

    // Verify the cookie passes require_auth on /api/dashboard.
    let dash_resp = app
        .client
        .get(format!("{}/api/dashboard", app.base_url))
        .header(COOKIE, &svc_cookie)
        .send()
        .await
        .unwrap();
    assert_eq!(dash_resp.status(), StatusCode::OK);
    let dash_json: serde_json::Value = dash_resp.json().await.unwrap();
    assert_eq!(dash_json["ok"], true);

    // 4. Repeated bad API keys must trigger 429 rate limiting.
    for _ in 0..5 {
        let bad = app
            .client
            .post(format!("{}/api/auth/service-login", app.base_url))
            .header("X-API-Key", "wrong-key")
            .json(&serde_json::json!({
                "username": "svcadmin",
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(bad.status(), StatusCode::UNAUTHORIZED);
    }
    let locked = app
        .client
        .post(format!("{}/api/auth/service-login", app.base_url))
        .header("X-API-Key", secret_key)
        .json(&serde_json::json!({
            "username": "svcadmin",
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(locked.status(), StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn server_members_privacy_and_schedule_capability_checks() {
    let app = spawn_test_app().await;
    let owner_id = seed_user(&app.state, "owner1", "OwnerPass123!", "user").await;
    let member_id = seed_user(&app.state, "member1", "MemberPass123!", "user").await;
    let _other_id = seed_user(&app.state, "stranger", "StrangerPass123!", "user").await;

    let cid = "1111222233334444555566667777888899990000aaaabbbbccccddddeeeeffff";
    let server_id = db::register_server(&app.state.db, cid, "srv-perms", owner_id)
        .await
        .unwrap();

    // Grant member1 ONLY `schedules: write`, nothing else.
    db::set_server_member_permission_policy(&app.state.db, server_id, member_id, "schedules", "write")
        .await
        .unwrap();

    // Non-admin server owner must NOT receive the global user directory in members list.
    let owner_cookie = login_cookie(&app, "owner1", "OwnerPass123!").await;
    let members_resp: serde_json::Value = app
        .client
        .get(format!("{}/api/servers/{}/members", app.base_url, server_id))
        .header(COOKIE, &owner_cookie)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(members_resp["ok"], true);
    assert_eq!(members_resp["can_write"], false);
    assert_eq!(
        members_resp["users"].as_array().unwrap().len(),
        0,
        "non-admin owner must not see global user list"
    );

    // Member with only schedules:write must NOT be able to create command/power/backup schedules.
    let member_cookie = login_cookie(&app, "member1", "MemberPass123!").await;
    for (task_type, payload) in [
        ("command", r#"{"cmd":"id"}"#),
        ("power", r#"{"action":"stop"}"#),
        ("backup", r#"{"prefix":"bk"}"#),
    ] {
        let resp = app
            .client
            .post(format!(
                "{}/api/servers/{}/schedules",
                app.base_url, server_id
            ))
            .header(COOKIE, &member_cookie)
            .json(&serde_json::json!({
                "name": format!("escalate-{task_type}"),
                "cron_expression": "0 * * * *",
                "task_type": task_type,
                "task_payload": payload,
                "enabled": true,
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::FORBIDDEN,
            "member without underlying capability must not create {task_type} schedule"
        );
    }
}

#[tokio::test]
async fn db_integrity_fails_closed_when_docker_unreachable_and_update_apply_root_only() {
    let app = spawn_test_app().await;
    let root_id = seed_user(&app.state, "rootuser", "RootPass123!", "root").await;
    let _admin_id = seed_user(&app.state, "adminuser", "AdminPass123!", "admin").await;

    let cid = "aaaa1111bbbb2222cccc3333dddd4444eeee5555ffff66667777888899990000";
    let server_id = db::register_server(&app.state.db, cid, "precious-server", root_id)
        .await
        .unwrap();

    let root_cookie = login_cookie(&app, "rootuser", "RootPass123!").await;
    let admin_cookie = login_cookie(&app, "adminuser", "AdminPass123!").await;

    // 1. DB integrity check MUST return 503 when Docker is unreachable and preserve servers table!
    let integrity_resp = app
        .client
        .post(format!("{}/api/admin/db-integrity", app.base_url))
        .header(COOKIE, &root_cookie)
        .send()
        .await
        .unwrap();
    assert_eq!(integrity_resp.status(), StatusCode::SERVICE_UNAVAILABLE);

    let still_exists = db::get_container_id_by_server_id(&app.state.db, server_id)
        .await
        .unwrap();
    assert_eq!(
        still_exists.as_deref(),
        Some(cid),
        "servers table must NOT be wiped when Docker is down"
    );

    // 2. Non-root admin must be rejected from /api/admin/updates/apply.
    let non_root_upd = app
        .client
        .post(format!("{}/api/admin/updates/apply", app.base_url))
        .header(COOKIE, &admin_cookie)
        .json(&serde_json::json!({
            "download_url": "https://github.com/nestorchurin/yunexal-panel/releases/download/v0.6.0-beta.1/yunexal-panel-linux-x86_64.tar.gz"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(non_root_upd.status(), StatusCode::FORBIDDEN);

    // 3. Root must still be blocked from applying arbitrary non-release URLs (e.g. unstable.zip).
    let bad_url_upd = app
        .client
        .post(format!("{}/api/admin/updates/apply", app.base_url))
        .header(COOKIE, &root_cookie)
        .json(&serde_json::json!({
            "download_url": "https://github.com/nestorchurin/yunexal-panel/archive/refs/heads/unstable.zip"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(bad_url_upd.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn embedded_spa_csp_nonce_json_auth_and_openapi() {
    let app = spawn_test_app().await;
    let _root_id = seed_user(&app.state, "rootuser", "RootPass123!", "root").await;

    // 1. Embedded React+TS SPA index served at /login with matching CSP nonce.
    let spa_resp = app
        .client
        .get(format!("{}/login", app.base_url))
        .send()
        .await
        .unwrap();
    assert_eq!(spa_resp.status(), StatusCode::OK);
    let csp = spa_resp
        .headers()
        .get("content-security-policy")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let html = spa_resp.text().await.unwrap();
    assert!(html.contains("<div id=\"root\">"), "SPA mount element missing");
    assert!(html.contains("/static/dist/assets/"), "built Vite asset link missing");
    let nonce = html
        .split("<meta name=\"csp-nonce\" content=\"")
        .nth(1)
        .and_then(|s| s.split('"').next())
        .expect("csp-nonce meta tag missing");
    assert!(
        csp.contains(&format!("'nonce-{nonce}'")),
        "CSP header must contain the injected nonce"
    );
    assert!(
        html.contains(&format!("<script nonce=\"{nonce}\" ")),
        "module script tag must carry matching CSP nonce"
    );

    // 2. Public /api/meta and /api/openapi.json endpoints.
    let meta: serde_json::Value = app
        .client
        .get(format!("{}/api/meta", app.base_url))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(meta["ok"], true);
    assert_eq!(meta["sdk_version"], "1");

    let spec: serde_json::Value = app
        .client
        .get(format!("{}/api/openapi.json", app.base_url))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(spec["openapi"], "3.1.0");
    assert!(spec["paths"]["/api/me"].is_object());
    assert!(spec["components"]["securitySchemes"]["BearerApiKey"].is_object());
    assert!(spec["components"]["securitySchemes"]["ApiKeyHeader"].is_object());

    // 3. JSON login -> /api/me -> JSON logout.
    let login_resp = app
        .client
        .post(format!("{}/api/auth/login", app.base_url))
        .json(&serde_json::json!({"username": "rootuser", "password": "RootPass123!"}))
        .send()
        .await
        .unwrap();
    assert_eq!(login_resp.status(), StatusCode::OK);
    let cookie = extract_session_cookie(&login_resp);
    let login_body: serde_json::Value = login_resp.json().await.unwrap();
    assert_eq!(login_body["ok"], true);
    assert_eq!(login_body["user"]["username"], "rootuser");

    let me_resp: serde_json::Value = app
        .client
        .get(format!("{}/api/me", app.base_url))
        .header(COOKIE, &cookie)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(me_resp["ok"], true);
    assert_eq!(me_resp["user"]["is_root"], true);

    let logout_resp = app
        .client
        .post(format!("{}/api/auth/logout", app.base_url))
        .header(COOKIE, &cookie)
        .send()
        .await
        .unwrap();
    assert_eq!(logout_resp.status(), StatusCode::OK);

    // After logout, old session must be invalidated on /api/me.
    let after_logout = app
        .client
        .get(format!("{}/api/me", app.base_url))
        .header(COOKIE, &cookie)
        .header("Accept", "application/json")
        .send()
        .await
        .unwrap();
    assert_eq!(after_logout.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn stateless_sdk_api_key_auth_and_act_as_rbac() {
    let app = spawn_test_app().await;
    let root_id = seed_user(&app.state, "rootuser", "RootPass123!", "root").await;
    let _admin_id = seed_user(&app.state, "adminuser", "AdminPass123!", "admin").await;

    let api_key = "ynx_stateless_sdk_key_test_123456";
    db::set_panel_setting(&app.state.db, "service_api_key", api_key)
        .await
        .unwrap();

    // 1. Authorization: Bearer <key> resolves to root actor by default.
    let me_root: serde_json::Value = app
        .client
        .get(format!("{}/api/me", app.base_url))
        .header("Authorization", format!("Bearer {api_key}"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(me_root["ok"], true);
    assert_eq!(me_root["user"]["username"], "rootuser");
    assert_eq!(me_root["user"]["is_root"], true);

    // 2. X-API-Key works on /api/admin/users and /api/admin/bootstrap.
    let users_resp: serde_json::Value = app
        .client
        .get(format!("{}/api/admin/users", app.base_url))
        .header("X-API-Key", api_key)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(users_resp["ok"], true);
    assert_eq!(users_resp["users"].as_array().unwrap().len(), 2);

    let boot_resp: serde_json::Value = app
        .client
        .get(format!("{}/api/admin/bootstrap", app.base_url))
        .header("Authorization", format!("Bearer {api_key}"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(boot_resp["ok"], true);
    assert_eq!(boot_resp["settings"]["has_service_api_key"], true);

    // 3. X-Act-As scopes caller to `adminuser` and still enforces RBAC (cannot reset root password!).
    let me_admin: serde_json::Value = app
        .client
        .get(format!("{}/api/me", app.base_url))
        .header("Authorization", format!("Bearer {api_key}"))
        .header("X-Act-As", "adminuser")
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(me_admin["user"]["username"], "adminuser");
    assert_eq!(me_admin["user"]["is_root"], false);

    let blocked = app
        .client
        .post(format!(
            "{}/api/admin/users/{}/set-password",
            app.base_url, root_id
        ))
        .header("Authorization", format!("Bearer {api_key}"))
        .header("X-Act-As", "adminuser")
        .json(&serde_json::json!({"new_password": "ShouldFail123!"}))
        .send()
        .await
        .unwrap();
    assert_eq!(blocked.status(), StatusCode::FORBIDDEN);

    // 4. Invalid Bearer key returns 401 JSON.
    let bad = app
        .client
        .get(format!("{}/api/me", app.base_url))
        .header("Authorization", "Bearer invalid-token")
        .header("Accept", "application/json")
        .send()
        .await
        .unwrap();
    assert_eq!(bad.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn cluster_nodes_reverse_tunnel_and_blueprints_e2e() {
    let app = spawn_test_app().await;
    let _root_id = seed_user(&app.state, "rootuser", "RootPass123!", "root").await;
    let root_cookie = login_cookie(&app, "rootuser", "RootPass123!").await;

    // 1. Register a Podman node using outbound reverse-tunnel mode.
    let create_node: serde_json::Value = app
        .client
        .post(format!("{}/api/admin/nodes", app.base_url))
        .header(COOKIE, &root_cookie)
        .json(&serde_json::json!({
            "name": "eu-podman-edge",
            "location": "eu-west",
            "connection_mode": "tunnel",
            "engine": "podman",
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(create_node["ok"], true);
    let node_id = create_node["id"].as_i64().unwrap();
    let node_uid = create_node["uid"].as_str().unwrap().to_string();
    let node_token = create_node["token"].as_str().unwrap().to_string();
    assert!(create_node["env_config"].as_str().unwrap().contains("CONTAINER_ENGINE=podman"));

    // 2. Spin up a real `yunexal-node` reverse-tunnel worker connecting back to our test panel.
    let tmp_dir = std::env::temp_dir().join(format!("ynx_node_test_{node_id}"));
    let _ = std::fs::create_dir_all(&tmp_dir);
    let rt = yunexal_panel::runtime::RuntimeHandle {
        engine: yunexal_panel::runtime::ContainerEngine::Podman,
        socket_path: "/run/podman/podman.sock".to_string(),
        client: yunexal_panel::runtime::dummy_client(),
        available: false,
    };
    let daemon_state = yunexal_panel::node_daemon::make_daemon_state(
        node_uid.clone(),
        node_token.clone(),
        tmp_dir.clone(),
        rt,
    )
    .unwrap();
    let daemon_router = yunexal_panel::node_daemon::build_node_router(daemon_state.clone());

    let tunnel_task = tokio::spawn(yunexal_panel::node_daemon::run_reverse_tunnel_loop(
        app.base_url.clone(),
        daemon_state,
        daemon_router,
    ));

    // Wait up to 3s for the outbound WebSocket tunnel to attach.
    let mut attached = false;
    for _ in 0..30 {
        if app.state.node_tunnels.is_connected(node_id) {
            attached = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    assert!(attached, "node reverse tunnel did not attach within 3s");

    // 3. Panel pings the NAT-behind node OVER the active reverse tunnel (`GET /v1/health`).
    let ping_resp: serde_json::Value = app
        .client
        .post(format!("{}/api/admin/nodes/{}/ping", app.base_url, node_id))
        .header(COOKIE, &root_cookie)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(ping_resp["ok"], true, "tunnel ping failed: {ping_resp:?}");
    assert_eq!(ping_resp["health"]["engine"], "podman");
    assert_eq!(ping_resp["health"]["uid"], node_uid);

    // 4. List nodes verifies status=online and tunnel_connected=true.
    let list_nodes: serde_json::Value = app
        .client
        .get(format!("{}/api/admin/nodes", app.base_url))
        .header(COOKIE, &root_cookie)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(list_nodes["nodes"][0]["tunnel_connected"], true);
    assert_eq!(list_nodes["nodes"][0]["engine"], "podman");

    tunnel_task.abort();
    let _ = std::fs::remove_dir_all(&tmp_dir);

    // 5. Blueprints catalog: 8 builtins seeded + custom create + export YAML + delete.
    let bps: serde_json::Value = app
        .client
        .get(format!("{}/api/blueprints", app.base_url))
        .header(COOKIE, &root_cookie)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(bps["ok"], true);
    assert!(bps["blueprints"].as_array().unwrap().len() >= 8);

    let created_bp: serde_json::Value = app
        .client
        .post(format!("{}/api/admin/blueprints", app.base_url))
        .header(COOKIE, &root_cookie)
        .json(&serde_json::json!({
            "name": "Custom Terraria",
            "category": "game",
            "engine_compat": "both",
            "image": "ryshe/terraria:latest",
            "compose_yaml": "image: ryshe/terraria:latest\nrestart: unless-stopped\n",
            "default_ports": "7777:7777/tcp",
            "default_cpu": 1.0,
            "default_memory_mb": 1024
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(created_bp["ok"], true);
    let bp_id = created_bp["id"].as_i64().unwrap();

    let exported = app
        .client
        .get(format!("{}/api/blueprints/{}/export", app.base_url, bp_id))
        .header(COOKIE, &root_cookie)
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(exported.contains("ryshe/terraria:latest"));

    let del_bp = app
        .client
        .post(format!("{}/api/admin/blueprints/{}/delete", app.base_url, bp_id))
        .header(COOKIE, &root_cookie)
        .send()
        .await
        .unwrap();
    assert_eq!(del_bp.status(), StatusCode::OK);
}
