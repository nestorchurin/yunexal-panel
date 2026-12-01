use axum::{
    body::Body,
    extract::{ConnectInfo, Extension, Multipart, Path, State},
    http::{header, HeaderMap, StatusCode},
    response::IntoResponse,
    Json,
};
use axum_extra::extract::cookie::PrivateCookieJar;
use rand::RngExt;
use serde::{Deserialize, Serialize};
use std::net::SocketAddr;
use std::path::{Component, Path as StdPath};
use tokio_util::io::ReaderStream;

use super::templates::{render, BackupsTemplate};
use super::CspNonce;
use crate::path_guard::sanitize_backup_prefix;
use crate::state::AppState;
use crate::{auth, db, docker};

/// Maximum restore upload size (10 GiB safety cap).
const MAX_RESTORE_UPLOAD_BYTES: u64 = 10 * 1024 * 1024 * 1024;

pub async fn backups_page(
    State(state): State<AppState>,
    jar: PrivateCookieJar,
    Path(db_id): Path<i64>,
    Extension(CspNonce(nonce)): Extension<CspNonce>,
) -> impl IntoResponse {
    if !auth::can_access_server_permission(&state, &jar, db_id, "files", false).await {
        return (StatusCode::FORBIDDEN, "Access denied").into_response();
    }
    let can_write = auth::can_access_server_permission(&state, &jar, db_id, "files", true).await;
    let can_members = auth::can_access_server_permission(&state, &jar, db_id, "members", false).await;
    let is_admin = auth::is_admin_session(&state, &jar).await;
    let max_backups = db::get_server_max_backups(&state.db, db_id).await;
    let (docker_id, db_name) = match db::get_server_info_by_db_id(&state.db, db_id).await {
        Ok(Some(v)) => v,
        _ => return (StatusCode::NOT_FOUND, "Server not found").into_response(),
    };
    match docker::get_container(&state.docker, &docker_id).await {
        Ok(mut c) => {
            c.db_id = db_id;
            c.name = db_name;
            render(BackupsTemplate {
                id: db_id,
                container: c,
                can_members,
                can_write,
                is_admin,
                max_backups,
                active_tab: "backups",
                nonce,
            })
            .into_response()
        }
        Err(e) => format!("Error: {e}").into_response(),
    }
}

fn is_safe_filename(name: &str) -> bool {
    !name.is_empty()
        && !name.contains('/')
        && !name.contains('\\')
        && !name.contains("..")
        && !name.contains('\0')
        && !name.contains('\r')
        && !name.contains('\n')
        && name.ends_with(".tar.gz")
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || c == '-' || c == '_' || c == '.')
}

#[derive(Serialize)]
struct BackupFileInfo {
    name: String,
    size_bytes: u64,
    created_at: String,
}

pub async fn api_list_backups(
    State(state): State<AppState>,
    jar: PrivateCookieJar,
    Path(db_id): Path<i64>,
) -> impl IntoResponse {
    if !auth::can_access_server_permission(&state, &jar, db_id, "files", false).await {
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({"error":"Access denied"})),
        )
            .into_response();
    }
    let docker_id = match db::get_container_id_by_server_id(&state.db, db_id)
        .await
        .ok()
        .flatten()
    {
        Some(cid) => cid,
        None => {
            return (
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({"error":"Server not found"})),
            )
                .into_response()
        }
    };
    let volume_dir = match docker::get_volume_dir(&state.docker, &docker_id).await {
        Ok(v) => v,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error": e.to_string()})),
            )
                .into_response()
        }
    };
    let backups_path = docker::backup_dir_for_volume(&docker::volume_dir_to_path(&volume_dir));

    let mut files: Vec<BackupFileInfo> = Vec::new();
    if let Ok(mut rd) = tokio::fs::read_dir(&backups_path).await {
        while let Ok(Some(entry)) = rd.next_entry().await {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !name.ends_with(".tar.gz") {
                continue;
            }
            if let Ok(meta) = entry.metadata().await {
                use chrono::TimeZone as _;
                let created_at = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| {
                        chrono::Utc
                            .timestamp_opt(d.as_secs() as i64, 0)
                            .single()
                            .map(|dt| dt.format("%Y-%m-%d %H:%M:%S").to_string())
                            .unwrap_or_else(|| String::from("—"))
                    })
                    .unwrap_or_else(|| String::from("—"));
                files.push(BackupFileInfo {
                    name,
                    size_bytes: meta.len(),
                    created_at,
                });
            }
        }
    }
    files.sort_by(|a, b| b.name.cmp(&a.name));
    let max_backups = db::get_server_max_backups(&state.db, db_id).await;
    Json(serde_json::json!({
        "backups": files,
        "max_backups": max_backups,
    }))
    .into_response()
}

#[derive(Deserialize)]
pub struct CreateBackupBody {
    #[serde(default)]
    pub prefix: String,
}

pub async fn api_create_backup(
    State(state): State<AppState>,
    jar: PrivateCookieJar,
    addr: ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Path(db_id): Path<i64>,
    Json(body): Json<CreateBackupBody>,
) -> impl IntoResponse {
    if !auth::can_access_server_permission(&state, &jar, db_id, "files", true).await {
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({"error":"Access denied"})),
        )
            .into_response();
    }
    let docker_id = match db::get_container_id_by_server_id(&state.db, db_id)
        .await
        .ok()
        .flatten()
    {
        Some(cid) => cid,
        None => {
            return (
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({"error":"Server not found"})),
            )
                .into_response()
        }
    };

    // Enforce backup limit
    let max_backups = db::get_server_max_backups(&state.db, db_id).await;
    let volume_dir = match docker::get_volume_dir(&state.docker, &docker_id).await {
        Ok(v) => v,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error": e.to_string()})),
            )
                .into_response()
        }
    };
    let backups_path = docker::backup_dir_for_volume(&docker::volume_dir_to_path(&volume_dir));
    let current_count = count_backups(&backups_path).await;
    if current_count >= max_backups as usize {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "error": format!("Backup limit reached ({}/{}). Delete a backup first.", current_count, max_backups)
            })),
        )
            .into_response();
    }

    let prefix = sanitize_backup_prefix(&body.prefix);
    let payload = serde_json::json!({"prefix": prefix}).to_string();

    match crate::scheduler::run_backup(&state.docker, &docker_id, &payload, None).await {
        Ok(msg) => {
            let ip = auth::client_ip(&headers, addr);
            let actor = auth::session_username(&jar).unwrap_or_default();
            let _ = db::audit_log(
                &state.db,
                &actor,
                "backup.create",
                &msg,
                &format!("#{}", db_id),
                &ip,
                &auth::user_agent(&headers),
            )
            .await;
            Json(serde_json::json!({"ok": true, "message": msg})).into_response()
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({"error": e.to_string()})),
        )
            .into_response(),
    }
}

async fn count_backups(backups_path: &StdPath) -> usize {
    let mut count = 0usize;
    if let Ok(mut rd) = tokio::fs::read_dir(backups_path).await {
        while let Ok(Some(entry)) = rd.next_entry().await {
            if entry.file_name().to_string_lossy().ends_with(".tar.gz") {
                count += 1;
            }
        }
    }
    count
}

pub async fn api_delete_backup(
    State(state): State<AppState>,
    jar: PrivateCookieJar,
    addr: ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Path((db_id, filename)): Path<(i64, String)>,
) -> impl IntoResponse {
    if !auth::can_access_server_permission(&state, &jar, db_id, "files", true).await {
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({"error":"Access denied"})),
        )
            .into_response();
    }
    if !is_safe_filename(&filename) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error":"Invalid filename"})),
        )
            .into_response();
    }
    let docker_id = match db::get_container_id_by_server_id(&state.db, db_id)
        .await
        .ok()
        .flatten()
    {
        Some(cid) => cid,
        None => {
            return (
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({"error":"Server not found"})),
            )
                .into_response()
        }
    };
    let volume_dir = match docker::get_volume_dir(&state.docker, &docker_id).await {
        Ok(v) => v,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error": e.to_string()})),
            )
                .into_response()
        }
    };
    let path = docker::backup_dir_for_volume(&docker::volume_dir_to_path(&volume_dir)).join(&filename);
    match tokio::fs::remove_file(&path).await {
        Ok(_) => {
            let ip = auth::client_ip(&headers, addr);
            let actor = auth::session_username(&jar).unwrap_or_default();
            let _ = db::audit_log(
                &state.db,
                &actor,
                "backup.delete",
                &filename,
                &format!("#{}", db_id),
                &ip,
                &auth::user_agent(&headers),
            )
            .await;
            Json(serde_json::json!({"ok": true})).into_response()
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({"error": e.to_string()})),
        )
            .into_response(),
    }
}

pub async fn api_download_backup(
    State(state): State<AppState>,
    jar: PrivateCookieJar,
    addr: ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Path((db_id, filename)): Path<(i64, String)>,
) -> impl IntoResponse {
    if !auth::can_access_server_permission(&state, &jar, db_id, "files", false).await {
        return (StatusCode::FORBIDDEN, "Access denied").into_response();
    }
    if !auth::is_admin_session(&state, &jar).await {
        return (StatusCode::FORBIDDEN, "Admin only").into_response();
    }
    if !is_safe_filename(&filename) {
        return (StatusCode::BAD_REQUEST, "Invalid filename").into_response();
    }
    let docker_id = match db::get_container_id_by_server_id(&state.db, db_id)
        .await
        .ok()
        .flatten()
    {
        Some(cid) => cid,
        None => return (StatusCode::NOT_FOUND, "Server not found").into_response(),
    };
    let volume_dir = match docker::get_volume_dir(&state.docker, &docker_id).await {
        Ok(v) => v,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, format!("Error: {e}")).into_response(),
    };
    let path = docker::backup_dir_for_volume(&docker::volume_dir_to_path(&volume_dir)).join(&filename);
    let meta = match tokio::fs::metadata(&path).await {
        Ok(m) if m.is_file() => m,
        Ok(_) => return (StatusCode::BAD_REQUEST, "Not a file").into_response(),
        Err(_) => return (StatusCode::NOT_FOUND, "File not found").into_response(),
    };
    let file_size = meta.len();
    let file = match tokio::fs::File::open(&path).await {
        Ok(f) => f,
        Err(_) => return (StatusCode::INTERNAL_SERVER_ERROR, "Cannot open file").into_response(),
    };
    let encoded_name = urlencoding::encode(&filename).into_owned();
    let disposition = format!(
        "attachment; filename=\"{}\"; filename*=UTF-8''{}",
        filename.replace('"', "\\\""),
        encoded_name
    );

    let ip = auth::client_ip(&headers, addr);
    let actor = auth::session_username(&jar).unwrap_or_default();
    let _ = db::audit_log(
        &state.db,
        &actor,
        "backup.download",
        &filename,
        &format!("#{}", db_id),
        &ip,
        &auth::user_agent(&headers),
    )
    .await;

    let stream = ReaderStream::new(file);
    let body = Body::from_stream(stream);
    axum::response::Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "application/gzip")
        .header(header::CONTENT_DISPOSITION, &disposition)
        .header(header::CONTENT_LENGTH, file_size.to_string())
        .body(body)
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

pub async fn api_restore_backup(
    State(state): State<AppState>,
    jar: PrivateCookieJar,
    addr: ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Path(db_id): Path<i64>,
    mut multipart: Multipart,
) -> impl IntoResponse {
    if !auth::can_access_server_permission(&state, &jar, db_id, "files", true).await {
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({"error":"Access denied"})),
        )
            .into_response();
    }
    let docker_id = match db::get_container_id_by_server_id(&state.db, db_id)
        .await
        .ok()
        .flatten()
    {
        Some(cid) => cid,
        None => {
            return (
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({"error":"Server not found"})),
            )
                .into_response()
        }
    };
    let volume_dir = match docker::get_volume_dir(&state.docker, &docker_id).await {
        Ok(v) => v,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error": e.to_string()})),
            )
                .into_response()
        }
    };
    let volume_path = docker::volume_dir_to_path(&volume_dir);

    // Stream uploaded file to a random temp path (unpredictable, isolated per request)
    let tmp_path = std::env::temp_dir().join(format!("yxrestore_{}_{}.tar.gz", db_id, random_hex()));
    let mut found = false;
    let mut uploaded_name = String::new();

    while let Ok(Some(mut field)) = multipart.next_field().await {
        let fname = field.file_name().map(|s| s.to_string()).unwrap_or_default();
        if !fname.ends_with(".tar.gz") {
            continue;
        }
        found = true;
        uploaded_name = fname;
        use tokio::io::AsyncWriteExt as _;
        let mut f = match tokio::fs::File::create(&tmp_path).await {
            Ok(f) => f,
            Err(e) => {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(serde_json::json!({"error": e.to_string()})),
                )
                    .into_response()
            }
        };
        let mut written: u64 = 0;
        while let Ok(Some(chunk)) = field.chunk().await {
            written = written.saturating_add(chunk.len() as u64);
            if written > MAX_RESTORE_UPLOAD_BYTES {
                let _ = tokio::fs::remove_file(&tmp_path).await;
                return (
                    StatusCode::PAYLOAD_TOO_LARGE,
                    Json(serde_json::json!({"error":"Backup archive exceeds maximum allowed size"})),
                )
                    .into_response();
            }
            if f.write_all(&chunk).await.is_err() {
                let _ = tokio::fs::remove_file(&tmp_path).await;
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(serde_json::json!({"error":"Write error"})),
                )
                    .into_response();
            }
        }
        let _ = f.flush().await;
        break;
    }

    if !found {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error":"No .tar.gz file uploaded"})),
        )
            .into_response();
    }

    let tmp_path2 = tmp_path.clone();
    let volume_path2 = volume_path.clone();
    let result = tokio::task::spawn_blocking(move || {
        // Validate archive integrity & safety BEFORE wiping existing server data!
        validate_tar_gz_archive(&tmp_path2)?;
        restore_to_volume(&volume_path2, &tmp_path2)
    })
    .await;

    let _ = tokio::fs::remove_file(&tmp_path).await;

    match result {
        Ok(Ok(())) => {
            let ip = auth::client_ip(&headers, addr);
            let actor = auth::session_username(&jar).unwrap_or_default();
            let _ = db::audit_log(
                &state.db,
                &actor,
                "backup.restore",
                &uploaded_name,
                &format!("#{}", db_id),
                &ip,
                &auth::user_agent(&headers),
            )
            .await;
            Json(serde_json::json!({"ok": true})).into_response()
        }
        Ok(Err(e)) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error": e})),
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({"error": e.to_string()})),
        )
            .into_response(),
    }
}

fn random_hex() -> String {
    let bytes: [u8; 16] = rand::rng().random();
    bytes.iter().map(|b| format!("{:02x}", b)).collect()
}

/// Validates that `archive` is a well-formed `.tar.gz` and contains no path traversal,
/// absolute paths, device nodes, or symlinks/hardlinks escaping the archive root.
pub fn validate_tar_gz_archive(archive: &StdPath) -> Result<(), String> {
    use flate2::read::GzDecoder;
    use std::fs;
    use std::path::PathBuf;

    let f = fs::File::open(archive).map_err(|e| format!("Cannot open archive: {e}"))?;
    let gz = GzDecoder::new(f);
    let mut tar = tar::Archive::new(gz);

    let mut entries = tar
        .entries()
        .map_err(|e| format!("Invalid tar.gz archive: {e}"))?;

    let mut seen_any = false;
    while let Some(entry_res) = entries.next() {
        let entry = entry_res.map_err(|e| format!("Corrupt tar.gz entry: {e}"))?;
        seen_any = true;

        let path = entry
            .path()
            .map_err(|e| format!("Invalid entry path in archive: {e}"))?;
        let mut depth: usize = 0;
        let mut normalized_parent = PathBuf::new();
        for comp in path.components() {
            match comp {
                Component::CurDir => {}
                Component::Normal(c) => {
                    depth += 1;
                    normalized_parent.push(c);
                }
                Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                    return Err(format!(
                        "Archive contains unsafe path '{}'",
                        path.display()
                    ));
                }
            }
        }

        let entry_type = entry.header().entry_type();
        if entry_type.is_block_special() || entry_type.is_character_special() || entry_type.is_fifo() {
            return Err(format!(
                "Archive contains disallowed special device '{}'",
                path.display()
            ));
        }

        if entry_type.is_symlink() || entry_type.is_hard_link() {
            let link_name = entry
                .link_name()
                .map_err(|e| format!("Invalid link in archive: {e}"))?
                .ok_or_else(|| "Archive link entry missing target".to_string())?;
            if link_name.is_absolute() {
                return Err(format!(
                    "Archive contains unsafe absolute link '{}' -> '{}'",
                    path.display(),
                    link_name.display()
                ));
            }
            // Verify relative link stays within archive root
            let mut target_depth: isize = if entry_type.is_symlink() {
                (depth.saturating_sub(1)) as isize
            } else {
                0
            };
            for c in link_name.components() {
                match c {
                    Component::CurDir => {}
                    Component::Normal(_) => target_depth += 1,
                    Component::ParentDir => {
                        target_depth -= 1;
                        if target_depth < 0 {
                            return Err(format!(
                                "Archive contains escaping link '{}' -> '{}'",
                                path.display(),
                                link_name.display()
                            ));
                        }
                    }
                    Component::RootDir | Component::Prefix(_) => {
                        return Err(format!(
                            "Archive contains unsafe link '{}' -> '{}'",
                            path.display(),
                            link_name.display()
                        ));
                    }
                }
            }
        }
    }

    if !seen_any {
        return Err("Archive is empty".to_string());
    }
    Ok(())
}

fn restore_to_volume(volume_path: &StdPath, archive: &StdPath) -> Result<(), String> {
    if let Ok(()) = try_direct_extract(volume_path, archive) {
        return Ok(());
    }
    docker_extract(volume_path, archive)
}

fn try_direct_extract(volume_path: &StdPath, archive: &StdPath) -> Result<(), String> {
    use flate2::read::GzDecoder;
    use std::fs;

    // Clear volume contents (archive already validated)
    for entry in fs::read_dir(volume_path).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let p = entry.path();
        let meta = fs::symlink_metadata(&p).map_err(|e| e.to_string())?;
        if meta.file_type().is_dir() {
            fs::remove_dir_all(&p).map_err(|e| format!("rm dir {:?}: {e}", p))?;
        } else {
            fs::remove_file(&p).map_err(|e| format!("rm file {:?}: {e}", p))?;
        }
    }

    let f = fs::File::open(archive).map_err(|e| e.to_string())?;
    let gz = GzDecoder::new(f);
    let mut tar = tar::Archive::new(gz);
    tar.set_preserve_permissions(true);
    tar.set_unpack_xattrs(false);
    tar.unpack(volume_path).map_err(|e| e.to_string())
}

fn docker_extract(volume_path: &StdPath, archive: &StdPath) -> Result<(), String> {
    let vol_mount = format!("{}:/mnt:rw", volume_path.display());
    let arc_mount = format!("{}:/restore.tar.gz:ro", archive.display());
    let out = std::process::Command::new(crate::runtime::cli_binary())
        .args([
            "run",
            "--rm",
            "-v",
            &vol_mount,
            "-v",
            &arc_mount,
            "alpine",
            "sh",
            "-c",
            "find /mnt -mindepth 1 -delete && tar xzf /restore.tar.gz -C /mnt",
        ])
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::write::GzEncoder;
    use flate2::Compression;

    #[test]
    fn validate_tar_gz_rejects_corrupt_and_escaping_symlinks() {
        let dir = std::env::temp_dir().join(format!("yx-bkp-test-{}", random_hex()));
        std::fs::create_dir_all(&dir).unwrap();

        // 1. Corrupt file must fail
        let bad = dir.join("bad.tar.gz");
        std::fs::write(&bad, b"not a gzip archive").unwrap();
        assert!(validate_tar_gz_archive(&bad).is_err());

        // 2. Escaping symlink inside valid tar.gz must fail
        let evil = dir.join("evil.tar.gz");
        {
            let f = std::fs::File::create(&evil).unwrap();
            let gz = GzEncoder::new(f, Compression::default());
            let mut builder = tar::Builder::new(gz);
            let mut header = tar::Header::new_gnu();
            header.set_entry_type(tar::EntryType::Symlink);
            header.set_size(0);
            header.set_cksum();
            builder.append_link(&mut header, "escape", "/etc/passwd").unwrap();
            builder.finish().unwrap();
        }
        assert!(validate_tar_gz_archive(&evil).is_err());

        // 3. Valid archive passes
        let good = dir.join("good.tar.gz");
        {
            let f = std::fs::File::create(&good).unwrap();
            let gz = GzEncoder::new(f, Compression::default());
            let mut builder = tar::Builder::new(gz);
            let data = b"hello server";
            let mut header = tar::Header::new_gnu();
            header.set_size(data.len() as u64);
            header.set_mode(0o644);
            header.set_cksum();
            builder.append_data(&mut header, "config.yml", &data[..]).unwrap();
            builder.finish().unwrap();
        }
        assert!(validate_tar_gz_archive(&good).is_ok());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
