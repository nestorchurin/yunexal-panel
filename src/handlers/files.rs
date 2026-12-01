use axum::{
    body::Bytes,
    extract::{ConnectInfo, Form, Multipart, Path, Query, State},
    http::StatusCode,
    http::HeaderMap,
    response::{Html, IntoResponse, Redirect},
    Extension, Json,
};
use axum_extra::extract::cookie::PrivateCookieJar;
use std::net::SocketAddr;
use crate::{auth, db, docker};
use crate::handlers::CspNonce;
use crate::state::AppState;
use super::templates::{ArchiveForm, CopyFileForm, CreateFileForm, DeleteFileQuery, DownloadBulkForm, ExtractForm, FileChunkCompleteQuery, FileChunkUploadQuery, FileContentQuery, FileEditTemplate, FileListQuery, FileUploadQuery, RenameFileForm, SaveFileForm};
use tokio_util::io::ReaderStream;

async fn can_read_files(state: &AppState, jar: &PrivateCookieJar, db_id: i64) -> bool {
    auth::can_access_server_permission(state, jar, db_id, "files", false).await
}

async fn can_write_files(state: &AppState, jar: &PrivateCookieJar, db_id: i64) -> bool {
    auth::can_access_server_permission(state, jar, db_id, "files", true).await
}

fn sanitized_upload_filename(filename: &str) -> String {
    std::path::Path::new(filename)
        .file_name()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("upload")
        .to_string()
}

fn chunk_upload_temp_path(db_id: i64, user_id: i64, upload_id: &str, fname: &str) -> std::path::PathBuf {
    let safe_id: String = upload_id.chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        .take(96)
        .collect();
    let safe_id = if safe_id.is_empty() { "upload".to_string() } else { safe_id };
    std::env::temp_dir().join(format!("yxchunk_s{}_u{}_{}_{}", db_id, user_id, safe_id, fname))
}

fn chunk_upload_dir(db_id: i64, user_id: i64, upload_id: &str, fname: &str) -> std::path::PathBuf {
    chunk_upload_temp_path(db_id, user_id, upload_id, fname).with_extension("parts")
}

fn chunk_part_path(db_id: i64, user_id: i64, upload_id: &str, fname: &str, chunk_index: u32) -> std::path::PathBuf {
    chunk_upload_dir(db_id, user_id, upload_id, fname).join(format!("{:08}.part", chunk_index))
}

fn random_upload_token() -> String {
    use rand::RngExt;
    let bytes: [u8; 8] = rand::rng().random();
    bytes.iter().map(|b| format!("{:02x}", b)).collect()
}

fn canon_vol_root(volume_path: &std::path::Path) -> std::path::PathBuf {
    volume_path
        .canonicalize()
        .unwrap_or_else(|_| volume_path.to_path_buf())
}

fn strip_vol_prefix(volume_path: &std::path::Path, target: &std::path::Path) -> String {
    let canon = canon_vol_root(volume_path);
    target
        .strip_prefix(&canon)
        .or_else(|_| target.strip_prefix(volume_path))
        .map(|p| p.display().to_string())
        .unwrap_or_default()
}

async fn install_uploaded_file(
    volume_path: &std::path::Path,
    dest_dir: &std::path::Path,
    fname: &str,
    tmp_path: &std::path::Path,
) -> Result<(), String> {
    let canon_root = canon_vol_root(volume_path);
    let file_path = dest_dir.join(fname);
    if !file_path.starts_with(&canon_root) && !file_path.starts_with(volume_path) {
        return Err(format!("path traversal blocked: {fname}"));
    }

    let tmp_str = tmp_path.display().to_string();
    if tokio::fs::rename(tmp_path, &file_path).await.is_ok() {
        return Ok(());
    }
    if tokio::fs::copy(tmp_path, &file_path).await.is_ok() {
        let _ = tokio::fs::remove_file(tmp_path).await;
        return Ok(());
    }

    let mount_vol = format!("{}:/mnt:rw", canon_root.display());
    let mount_tmp = format!("{}:/srcfile:ro", tmp_str);
    let rel_dst = {
        let r = strip_vol_prefix(volume_path, &file_path);
        if r.is_empty() { fname.to_string() } else { r }
    };
    let out = tokio::process::Command::new(crate::runtime::cli_binary())
        .args(["run", "--rm",
            "-v", &mount_tmp,
            "-v", &mount_vol,
            "alpine",
            "cp", "/srcfile", &format!("/mnt/{}", rel_dst)])
        .output().await;
    let _ = tokio::fs::remove_file(tmp_path).await;
    match out {
        Ok(o) if o.status.success() => Ok(()),
        Ok(o) => Err(format!("docker cp failed for {fname}: {}", String::from_utf8_lossy(&o.stderr))),
        Err(e) => Err(format!("docker spawn failed: {e}")),
    }
}

fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;")
     .replace('<', "&lt;")
     .replace('>', "&gt;")
     .replace('"', "&quot;")
     .replace('\'', "&#x27;")
}

fn format_size(bytes: u64) -> String {
    if bytes >= 1_073_741_824 {
        format!("{:.1} GB", bytes as f64 / 1_073_741_824.0)
    } else if bytes >= 1_048_576 {
        format!("{:.1} MB", bytes as f64 / 1_048_576.0)
    } else if bytes >= 1_024 {
        format!("{:.1} KB", bytes as f64 / 1_024.0)
    } else {
        format!("{} B", bytes)
    }
}

/// Returns (bootstrap-icon-class, color-class) for a filename based on its extension.
fn file_icon(name: &str) -> (&'static str, &'static str) {
    let lower = name.to_lowercase();
    // Special exact filenames (no or irrelevant extension)
    match lower.as_str() {
        "makefile" | "gnumakefile" | "dockerfile" | "containerfile"
        | "jenkinsfile" | "vagrantfile" | "procfile"
            => return ("bi-file-earmark-code", "fb-icon-shell"),
        "readme" | "changelog" | "changes" | "history" | "todo"
            => return ("bi-file-earmark-richtext", "fb-icon-markdown"),
        "license" | "licence" | "copying" | "notice" | "authors"
            => return ("bi-file-earmark-text", "fb-icon-text"),
        _ => {}
    }
    let ext = lower.rsplit('.').next().unwrap_or("");
    match ext {
        // ── General code ───────────────────────────────────────────────────
        "js"|"mjs"|"cjs"|"jsx"
        |"ts"|"tsx"
        |"rs"|"go"
        |"c"|"h"|"cpp"|"cc"|"cxx"|"hpp"|"hxx"
        |"cs"|"vb"|"fs"|"fsx"
        |"swift"|"dart"|"zig"|"nim"
        |"lua"|"rb"|"rake"|"gemspec"
        |"php"|"phtml"
        |"ex"|"exs"|"erl"|"hrl"
        |"clj"|"cljs"|"cljc"
        |"r"|"m"|"mm"
        |"elm"|"hs"|"lhs"
        |"pl"|"pm"|"tcl"
        |"coffee"|"litcoffee"
        |"json"|"jsonl"|"ndjson"|"geojson"
            => ("bi-file-earmark-code", "fb-icon-code"),
        // ── Python ─────────────────────────────────────────────────────────
        "py"|"pyw"|"pyi"|"ipynb"
            => ("bi-file-earmark-code", "fb-icon-python"),
        // ── Java / JVM ─────────────────────────────────────────────────────
        "java"|"class"
        |"kt"|"kts"
        |"scala"|"sc"
        |"groovy"|"gradle"
            => ("bi-file-earmark-code", "fb-icon-java"),
        // ── Shell / scripts ────────────────────────────────────────────────
        "sh"|"bash"|"zsh"|"fish"|"ksh"|"csh"
        |"bat"|"cmd"
        |"ps1"|"psm1"|"psd1"
            => ("bi-file-earmark-code", "fb-icon-shell"),
        // ── HTML / templates ───────────────────────────────────────────────
        "html"|"htm"|"xhtml"
        |"jinja"|"jinja2"|"j2"|"njk"|"hbs"|"ejs"|"twig"|"erb"|"mustache"
            => ("bi-file-earmark-code", "fb-icon-html"),
        // ── CSS / styles ───────────────────────────────────────────────────
        "css"|"scss"|"sass"|"less"|"styl"
            => ("bi-file-earmark-code", "fb-icon-css"),
        // ── SQL / Database ─────────────────────────────────────────────────
        "sql"|"db"|"sqlite"|"sqlite3"
            => ("bi-file-earmark-code", "fb-icon-data"),
        // ── Config / markup ────────────────────────────────────────────────
        "yaml"|"yml"|"toml"
        |"properties"|"conf"|"cfg"|"config"|"ini"
        |"env"|"envrc"
        |"xml"|"xsd"|"xsl"|"xslt"|"dtd"|"wsdl"|"plist"
        |"csproj"|"vbproj"|"fsproj"|"proj"|"targets"|"props"
        |"gitignore"|"gitattributes"|"gitmodules"
        |"hgignore"|"npmrc"|"nvmrc"
        |"editorconfig"|"babelrc"|"eslintrc"|"prettierrc"
        |"stylelintrc"|"dockerignore"|"slugignore"
            => ("bi-file-earmark-ruled", "fb-icon-config"),
        // ── Data files ─────────────────────────────────────────────────────
        "csv"|"tsv"|"psv"
            => ("bi-file-earmark-spreadsheet", "fb-icon-data"),
        // ── Text / plain docs ──────────────────────────────────────────────
        "txt"|"text"|"nfo"|"rst"|"adoc"|"asciidoc"
            => ("bi-file-earmark-text", "fb-icon-text"),
        "md"|"markdown"|"mdown"|"mkd"|"rmd"
            => ("bi-file-earmark-richtext", "fb-icon-markdown"),
        "log"|"logs"
            => ("bi-file-earmark-text", "fb-icon-log"),
        // ── Office / documents ─────────────────────────────────────────────
        "pdf"
            => ("bi-file-earmark-pdf", "fb-icon-pdf"),
        "doc"|"docx"|"odt"
            => ("bi-file-earmark-word", "fb-icon-config"),
        "xls"|"xlsx"|"ods"
            => ("bi-file-earmark-spreadsheet", "fb-icon-data"),
        "ppt"|"pptx"|"odp"
            => ("bi-file-earmark-ppt", "fb-icon-log"),
        // ── Archives ───────────────────────────────────────────────────────
        "zip"|"tar"|"gz"|"bz2"|"xz"|"7z"|"rar"
        |"tgz"|"tbz2"|"txz"
        |"cab"|"iso"|"z"|"lz"|"lzma"|"zst"
            => ("bi-file-earmark-zip", "fb-icon-archive"),
        "jar"|"war"|"ear"
        |"apk"|"deb"|"rpm"|"pkg"
            => ("bi-file-earmark-zip", "fb-icon-jar"),
        // ── Images ─────────────────────────────────────────────────────────
        "png"|"jpg"|"jpeg"|"gif"|"ico"|"svg"|"webp"
        |"bmp"|"tiff"|"tif"|"avif"|"heic"|"heif"
        |"raw"|"dng"|"psd"|"ai"|"eps"|"xcf"
            => ("bi-file-earmark-image", "fb-icon-image"),
        // ── Audio ──────────────────────────────────────────────────────────
        "mp3"|"wav"|"ogg"|"flac"|"aac"|"m4a"
        |"wma"|"opus"|"aiff"|"au"|"mid"|"midi"
            => ("bi-file-earmark-music", "fb-icon-audio"),
        // ── Video ──────────────────────────────────────────────────────────
        "mp4"|"avi"|"mkv"|"mov"|"wmv"|"flv"
        |"webm"|"m4v"|"3gp"|"ogv"
            => ("bi-file-earmark-play", "fb-icon-video"),
        // ── Binary / Executable ────────────────────────────────────────────
        "exe"|"dll"|"so"|"dylib"
        |"bin"|"elf"|"o"|"a"|"obj"|"lib"|"out"
        |"wasm"
            => ("bi-file-earmark-binary", "fb-icon-binary"),
        // ── Certificates / Keys ────────────────────────────────────────────
        "pem"|"crt"|"cer"|"key"|"pub"
        |"p12"|"pfx"|"jks"|"keystore"
            => ("bi-file-earmark-lock", "fb-icon-lock"),
        // ── Fonts ──────────────────────────────────────────────────────────
        "ttf"|"otf"|"woff"|"woff2"|"eot"
            => ("bi-file-earmark-font", "fb-icon-code"),
        _ => ("bi-file-earmark", "fb-icon-text"),
    }
}

fn is_extractable(name: &str) -> bool {
    let n = name.to_lowercase();
    n.ends_with(".tar.gz") || n.ends_with(".tgz")
    || n.ends_with(".tar.bz2") || n.ends_with(".tbz2")
    || n.ends_with(".tar.xz") || n.ends_with(".txz")
    || n.ends_with(".tar") || n.ends_with(".zip") || n.ends_with(".jar")
    || n.ends_with(".rar") || n.ends_with(".7z")
    || n.ends_with(".gz") || n.ends_with(".bz2") || n.ends_with(".xz")
}

fn is_editable_file(name: &str) -> bool {
    let lower = name.to_lowercase();
    if is_extractable(name) {
        return false;
    }

    let ext = lower.rsplit('.').next().unwrap_or("");
    let non_editable = matches!(
        ext,
        // binaries / executables
        "exe" | "dll" | "so" | "dylib" | "bin" | "elf" | "o" | "a" | "obj" | "lib" | "out" | "wasm" | "class"
        // package / app artifacts
        | "jar" | "war" | "ear" | "apk" | "deb" | "rpm" | "pkg"
        // images
        | "png" | "jpg" | "jpeg" | "gif" | "ico" | "svg" | "webp" | "bmp" | "tiff" | "tif" | "avif" | "heic" | "heif" | "raw" | "dng" | "psd" | "ai" | "eps" | "xcf"
        // audio / video
        | "mp3" | "wav" | "ogg" | "flac" | "aac" | "m4a" | "wma" | "opus" | "aiff" | "au" | "mid" | "midi"
        | "mp4" | "avi" | "mkv" | "mov" | "wmv" | "flv" | "webm" | "m4v" | "3gp" | "ogv"
        // office / documents
        | "pdf" | "doc" | "docx" | "odt" | "xls" | "xlsx" | "ods" | "ppt" | "pptx" | "odp"
        // databases and font assets
        | "db" | "sqlite" | "sqlite3" | "ttf" | "otf" | "woff" | "woff2" | "eot"
    );

    !non_editable
}

fn archive_extract_dir_name(name: &str) -> String {
    const SUFFIXES: [&str; 14] = [
        ".tar.gz",
        ".tgz",
        ".tar.bz2",
        ".tbz2",
        ".tar.xz",
        ".txz",
        ".tar",
        ".zip",
        ".jar",
        ".rar",
        ".7z",
        ".gz",
        ".bz2",
        ".xz",
    ];

    let lower = name.to_lowercase();
    for suffix in SUFFIXES {
        if lower.ends_with(suffix) && name.len() > suffix.len() {
            return name[..name.len() - suffix.len()].to_string();
        }
    }

    std::path::Path::new(name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(name)
        .to_string()
}

/// Builds a breadcrumb bar HTML for the given path.
fn build_breadcrumb(db_id: i64, path: &str) -> String {
    let mut h = String::from(r#"<div class="fb-pathbar">"#);
    h.push_str(&format!(
        r##"<a class="fb-bc-root" hx-get="/api/servers/{}/files/list?path=/" hx-target="#file-browser" hx-swap="outerHTML"><i class="bi bi-house-fill"></i> root</a>"##,
        db_id
    ));
    if path != "/" {
        let segs: Vec<&str> = path.trim_start_matches('/').split('/').filter(|s| !s.is_empty()).collect();
        let mut acc = String::new();
        for (i, seg) in segs.iter().enumerate() {
            acc.push('/');
            acc.push_str(seg);
            h.push_str(r#"<span class="fb-bc-sep">›</span>"#);
            if i == segs.len() - 1 {
                h.push_str(&format!(r#"<span class="fb-bc-seg current">{}</span>"#, escape_html(seg)));
            } else {
                h.push_str(&format!(
                    r##"<a class="fb-bc-seg" hx-get="/api/servers/{}/files/list?path={}" hx-target="#file-browser" hx-swap="outerHTML">{}</a>"##,
                    db_id, escape_html(&acc), escape_html(seg)
                ));
            }
        }
    }
    h.push_str("</div>");
    h
}

pub async fn list_files_api(
    State(state): State<AppState>,
    jar: PrivateCookieJar,
    Path(db_id): Path<i64>,
    Query(query): Query<FileListQuery>,
) -> impl IntoResponse {
    if !can_read_files(&state, &jar, db_id).await {
        return Html(String::from(r#"<div id="file-browser"><p style="color:var(--err);padding:1rem;">Access denied</p></div>"#)).into_response();
    }
    let docker_id = match db::get_container_id_by_server_id(&state.db, db_id).await.ok().flatten() {
        Some(cid) => cid,
        None => return Html(String::from(r#"<div id="file-browser"><p style="color:var(--err);padding:1rem;">Server not found</p></div>"#)).into_response(),
    };
    let path = query.path.unwrap_or_else(|| "/".to_string());
    let volume_dir = docker::get_volume_dir(&state.docker, &docker_id)
        .await
        .unwrap_or_else(|_| docker_id.clone());

    // ── Path traversal guard ──
    let volume_path = docker::volume_dir_to_path(&volume_dir);
    if resolve_path(&volume_path, &path).is_none() {
        return Html(String::from(r#"<div id="file-browser"><p style="color:var(--err);padding:1rem;">Access denied</p></div>"#)).into_response();
    }

    let safe_path_attr = escape_html(&path);
    let mut html = format!(
        r#"<div id="file-browser" data-path="{}" hx-trigger="file-created from:body" hx-get="/api/servers/{}/files/list?path={}" hx-swap="outerHTML">"#,
        safe_path_attr, db_id, safe_path_attr
    );

    html.push_str(&build_breadcrumb(db_id, &path));
    html.push_str(r#"<div class="fb-sel-bar" id="fb-sel-bar"><label class="fb-sel-all"><span class="fb-cb-wrap"><input type="checkbox" class="fb-cb" id="fb-cb-all"><span class="fb-cb-box"></span></span>All</label><span class="fb-sel-count" id="fb-sel-count"></span><div class="fb-sel-actions"><button type="button" class="fb-sel-btn fb-sel-btn-copy" id="fb-btn-copy"><i class="bi bi-files"></i> Copy</button><button type="button" class="fb-sel-btn fb-sel-btn-cut" id="fb-btn-cut"><i class="bi bi-scissors"></i> Cut</button><div class="fb-sel-divider"></div><button type="button" class="fb-sel-btn fb-sel-btn-archive" id="fb-btn-archive"><i class="bi bi-file-earmark-zip"></i> Archive</button><button type="button" class="fb-sel-btn fb-sel-btn-download" id="fb-btn-download"><i class="bi bi-download"></i> Download</button><div class="fb-sel-divider"></div><button type="button" class="fb-sel-btn fb-sel-btn-delete" id="fb-btn-delete"><i class="bi bi-trash3"></i> Delete</button></div></div>"#);
    html.push_str(r#"<div class="fb-list">"#);

    match docker::list_files(&state.docker, &volume_dir, &path).await {
        Ok(files) => {
            // Back (..) row
            if path != "/" {
                let parent = std::path::Path::new(&path)
                    .parent()
                    .unwrap_or(std::path::Path::new("/"))
                    .to_str()
                    .unwrap_or("/");
                html.push_str(&format!(
                    r##"<a class="fb-row fb-row-back" hx-get="/api/servers/{}/files/list?path={}" hx-target="#file-browser" hx-swap="outerHTML"><div class="fb-icon fb-icon-back"><i class="bi bi-arrow-left"></i></div><div class="fb-name">..</div><div class="fb-meta">back</div></a><div class="fb-divider"></div>"##,
                    db_id, escape_html(parent)
                ));
            }

            if files.is_empty() {
                html.push_str(r#"<div class="fb-empty"><i class="bi bi-folder2-open"></i><div>This folder is empty</div></div>"#);
            }

            for (file, fsize) in &files {
                let is_dir = file.ends_with('/');
                let clean_name = file.trim_end_matches('/');
                let full_path = if path == "/" {
                    format!("/{}", clean_name)
                } else {
                    format!("{}/{}", path.trim_end_matches('/'), clean_name)
                };
                let safe_name = escape_html(clean_name);
                let safe_full = escape_html(&full_path);

                if is_dir {
                    html.push_str(&format!(
                        r##"<a class="fb-row fb-row-dir" data-path="{}" data-type="dir" hx-get="/api/servers/{}/files/list?path={}" hx-target="#file-browser" hx-swap="outerHTML"><label class="fb-cb-wrap" onclick="event.stopPropagation()"><input type="checkbox" class="fb-cb" value="{}"><span class="fb-cb-box"></span></label><div class="fb-icon fb-icon-dir"><i class="bi bi-folder-fill"></i></div><div class="fb-name">{}</div><div class="fb-meta">folder</div></a>"##,
                        safe_full, db_id, safe_full, safe_full, safe_name
                    ));
                } else {
                    let (icon, color) = file_icon(clean_name);
                    let editable = is_editable_file(clean_name);
                    let archive_attr = if is_extractable(clean_name) { " data-archive=\"true\"" } else { "" };
                    let editable_attr = if editable { "true" } else { "false" };
                    let meta_label = match fsize {
                        Some(b) => format_size(*b),
                        None => {
                            let raw_ext = clean_name.rsplit('.').next().unwrap_or(clean_name);
                            if raw_ext != clean_name && raw_ext.len() <= 8 {
                                format!(".{}", escape_html(raw_ext))
                            } else {
                                "file".to_string()
                            }
                        }
                    };
                    if editable {
                        html.push_str(&format!(
                            r#"<a class="fb-row fb-row-file" data-path="{}" data-type="file" data-editable="{}"{} href="/servers/{}/files/edit?path={}"><label class="fb-cb-wrap" onclick="event.stopPropagation()"><input type="checkbox" class="fb-cb" value="{}"><span class="fb-cb-box"></span></label><div class="fb-icon {}"><i class="bi {}"></i></div><div class="fb-name">{}</div><div class="fb-meta">{}</div></a>"#,
                            safe_full, editable_attr, archive_attr, db_id, urlencoding::encode(&full_path),
                            safe_full, color, icon, safe_name, meta_label
                        ));
                    } else {
                        html.push_str(&format!(
                            r#"<div class="fb-row fb-row-file fb-row-noedit" data-path="{}" data-type="file" data-editable="{}"{} title="This file type cannot be edited in the panel"><label class="fb-cb-wrap" onclick="event.stopPropagation()"><input type="checkbox" class="fb-cb" value="{}"><span class="fb-cb-box"></span></label><div class="fb-icon {}"><i class="bi {}"></i></div><div class="fb-name">{}</div><div class="fb-meta">{}</div></div>"#,
                            safe_full, editable_attr, archive_attr,
                            safe_full, color, icon, safe_name, meta_label
                        ));
                    }
                }
            }
        }
        Err(e) => {
            html.push_str(&format!(
                r#"<div class="fb-empty"><i class="bi bi-exclamation-triangle" style="color:var(--err)"></i><div style="color:var(--err)">{}</div></div>"#,
                escape_html(&e.to_string())
            ));
        }
    }

    html.push_str("</div></div>"); // close fb-list + file-browser
    Html(html).into_response()
}

/// GET /api/servers/{id}/files/read?path=... — JSON file reader for SPA editor & SDK (5 MiB cap).
pub async fn read_file_json(
    State(state): State<AppState>,
    jar: PrivateCookieJar,
    Path(db_id): Path<i64>,
    Query(query): Query<FileContentQuery>,
) -> impl IntoResponse {
    if !can_read_files(&state, &jar, db_id).await {
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({"ok": false, "error": "Access denied"})),
        )
            .into_response();
    }
    let docker_id = match db::get_container_id_by_server_id(&state.db, db_id).await.ok().flatten() {
        Some(cid) => cid,
        None => {
            return (
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({"ok": false, "error": "Server not found"})),
            )
                .into_response();
        }
    };
    let volume_dir = docker::get_volume_dir(&state.docker, &docker_id)
        .await
        .unwrap_or_else(|_| docker_id.clone());
    let volume_path = docker::volume_dir_to_path(&volume_dir);
    let Some(file_path) = resolve_path(&volume_path, &query.path) else {
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({"ok": false, "error": "Invalid path"})),
        )
            .into_response();
    };
    let filename = file_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(&query.path)
        .to_string();
    if !is_editable_file(&filename) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"ok": false, "error": "Binary or archive files cannot be edited as text"})),
        )
            .into_response();
    }
    const MAX_EDIT_BYTES: u64 = 5 * 1024 * 1024;
    let meta = match tokio::fs::metadata(&file_path).await {
        Ok(m) => m,
        Err(_) => {
            return (
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({"ok": false, "error": "File not found"})),
            )
                .into_response();
        }
    };
    if meta.is_dir() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"ok": false, "error": "Cannot open directory in editor"})),
        )
            .into_response();
    }
    if meta.len() > MAX_EDIT_BYTES {
        return (
            StatusCode::PAYLOAD_TOO_LARGE,
            Json(serde_json::json!({"ok": false, "error": "File exceeds 5 MiB editor limit"})),
        )
            .into_response();
    }
    match tokio::fs::read(&file_path).await {
        Ok(bytes) => {
            let content = String::from_utf8_lossy(&bytes).into_owned();
            let can_write = can_write_files(&state, &jar, db_id).await;
            Json(serde_json::json!({
                "ok": true,
                "path": query.path,
                "filename": filename,
                "content": content,
                "size_bytes": bytes.len(),
                "can_write": can_write,
            }))
            .into_response()
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({"ok": false, "error": format!("Failed to read file: {e}")})),
        )
            .into_response(),
    }
}

pub async fn edit_file_page(
    State(state): State<AppState>,
    jar: PrivateCookieJar,
    Path(db_id): Path<i64>,
    Query(query): Query<FileContentQuery>,
    Extension(CspNonce(nonce)): Extension<CspNonce>,
) -> impl IntoResponse {
    if !can_read_files(&state, &jar, db_id).await {
        return Redirect::to("/").into_response();
    }
    let can_members = auth::can_access_server_permission(&state, &jar, db_id, "members", false).await;
    let (docker_id, db_name) = match db::get_server_info_by_db_id(&state.db, db_id).await.ok().flatten() {
        Some(row) => row,
        None => return Redirect::to("/").into_response(),
    };
    let volume_dir = docker::get_volume_dir(&state.docker, &docker_id)
        .await
        .unwrap_or_else(|_| docker_id.clone());
    let volume_path = docker::volume_dir_to_path(&volume_dir);

    let file_path = match resolve_path(&volume_path, &query.path) {
        Some(p) => p,
        None => return Redirect::to(&format!("/servers/{}/files", db_id)).into_response(),
    };

    let filename = file_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_string();
    if !is_editable_file(&filename) {
        return Redirect::to(&format!("/servers/{}/files", db_id)).into_response();
    }

    // Cap editable file size at 5 MiB to prevent OOM when opening huge log files.
    const MAX_EDIT_FILE_BYTES: u64 = 5 * 1024 * 1024;
    if let Ok(meta) = tokio::fs::metadata(&file_path).await {
        if meta.len() > MAX_EDIT_FILE_BYTES {
            return (
                StatusCode::PAYLOAD_TOO_LARGE,
                "File is too large to edit in browser (max 5 MiB). Download it instead.",
            )
                .into_response();
        }
    }

    let container = match crate::docker::get_container(&state.docker, &docker_id).await {
        Ok(mut c) => { c.db_id = db_id; c.name = db_name; c }
        Err(_) => return Redirect::to("/").into_response(),
    };

    let content = tokio::fs::read_to_string(&file_path).await.unwrap_or_default();

    let ace_mode = if filename.ends_with(".json") {
        "ace/mode/json"
    } else if filename.ends_with(".yaml") || filename.ends_with(".yml") {
        "ace/mode/yaml"
    } else if filename.ends_with(".xml") {
        "ace/mode/xml"
    } else if filename.ends_with(".properties") {
        "ace/mode/properties"
    } else {
        "ace/mode/text"
    }
    .to_string();

    super::templates::render(FileEditTemplate {
        id: db_id,
        container,
        can_members,
        path: query.path,
        filename,
        content,
        ace_mode,
        active_tab: "files",
        nonce,
    })
    .into_response()
}

pub async fn save_file_content(
    State(state): State<AppState>,
    jar: PrivateCookieJar,
    addr: ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Path(db_id): Path<i64>,
    Form(form): Form<SaveFileForm>,
) -> impl IntoResponse {
    let ip = auth::client_ip(&headers, addr);
    if !can_write_files(&state, &jar, db_id).await {
        return (StatusCode::FORBIDDEN, "Access denied").into_response();
    }
    let docker_id = match db::get_container_id_by_server_id(&state.db, db_id).await.ok().flatten() {
        Some(cid) => cid,
        None => return (StatusCode::NOT_FOUND, "Server not found").into_response(),
    };
    let volume_dir = docker::get_volume_dir(&state.docker, &docker_id)
        .await
        .unwrap_or_else(|_| docker_id.clone());
    let volume_path = docker::volume_dir_to_path(&volume_dir);

    let file_path = match resolve_path(&volume_path, &form.path) {
        Some(p) => p,
        None => return (StatusCode::FORBIDDEN, "Access Denied").into_response(),
    };
    let filename = file_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_string();
    if !is_editable_file(&filename) {
        return (StatusCode::BAD_REQUEST, "This file type is not editable in the panel").into_response();
    }
    let rel_path = strip_vol_prefix(&volume_path, &file_path);

    // Try direct write first.
    match tokio::fs::write(&file_path, form.content.as_bytes()).await {
        Ok(_) => {
            let actor = auth::session_username(&jar).unwrap_or_default();
            let _ = db::audit_log(&state.db, &actor, "file.save", &form.path, &format!("#{}", db_id), &ip, &auth::user_agent(&headers)).await;
            return (StatusCode::OK, "ok").into_response();
        }
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
            // Files are root-owned (created by Docker). Fall through to docker write.
        }
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, format!("Failed to save: {}", e)).into_response(),
    }

    // Fallback: write via a temporary Alpine container (bypasses root ownership).
    // This is the same pattern used for bandwidth limiting.
    let mount_arg = format!("{}:/mnt:rw", volume_path.display());
    let sh_cmd = format!("cat > '/mnt/{}'", rel_path.replace('\'', "'\\''"));
    let mut child = match tokio::process::Command::new(crate::runtime::cli_binary())
        .args(["run", "--rm", "-i", "-v", &mount_arg, "alpine", "sh", "-c", &sh_cmd])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .spawn()
    {
        Ok(c) => c,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, format!("Failed to spawn docker: {}", e)).into_response(),
    };

    if let Some(mut stdin) = child.stdin.take() {
        use tokio::io::AsyncWriteExt;
        let _ = stdin.write_all(form.content.as_bytes()).await;
    }

    match child.wait_with_output().await {
        Ok(out) if out.status.success() => {
            let actor = auth::session_username(&jar).unwrap_or_default();
            let _ = db::audit_log(&state.db, &actor, "file.save", &form.path, &format!("#{}", db_id), &ip, &auth::user_agent(&headers)).await;
            (StatusCode::OK, "ok").into_response()
        }
        Ok(out) => (StatusCode::INTERNAL_SERVER_ERROR,
            format!("Docker write failed: {}", String::from_utf8_lossy(&out.stderr))).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, format!("Failed: {}", e)).into_response(),
    }
}

pub async fn create_new_file(
    State(state): State<AppState>,
    jar: PrivateCookieJar,
    addr: ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Path(db_id): Path<i64>,
    Form(form): Form<CreateFileForm>,
) -> impl IntoResponse {
    let ip = auth::client_ip(&headers, addr);
    if !can_write_files(&state, &jar, db_id).await {
        return "Access denied".into_response();
    }
    let docker_id = match db::get_container_id_by_server_id(&state.db, db_id).await.ok().flatten() {
        Some(cid) => cid,
        None => return "Server not found".into_response(),
    };
    let volume_dir = docker::get_volume_dir(&state.docker, &docker_id)
        .await
        .unwrap_or_else(|_| docker_id.clone());
    let volume_path = docker::volume_dir_to_path(&volume_dir);

    let name = form.name.trim();
    if !is_safe_entry_name(name) {
        return "Invalid name".into_response();
    }

    let create_folder = matches!(
        form.entry_type.trim().to_lowercase().as_str(),
        "folder" | "dir" | "directory"
    );

    // Resolve the target directory from form.path
    let dir_path = {
        let p = form.path.trim();
        if p.is_empty() || p == "/" {
            volume_path.clone()
        } else {
            match resolve_path(&volume_path, p) {
                Some(p) => p,
                None => return "Access denied".into_response(),
            }
        }
    };
    // Create directory via Docker if needed (root-owned volume)
    let rel_dir = strip_vol_prefix(&volume_path, &dir_path);
    if !dir_path.exists() {
        let cmd = if rel_dir.is_empty() {
            "true".to_string()
        } else {
            format!("mkdir -p '/mnt/{}'", sh_esc(&rel_dir))
        };
        if let Err(e) = docker_volume_cmd(&volume_path, &cmd).await {
            return format!("Failed to create directory: {e}").into_response();
        }
    }

    let file_path = dir_path.join(name);
    if file_path.exists() {
        return if create_folder {
            "Folder already exists".into_response()
        } else {
            "File already exists".into_response()
        };
    }

    let rel_file = strip_vol_prefix(&volume_path, &file_path);

    if create_folder {
        let create_result = tokio::fs::create_dir(&file_path).await;
        if let Err(e) = create_result {
            if e.kind() == std::io::ErrorKind::PermissionDenied {
                let cmd = format!("mkdir '/mnt/{}'", sh_esc(&rel_file));
                if let Err(e2) = docker_volume_cmd(&volume_path, &cmd).await {
                    return format!("Failed to create folder: {e2}").into_response();
                }
            } else {
                return format!("Failed to create folder: {e}").into_response();
            }
        }
    } else {
        let create_result = tokio::fs::write(&file_path, "").await;
        if let Err(e) = create_result {
            if e.kind() == std::io::ErrorKind::PermissionDenied {
                let cmd = format!("touch '/mnt/{}'", sh_esc(&rel_file));
                if let Err(e2) = docker_volume_cmd(&volume_path, &cmd).await {
                    return format!("Failed to create file: {e2}").into_response();
                }
            } else {
                return format!("Failed to create file: {e}").into_response();
            }
        }
    }

    let actor = auth::session_username(&jar).unwrap_or_default();
    let audit_action = if create_folder { "folder.create" } else { "file.create" };
    let _ = db::audit_log(&state.db, &actor, audit_action, name, &format!("#{}", db_id), &ip, &auth::user_agent(&headers)).await;

    [(
        axum::http::header::HeaderName::from_static("hx-trigger"),
        "file-created",
    )]
    .into_response()
}

fn is_safe_entry_name(name: &str) -> bool {
    crate::path_guard::is_safe_entry_name(name)
}

// ── Run a shell command inside Alpine with the volume mounted ───────────────
/// Runs `sh -c {cmd}` inside `docker run --rm alpine` with the volume mounted at /mnt.
/// Returns Ok(()) on success, Err(message) on failure.
async fn docker_volume_cmd(volume_path: &std::path::Path, cmd: &str) -> Result<(), String> {
    let mount_arg = format!("{}:/mnt:rw", volume_path.display());
    let out = tokio::process::Command::new(crate::runtime::cli_binary())
        .args(["run", "--rm", "-v", &mount_arg, "alpine", "sh", "-c", cmd])
        .output()
        .await
        .map_err(|e| format!("docker spawn failed: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

/// Shell-escape a path segment for use inside single-quoted strings.
fn sh_esc(s: &str) -> String {
    crate::path_guard::sh_esc(s)
}

#[cfg(unix)]
fn owner_uid_gid(path: &std::path::Path) -> Option<(u32, u32)> {
    use std::os::unix::fs::MetadataExt;
    let md = std::fs::metadata(path).ok()?;
    Some((md.uid(), md.gid()))
}

#[cfg(not(unix))]
fn owner_uid_gid(_path: &std::path::Path) -> Option<(u32, u32)> {
    None
}

// ── JSON file listing ──────────────────────────────────────────────────────────

#[derive(serde::Serialize)]
pub struct FileJsonEntry {
    name: String,
    path: String,
    is_dir: bool,
    editable: bool,
    meta: String,
    icon: String,
    color: String,
    is_archive: bool,
}

pub async fn list_files_json(
    State(state): State<AppState>,
    jar: PrivateCookieJar,
    Path(db_id): Path<i64>,
    Query(query): Query<FileListQuery>,
) -> impl IntoResponse {
    if !can_read_files(&state, &jar, db_id).await {
        return (StatusCode::FORBIDDEN, Json(Vec::<FileJsonEntry>::new())).into_response();
    }
    let docker_id = match db::get_container_id_by_server_id(&state.db, db_id).await.ok().flatten() {
        Some(cid) => cid,
        None => return (StatusCode::NOT_FOUND, Json(Vec::<FileJsonEntry>::new())).into_response(),
    };
    let path = query.path.unwrap_or_else(|| "/".to_string());
    let volume_dir = docker::get_volume_dir(&state.docker, &docker_id)
        .await
        .unwrap_or_else(|_| docker_id.clone());

    let volume_path = docker::volume_dir_to_path(&volume_dir);
    if resolve_path(&volume_path, &path).is_none() {
        return (StatusCode::FORBIDDEN, Json(Vec::<FileJsonEntry>::new())).into_response();
    }

    match docker::list_files(&state.docker, &volume_dir, &path).await {
        Ok(files) => {
            let entries: Vec<FileJsonEntry> = files.iter().map(|(file, fsize)| {
                let is_dir = file.ends_with('/');
                let clean_name = file.trim_end_matches('/').to_string();
                let full_path = if path == "/" {
                    format!("/{}", clean_name)
                } else {
                    format!("{}/{}", path.trim_end_matches('/'), clean_name)
                };
                if is_dir {
                    FileJsonEntry {
                        name: clean_name,
                        path: full_path,
                        is_dir: true,
                        editable: true,
                        meta: "folder".to_string(),
                        icon: "bi-folder-fill".to_string(),
                        color: "fb-icon-dir".to_string(),
                        is_archive: false,
                    }
                } else {
                    let (icon, color) = file_icon(&clean_name);
                    let editable = is_editable_file(&clean_name);
                    let meta = match fsize {
                        Some(b) => format_size(*b),
                        None => {
                            let raw_ext = clean_name.rsplit('.').next().unwrap_or(&clean_name);
                            if raw_ext != clean_name.as_str() && raw_ext.len() <= 8 {
                                format!(".{}", raw_ext)
                            } else {
                                "file".to_string()
                            }
                        }
                    };
                    FileJsonEntry {
                        is_archive: is_extractable(&clean_name),
                        name: clean_name,
                        path: full_path,
                        is_dir: false,
                        editable,
                        meta,
                        icon: icon.to_string(),
                        color: color.to_string(),
                    }
                }
            }).collect();
            Json(entries).into_response()
        }
        Err(_) => (StatusCode::INTERNAL_SERVER_ERROR, Json(Vec::<FileJsonEntry>::new())).into_response(),
    }
}

// ── Helper to resolve and guard a volume-relative path ───────────────────────
/// Resolves `rel` strictly inside `volume_path` (blocks `..`, symlink escapes, dangling symlinks).
fn resolve_path(
    volume_path: &std::path::Path,
    rel: &str,
) -> Option<std::path::PathBuf> {
    crate::path_guard::resolve_confined_path(volume_path, rel, false)
}

/// Resolves `rel` inside `volume_path` without following the final symlink component (for delete/unlink).
fn resolve_path_no_follow(
    volume_path: &std::path::Path,
    rel: &str,
) -> Option<std::path::PathBuf> {
    crate::path_guard::resolve_confined_path(volume_path, rel, true)
}

fn is_volume_root(volume_path: &std::path::Path, candidate: &std::path::Path) -> bool {
    let canon_root = volume_path
        .canonicalize()
        .unwrap_or_else(|_| volume_path.to_path_buf());
    candidate == canon_root || candidate == volume_path
}

async fn remove_confined_entry(
    volume_path: &std::path::Path,
    target: &std::path::Path,
) -> Result<(), String> {
    let meta = tokio::fs::symlink_metadata(target)
        .await
        .map_err(|e| e.to_string())?;

    let direct_res = if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
        tokio::fs::remove_file(target).await
    } else {
        tokio::fs::remove_dir_all(target).await
    };

    match direct_res {
        Ok(_) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
            let canon_root = volume_path
                .canonicalize()
                .unwrap_or_else(|_| volume_path.to_path_buf());
            let rel = target
                .strip_prefix(&canon_root)
                .or_else(|_| target.strip_prefix(volume_path))
                .map(|p| p.display().to_string())
                .map_err(|_| "Cannot compute relative path for delete".to_string())?;
            if rel.is_empty() {
                return Err("Cannot delete volume root".to_string());
            }
            let cmd = format!("rm -rf -- '/mnt/{}'", sh_esc(&rel));
            docker_volume_cmd(volume_path, &cmd).await
        }
        Err(e) => Err(e.to_string()),
    }
}

// ── DELETE a file or directory ────────────────────────────────────────────────
pub async fn delete_file(
    State(state): State<AppState>,
    jar: PrivateCookieJar,
    addr: ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Path(db_id): Path<i64>,
    Query(query): Query<DeleteFileQuery>,
) -> impl IntoResponse {
    let ip = auth::client_ip(&headers, addr);
    if !can_write_files(&state, &jar, db_id).await {
        return (StatusCode::FORBIDDEN, "Access denied").into_response();
    }
    let docker_id = match db::get_container_id_by_server_id(&state.db, db_id).await.ok().flatten() {
        Some(cid) => cid,
        None => return (StatusCode::NOT_FOUND, "Server not found").into_response(),
    };
    let volume_dir = docker::get_volume_dir(&state.docker, &docker_id).await
        .unwrap_or_else(|_| docker_id.clone());
    let volume_path = docker::volume_dir_to_path(&volume_dir);

    let target = match resolve_path_no_follow(&volume_path, &query.path) {
        Some(p) => p,
        None => return (StatusCode::FORBIDDEN, "Access denied").into_response(),
    };
    if is_volume_root(&volume_path, &target) {
        return (StatusCode::BAD_REQUEST, "Cannot delete volume root").into_response();
    }
    if tokio::fs::symlink_metadata(&target).await.is_err() {
        return (StatusCode::NOT_FOUND, "Not found").into_response();
    }

    match remove_confined_entry(&volume_path, &target).await {
        Ok(_) => {
            let actor = auth::session_username(&jar).unwrap_or_default();
            let _ = db::audit_log(&state.db, &actor, "file.delete", &query.path, &format!("#{}", db_id), &ip, &auth::user_agent(&headers)).await;
            (
                StatusCode::OK,
                axum::http::HeaderMap::from_iter([(
                    axum::http::header::HeaderName::from_static("hx-trigger"),
                    axum::http::HeaderValue::from_static("file-created"),
                )]),
            ).into_response()
        }
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e).into_response(),
    }
}

// ── RENAME a file or directory ────────────────────────────────────────────────
pub async fn rename_file(
    State(state): State<AppState>,
    jar: PrivateCookieJar,
    addr: ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Path(db_id): Path<i64>,
    Form(form): Form<RenameFileForm>,
) -> impl IntoResponse {
    let ip = auth::client_ip(&headers, addr);
    if !can_write_files(&state, &jar, db_id).await {
        return (StatusCode::FORBIDDEN, "Access denied").into_response();
    }
    let docker_id = match db::get_container_id_by_server_id(&state.db, db_id).await.ok().flatten() {
        Some(cid) => cid,
        None => return (StatusCode::NOT_FOUND, "Server not found").into_response(),
    };
    let volume_dir = docker::get_volume_dir(&state.docker, &docker_id).await
        .unwrap_or_else(|_| docker_id.clone());
    let volume_path = docker::volume_dir_to_path(&volume_dir);

    let src = match resolve_path_no_follow(&volume_path, &form.path) {
        Some(p) => p,
        None => return (StatusCode::FORBIDDEN, "Access denied").into_response(),
    };
    if is_volume_root(&volume_path, &src) {
        return (StatusCode::BAD_REQUEST, "Cannot rename root").into_response();
    }
    let new_name = form.new_name.trim();
    if !is_safe_entry_name(new_name) {
        return (StatusCode::BAD_REQUEST, "Invalid name").into_response();
    }
    let dst = match src.parent() {
        Some(parent) => parent.join(new_name),
        None => return (StatusCode::BAD_REQUEST, "Cannot rename root").into_response(),
    };
    let canon_root = volume_path
        .canonicalize()
        .unwrap_or_else(|_| volume_path.clone());
    if !dst.starts_with(&canon_root) {
        return (StatusCode::FORBIDDEN, "Access denied").into_response();
    }
    if tokio::fs::symlink_metadata(&dst).await.is_ok() {
        return (StatusCode::CONFLICT, "Name already exists").into_response();
    }
    let rename_res = match tokio::fs::rename(&src, &dst).await {
        Ok(_) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
            let rel_src = src
                .strip_prefix(&canon_root)
                .map(|p| p.display().to_string())
                .unwrap_or_default();
            let rel_dst = dst
                .strip_prefix(&canon_root)
                .map(|p| p.display().to_string())
                .unwrap_or_default();
            let cmd = format!("mv -- '/mnt/{}' '/mnt/{}'", sh_esc(&rel_src), sh_esc(&rel_dst));
            docker_volume_cmd(&volume_path, &cmd).await
        }
        Err(e) => Err(e.to_string()),
    };
    match rename_res {
        Ok(_) => {
            let actor = auth::session_username(&jar).unwrap_or_default();
            let _ = db::audit_log(&state.db, &actor, "file.rename", &form.path, &format!("#{} -> {}", db_id, new_name), &ip, &auth::user_agent(&headers)).await;
            (
                StatusCode::OK,
                axum::http::HeaderMap::from_iter([(
                    axum::http::header::HeaderName::from_static("hx-trigger"),
                    axum::http::HeaderValue::from_static("file-created"),
                )]),
            ).into_response()
        }
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e).into_response(),
    }
}

// ── COPY a file or directory to a destination directory ──────────────────────
pub async fn copy_file(
    State(state): State<AppState>,
    jar: PrivateCookieJar,
    addr: ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Path(db_id): Path<i64>,
    Form(form): Form<CopyFileForm>,
) -> impl IntoResponse {
    let ip = auth::client_ip(&headers, addr);
    if !can_write_files(&state, &jar, db_id).await {
        return (StatusCode::FORBIDDEN, "Access denied").into_response();
    }
    let docker_id = match db::get_container_id_by_server_id(&state.db, db_id).await.ok().flatten() {
        Some(cid) => cid,
        None => return (StatusCode::NOT_FOUND, "Server not found").into_response(),
    };
    let volume_dir = docker::get_volume_dir(&state.docker, &docker_id).await
        .unwrap_or_else(|_| docker_id.clone());
    let volume_path = docker::volume_dir_to_path(&volume_dir);

    let src = match resolve_path(&volume_path, &form.src) {
        Some(p) => p,
        None => return (StatusCode::FORBIDDEN, "Access denied (src)").into_response(),
    };
    let dst_dir = match resolve_path(&volume_path, &form.dst_dir) {
        Some(p) => p,
        None => return (StatusCode::FORBIDDEN, "Access denied (dst)").into_response(),
    };
    if !src.exists() {
        return (StatusCode::NOT_FOUND, "Source not found").into_response();
    }
    let fname = match src.file_name().and_then(|s| s.to_str()) {
        Some(n) => n.to_string(),
        None => return (StatusCode::BAD_REQUEST, "Bad source name").into_response(),
    };

    // Avoid overwriting: if target exists, append "_copy"
    let mut dst = dst_dir.join(&fname);
    if dst.exists() {
        let stem = src.file_stem().and_then(|s| s.to_str()).unwrap_or(&fname);
        let ext = src.extension().and_then(|s| s.to_str()).map(|e| format!(".{}", e)).unwrap_or_default();
        dst = dst_dir.join(format!("{}_copy{}", stem, ext));
    }
    let canon_root = canon_vol_root(&volume_path);
    if !dst.starts_with(&canon_root) && !dst.starts_with(&volume_path) {
        return (StatusCode::FORBIDDEN, "Access denied (dst path)").into_response();
    }

    let copy_result: Result<(), String> = if src.is_dir() {
        // Always use Docker for directory copy (cp -r)
        let rel_src = strip_vol_prefix(&volume_path, &src);
        let rel_dst = strip_vol_prefix(&volume_path, &dst);
        let cmd = format!("cp -r -- '/mnt/{}' '/mnt/{}'", sh_esc(&rel_src), sh_esc(&rel_dst));
        docker_volume_cmd(&volume_path, &cmd).await
    } else {
        match tokio::fs::copy(&src, &dst).await {
            Ok(_) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                let rel_src = strip_vol_prefix(&volume_path, &src);
                let rel_dst = strip_vol_prefix(&volume_path, &dst);
                let cmd = format!("cp -- '/mnt/{}' '/mnt/{}'", sh_esc(&rel_src), sh_esc(&rel_dst));
                docker_volume_cmd(&volume_path, &cmd).await
            }
            Err(e) => Err(e.to_string()),
        }
    };
    if let Err(e) = copy_result {
        return (StatusCode::INTERNAL_SERVER_ERROR, e).into_response();
    }

    let actor = auth::session_username(&jar).unwrap_or_default();
    let _ = db::audit_log(&state.db, &actor, "file.copy", &form.src, &format!("#{} -> {}", db_id, form.dst_dir), &ip, &auth::user_agent(&headers)).await;

    (
        StatusCode::OK,
        axum::http::HeaderMap::from_iter([(
            axum::http::header::HeaderName::from_static("hx-trigger"),
            axum::http::HeaderValue::from_static("file-created"),
        )]),
    ).into_response()
}

// ── UPLOAD files via multipart form ──────────────────────────────────────────
pub async fn upload_files(
    State(state): State<AppState>,
    jar: PrivateCookieJar,
    addr: ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Path(db_id): Path<i64>,
    Query(query): Query<FileUploadQuery>,
    mut multipart: Multipart,
) -> impl IntoResponse {
    let ip = auth::client_ip(&headers, addr);
    if !can_write_files(&state, &jar, db_id).await {
        return (StatusCode::FORBIDDEN, "Access denied").into_response();
    }
    let docker_id = match db::get_container_id_by_server_id(&state.db, db_id).await.ok().flatten() {
        Some(cid) => cid,
        None => return (StatusCode::NOT_FOUND, "Server not found").into_response(),
    };
    let volume_dir = docker::get_volume_dir(&state.docker, &docker_id).await
        .unwrap_or_else(|_| docker_id.clone());
    let volume_path = docker::volume_dir_to_path(&volume_dir);

    let dest_dir = match resolve_path(&volume_path, &query.path) {
        Some(p) => p,
        None => return (StatusCode::FORBIDDEN, "Access denied").into_response(),
    };
    if let Err(e) = tokio::fs::create_dir_all(&dest_dir).await {
        return (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response();
    }

    let mut saved = 0u32;
    let mut last_err = String::new();

    loop {
        let field_result = multipart.next_field().await;
        let mut field = match field_result {
            Ok(Some(f)) => f,
            Ok(None) => break,
            Err(e) => { last_err = format!("multipart read error: {e}"); break; }
        };

        let filename = field.file_name()
            .map(|s| s.to_string())
            .or_else(|| field.name().map(|s| s.to_string()))
            .unwrap_or_else(|| "upload".to_string());
        if filename.is_empty() { last_err = "empty filename".to_string(); continue; }

        let fname = sanitized_upload_filename(&filename);

        // Stream to an isolated per-request temp file (prevents cross-tenant filename collisions).
        let tmp_path = std::env::temp_dir().join(format!(
            "yxupload_s{}_{}_{}",
            db_id,
            random_upload_token(),
            fname
        ));
        let mut f = match tokio::fs::File::create(&tmp_path).await {
            Ok(f) => f,
            Err(e) => { last_err = format!("tmp create failed: {e}"); continue; }
        };

        // Stream chunks to temp file
        let mut stream_ok = true;
        loop {
            match field.chunk().await {
                Ok(Some(chunk)) => {
                    use tokio::io::AsyncWriteExt;
                    if let Err(e) = f.write_all(&chunk).await {
                        last_err = format!("write error for {fname}: {e}");
                        stream_ok = false;
                        break;
                    }
                }
                Ok(None) => {
                    use tokio::io::AsyncWriteExt;
                    let _ = f.flush().await;
                    break;
                }
                Err(e) => {
                    last_err = format!("chunk read error for {fname}: {e}");
                    stream_ok = false;
                    break;
                }
            }
        }
        if !stream_ok {
            let _ = tokio::fs::remove_file(&tmp_path).await;
            continue;
        }
        drop(f); // close the file before moving

        let installed = match install_uploaded_file(&volume_path, &dest_dir, &fname, &tmp_path).await {
            Ok(()) => true,
            Err(e) => {
                last_err = e;
                false
            }
        };
        if installed { saved += 1; }
    }

    if saved == 0 {
        let msg = if last_err.is_empty() {
            "No files received (no multipart fields found)".to_string()
        } else {
            format!("Upload failed: {last_err}")
        };
        return (StatusCode::BAD_REQUEST, msg).into_response();
    }

    let actor = auth::session_username(&jar).unwrap_or_default();
    let _ = db::audit_log(&state.db, &actor, "file.upload", &query.path, &format!("#{} count={}", db_id, saved), &ip, &auth::user_agent(&headers)).await;

    (
        StatusCode::OK,
        axum::http::HeaderMap::from_iter([(
            axum::http::header::HeaderName::from_static("hx-trigger"),
            axum::http::HeaderValue::from_static("file-created"),
        )]),
    ).into_response()
}

pub async fn upload_file_chunk(
    State(state): State<AppState>,
    jar: PrivateCookieJar,
    addr: ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Path(db_id): Path<i64>,
    Query(query): Query<FileChunkUploadQuery>,
    body: Bytes,
) -> impl IntoResponse {
    let ip = auth::client_ip(&headers, addr);
    if !can_write_files(&state, &jar, db_id).await {
        return (StatusCode::FORBIDDEN, "Access denied").into_response();
    }
    if query.total_chunks == 0 || query.total_chunks > 10_000 {
        return (StatusCode::BAD_REQUEST, "total_chunks must be between 1 and 10000").into_response();
    }
    if query.chunk_index >= query.total_chunks {
        return (StatusCode::BAD_REQUEST, "chunk_index out of range").into_response();
    }

    let user_id = match auth::session_user_id(&state, &jar).await {
        Some(uid) => uid,
        None => return (StatusCode::UNAUTHORIZED, "Not authenticated").into_response(),
    };
    let docker_id = match db::get_container_id_by_server_id(&state.db, db_id).await.ok().flatten() {
        Some(cid) => cid,
        None => return (StatusCode::NOT_FOUND, "Server not found").into_response(),
    };
    let volume_dir = docker::get_volume_dir(&state.docker, &docker_id).await
        .unwrap_or_else(|_| docker_id.clone());
    let volume_path = docker::volume_dir_to_path(&volume_dir);

    let dest_dir = match resolve_path(&volume_path, &query.path) {
        Some(p) => p,
        None => return (StatusCode::FORBIDDEN, "Access denied").into_response(),
    };
    if let Err(e) = tokio::fs::create_dir_all(&dest_dir).await {
        return (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response();
    }

    let fname = sanitized_upload_filename(&query.filename);
    let parts_dir = chunk_upload_dir(db_id, user_id, &query.upload_id, &fname);
    if let Err(e) = tokio::fs::create_dir_all(&parts_dir).await {
        return (StatusCode::INTERNAL_SERVER_ERROR, format!("tmp dir create failed: {e}")).into_response();
    }
    let part_path = chunk_part_path(db_id, user_id, &query.upload_id, &fname, query.chunk_index);

    let mut open = tokio::fs::OpenOptions::new();
    open.create(true).write(true).truncate(true);
    let mut f = match open.open(&part_path).await {
        Ok(f) => f,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, format!("tmp create failed: {e}")).into_response(),
    };

    use tokio::io::AsyncWriteExt;
    if let Err(e) = f.write_all(&body).await {
        let _ = tokio::fs::remove_file(&part_path).await;
        return (StatusCode::INTERNAL_SERVER_ERROR, format!("write error for {fname}: {e}")).into_response();
    }
    let _ = f.flush().await;
    let _ = f.sync_data().await;
    let _ = (jar, ip, dest_dir, volume_path, headers, db_id); // keep signature vars intentionally used by sibling finalize endpoint
    StatusCode::NO_CONTENT.into_response()
}

pub async fn finalize_file_upload(
    State(state): State<AppState>,
    jar: PrivateCookieJar,
    addr: ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Path(db_id): Path<i64>,
    Query(query): Query<FileChunkCompleteQuery>,
) -> impl IntoResponse {
    let ip = auth::client_ip(&headers, addr);
    if !can_write_files(&state, &jar, db_id).await {
        return (StatusCode::FORBIDDEN, "Access denied").into_response();
    }
    if query.total_chunks == 0 || query.total_chunks > 10_000 {
        return (StatusCode::BAD_REQUEST, "total_chunks must be between 1 and 10000").into_response();
    }

    let user_id = match auth::session_user_id(&state, &jar).await {
        Some(uid) => uid,
        None => return (StatusCode::UNAUTHORIZED, "Not authenticated").into_response(),
    };
    let docker_id = match db::get_container_id_by_server_id(&state.db, db_id).await.ok().flatten() {
        Some(cid) => cid,
        None => return (StatusCode::NOT_FOUND, "Server not found").into_response(),
    };
    let volume_dir = docker::get_volume_dir(&state.docker, &docker_id).await
        .unwrap_or_else(|_| docker_id.clone());
    let volume_path = docker::volume_dir_to_path(&volume_dir);

    let dest_dir = match resolve_path(&volume_path, &query.path) {
        Some(p) => p,
        None => return (StatusCode::FORBIDDEN, "Access denied").into_response(),
    };
    if let Err(e) = tokio::fs::create_dir_all(&dest_dir).await {
        return (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response();
    }

    let fname = sanitized_upload_filename(&query.filename);
    let parts_dir = chunk_upload_dir(db_id, user_id, &query.upload_id, &fname);
    let tmp_path = chunk_upload_temp_path(db_id, user_id, &query.upload_id, &fname);

    let mut out = match tokio::fs::File::create(&tmp_path).await {
        Ok(f) => f,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, format!("tmp create failed: {e}")).into_response(),
    };

    use tokio::io::{AsyncWriteExt, AsyncReadExt};
    for idx in 0..query.total_chunks {
        let part_path = chunk_part_path(db_id, user_id, &query.upload_id, &fname, idx);
        if !part_path.exists() {
            let _ = tokio::fs::remove_file(&tmp_path).await;
            return (StatusCode::BAD_REQUEST, format!("missing chunk {}", idx + 1)).into_response();
        }

        let mut part = match tokio::fs::File::open(&part_path).await {
            Ok(f) => f,
            Err(e) => {
                let _ = tokio::fs::remove_file(&tmp_path).await;
                return (StatusCode::INTERNAL_SERVER_ERROR, format!("chunk open failed: {e}")).into_response();
            }
        };
        let mut buf = vec![0u8; 1024 * 1024];
        loop {
            match part.read(&mut buf).await {
                Ok(0) => break,
                Ok(n) => {
                    if let Err(e) = out.write_all(&buf[..n]).await {
                        let _ = tokio::fs::remove_file(&tmp_path).await;
                        return (StatusCode::INTERNAL_SERVER_ERROR, format!("merge failed: {e}")).into_response();
                    }
                }
                Err(e) => {
                    let _ = tokio::fs::remove_file(&tmp_path).await;
                    return (StatusCode::INTERNAL_SERVER_ERROR, format!("chunk read failed: {e}")).into_response();
                }
            }
        }
    }
    let _ = out.flush().await;
    drop(out);

    match install_uploaded_file(&volume_path, &dest_dir, &fname, &tmp_path).await {
        Ok(()) => {
            let _ = tokio::fs::remove_dir_all(&parts_dir).await;
            let actor = auth::session_username(&jar).unwrap_or_default();
            let _ = db::audit_log(
                &state.db,
                &actor,
                "file.upload",
                &query.path,
                &format!("#{} file={} chunked complete", db_id, fname),
                &ip,
                &auth::user_agent(&headers),
            ).await;
            (
                StatusCode::OK,
                axum::http::HeaderMap::from_iter([(
                    axum::http::header::HeaderName::from_static("hx-trigger"),
                    axum::http::HeaderValue::from_static("file-created"),
                )]),
            ).into_response()
        }
        Err(e) => {
            let _ = tokio::fs::remove_file(&tmp_path).await;
            (StatusCode::INTERNAL_SERVER_ERROR, format!("Upload failed: {e}")).into_response()
        }
    }
}

// ── EXTRACT an archive file ──────────────────────────────────────────────────
pub async fn extract_archive(
    State(state): State<AppState>,
    jar: PrivateCookieJar,
    addr: ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Path(db_id): Path<i64>,
    Form(form): Form<ExtractForm>,
) -> impl IntoResponse {
    let ip = auth::client_ip(&headers, addr);
    if !can_write_files(&state, &jar, db_id).await {
        return (StatusCode::FORBIDDEN, "Access denied").into_response();
    }
    let docker_id = match db::get_container_id_by_server_id(&state.db, db_id).await.ok().flatten() {
        Some(cid) => cid,
        None => return (StatusCode::NOT_FOUND, "Server not found").into_response(),
    };
    let volume_dir = docker::get_volume_dir(&state.docker, &docker_id).await
        .unwrap_or_else(|_| docker_id.clone());
    let volume_path = docker::volume_dir_to_path(&volume_dir);

    let archive_path = match resolve_path(&volume_path, &form.path) {
        Some(p) => p,
        None => return (StatusCode::FORBIDDEN, "Access denied").into_response(),
    };
    if !archive_path.exists() {
        return (StatusCode::NOT_FOUND, "Archive not found").into_response();
    }

    let arch_name = match archive_path.file_name().and_then(|s| s.to_str()) {
        Some(n) => n.to_string(),
        None => return (StatusCode::BAD_REQUEST, "Invalid path").into_response(),
    };
    let arch_dir = match archive_path.parent() {
        Some(p) => p.to_path_buf(),
        None => return (StatusCode::BAD_REQUEST, "Invalid path").into_response(),
    };
    let rel_dir = strip_vol_prefix(&volume_path, &arch_dir);
    let archive_mount_path = if rel_dir.is_empty() {
        format!("/mnt/{}", arch_name)
    } else {
        format!("/mnt/{}/{}", rel_dir, arch_name)
    };
    let destination = if form.destination == "here" { "here" } else { "folder" };
    let work_dir = if rel_dir.is_empty() {
        "/mnt".to_string()
    } else {
        format!("/mnt/{}", rel_dir)
    };
    let owner_spec = owner_uid_gid(&archive_path)
        .or_else(|| owner_uid_gid(&arch_dir))
        .or_else(|| owner_uid_gid(&volume_path))
        .map(|(uid, gid)| format!("{}:{}", uid, gid));
    let (prefix_cmd, target_dir, extracted_name, post_cmd) = if destination == "here" {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let tmp_extract_dir = format!("{}/.yxextract_tmp_{}", work_dir, stamp);
        let chown_each_cmd = owner_spec
            .as_ref()
            .map(|spec| format!(" chown -R {} \"$dst/$base\" || true;", spec))
            .unwrap_or_default();
        let finalize_cmd = format!(
            " && dst='{dst}' \
&& src_dir='{tmp}' \
&& entries=$(find \"$src_dir\" -mindepth 1 -maxdepth 1 | wc -l) \
&& if [ \"$entries\" -eq 1 ]; then only=$(find \"$src_dir\" -mindepth 1 -maxdepth 1); if [ -d \"$only\" ]; then src_dir=\"$only\"; fi; fi \
&& for f in \"$src_dir\"/* \"$src_dir\"/.[!.]* \"$src_dir\"/..?*; do [ -e \"$f\" ] || continue; base=$(basename \"$f\"); mv \"$f\" \"$dst/$base\";{chown_each} done \
&& rm -rf '{tmp}'",
            dst = sh_esc(&work_dir),
            tmp = sh_esc(&tmp_extract_dir),
            chown_each = chown_each_cmd,
        );
        (
            format!(
                "rm -rf '{}' && mkdir -p '{}' && ",
                sh_esc(&tmp_extract_dir),
                sh_esc(&tmp_extract_dir)
            ),
            tmp_extract_dir,
            String::new(),
            finalize_cmd,
        )
    } else {
        let target_name = archive_extract_dir_name(&arch_name);
        if target_name.trim().is_empty() {
            return (StatusCode::BAD_REQUEST, "Invalid archive name").into_response();
        }
        let target_mount_path = if rel_dir.is_empty() {
            format!("/mnt/{}", target_name)
        } else {
            format!("/mnt/{}/{}", rel_dir, target_name)
        };
        let ownership_cmd = owner_spec
            .as_ref()
            .map(|spec| format!(" && (chown -R {} '{}' || true)", spec, sh_esc(&target_mount_path)))
            .unwrap_or_default();
        (
            format!("mkdir -p '{}' && ", sh_esc(&target_mount_path)),
            target_mount_path,
            target_name,
            ownership_cmd,
        )
    };
    let archive_arg = format!("'{}'", sh_esc(&archive_mount_path));
    let target_arg = format!("'{}'", sh_esc(&target_dir));

    let name_lower = arch_name.to_lowercase();
    let sh_cmd = if name_lower.ends_with(".tar.gz") || name_lower.ends_with(".tgz") {
        format!("{}tar xzf {} -C {}{}", prefix_cmd, archive_arg, target_arg, post_cmd)
    } else if name_lower.ends_with(".tar.bz2") || name_lower.ends_with(".tbz2") {
        format!("{}tar xjf {} -C {}{}", prefix_cmd, archive_arg, target_arg, post_cmd)
    } else if name_lower.ends_with(".tar.xz") || name_lower.ends_with(".txz") {
        format!("{}tar xJf {} -C {}{}", prefix_cmd, archive_arg, target_arg, post_cmd)
    } else if name_lower.ends_with(".tar") {
        format!("{}tar xf {} -C {}{}", prefix_cmd, archive_arg, target_arg, post_cmd)
    } else if name_lower.ends_with(".zip") || name_lower.ends_with(".jar") {
        format!("{}unzip -o {} -d {}{}", prefix_cmd, archive_arg, target_arg, post_cmd)
    } else if name_lower.ends_with(".rar") {
        format!(
            "{}apk add --no-cache unrar >/dev/null 2>&1 && unrar x -o+ {} '{}/'{}",
            prefix_cmd,
            archive_arg,
            sh_esc(&target_dir),
            post_cmd
        )
    } else if name_lower.ends_with(".7z") {
        format!(
            "{}apk add --no-cache p7zip >/dev/null 2>&1 && 7z x -aoa -o{} {}{}",
            prefix_cmd,
            target_arg,
            archive_arg,
            post_cmd
        )
    } else if name_lower.ends_with(".gz") {
        let output_path = if destination == "here" {
            format!("{}/{}", target_dir, archive_extract_dir_name(&arch_name))
        } else {
            format!("{}/{}", target_dir, extracted_name)
        };
        format!(
            "{}gunzip -c {} > '{}'{}",
            prefix_cmd,
            archive_arg,
            sh_esc(&output_path),
            post_cmd
        )
    } else if name_lower.ends_with(".bz2") {
        let output_path = if destination == "here" {
            format!("{}/{}", target_dir, archive_extract_dir_name(&arch_name))
        } else {
            format!("{}/{}", target_dir, extracted_name)
        };
        format!(
            "{}bunzip2 -c {} > '{}'{}",
            prefix_cmd,
            archive_arg,
            sh_esc(&output_path),
            post_cmd
        )
    } else if name_lower.ends_with(".xz") {
        let output_path = if destination == "here" {
            format!("{}/{}", target_dir, archive_extract_dir_name(&arch_name))
        } else {
            format!("{}/{}", target_dir, extracted_name)
        };
        format!(
            "{}unxz -c {} > '{}'{}",
            prefix_cmd,
            archive_arg,
            sh_esc(&output_path),
            post_cmd
        )
    } else {
        return (StatusCode::BAD_REQUEST, "Unsupported archive format").into_response();
    };

    match docker_volume_cmd(&volume_path, &sh_cmd).await {
        Ok(_) => {
            let actor = auth::session_username(&jar).unwrap_or_default();
            let _ = db::audit_log(&state.db, &actor, "file.extract", &form.path, &format!("#{}", db_id), &ip, &auth::user_agent(&headers)).await;
            (
                StatusCode::OK,
                axum::http::HeaderMap::from_iter([(
                    axum::http::header::HeaderName::from_static("hx-trigger"),
                    axum::http::HeaderValue::from_static("file-created"),
                )]),
            ).into_response()
        }
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, format!("Extract failed: {e}")).into_response(),
    }
}

// ── CREATE a tar.gz archive from selected items ───────────────────────────────
pub async fn create_archive(
    State(state): State<AppState>,
    jar: PrivateCookieJar,
    addr: ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Path(db_id): Path<i64>,
    Form(form): Form<ArchiveForm>,
) -> impl IntoResponse {
    let ip = auth::client_ip(&headers, addr);
    if !can_write_files(&state, &jar, db_id).await {
        return (StatusCode::FORBIDDEN, "Access denied").into_response();
    }
    let docker_id = match db::get_container_id_by_server_id(&state.db, db_id).await.ok().flatten() {
        Some(cid) => cid,
        None => return (StatusCode::NOT_FOUND, "Server not found").into_response(),
    };
    let volume_dir = docker::get_volume_dir(&state.docker, &docker_id).await
        .unwrap_or_else(|_| docker_id.clone());
    let volume_path = docker::volume_dir_to_path(&volume_dir);

    let base_dir = match resolve_path(&volume_path, &form.dir) {
        Some(p) => p,
        None => return (StatusCode::FORBIDDEN, "Access denied").into_response(),
    };

    // Sanitize archive name
    let raw_name = form.name.trim();
    if !is_safe_entry_name(raw_name) || raw_name.starts_with('.') || raw_name.starts_with('-') {
        return (StatusCode::BAD_REQUEST, "Invalid archive name").into_response();
    }
    let archive_name = if raw_name.ends_with(".tar.gz") {
        raw_name.to_string()
    } else {
        format!("{}.tar.gz", raw_name)
    };

    // Parse + validate paths (newline-separated full volume paths)
    let names: Vec<String> = form.paths
        .lines()
        .filter_map(|line| {
            let line = line.trim();
            if line.is_empty() { return None; }
            let item = resolve_path(&volume_path, line)?;
            if item.parent()? != base_dir { return None; }
            let name = item.file_name()?.to_str()?.to_string();
            if !is_safe_entry_name(&name) { return None; }
            Some(name)
        })
        .collect();

    if names.is_empty() {
        return (StatusCode::BAD_REQUEST, "No valid items selected").into_response();
    }

    let canon_root = volume_path.canonicalize().unwrap_or_else(|_| volume_path.clone());
    let rel_dir = base_dir
        .strip_prefix(&canon_root)
        .or_else(|_| base_dir.strip_prefix(&volume_path))
        .map(|p| p.display().to_string())
        .unwrap_or_default();
    let cd_part = if rel_dir.is_empty() {
        "cd /mnt".to_string()
    } else {
        format!("cd -- '/mnt/{}'", sh_esc(&rel_dir))
    };
    let targets: String = names.iter()
        .map(|n| format!("'./{}'", sh_esc(n)))
        .collect::<Vec<_>>()
        .join(" ");
    let sh_cmd = format!("{} && tar czf './{}' -- {}", cd_part, sh_esc(&archive_name), targets);

    match docker_volume_cmd(&volume_path, &sh_cmd).await {
        Ok(_) => {
            let actor = auth::session_username(&jar).unwrap_or_default();
            let _ = db::audit_log(&state.db, &actor, "file.archive", &archive_name, &format!("#{} items={}", db_id, names.len()), &ip, &auth::user_agent(&headers)).await;
            (
                StatusCode::OK,
                axum::http::HeaderMap::from_iter([(
                    axum::http::header::HeaderName::from_static("hx-trigger"),
                    axum::http::HeaderValue::from_static("file-created"),
                )]),
            ).into_response()
        }
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, format!("Archive failed: {e}")).into_response(),
    }
}

// ── BULK DELETE multiple paths ────────────────────────────────────────────────
pub async fn bulk_delete(
    State(state): State<AppState>,
    jar: PrivateCookieJar,
    addr: ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Path(db_id): Path<i64>,
    Form(form): Form<super::templates::BulkPathsForm>,
) -> impl IntoResponse {
    let ip = auth::client_ip(&headers, addr);
    if !can_write_files(&state, &jar, db_id).await {
        return (StatusCode::FORBIDDEN, "Access denied").into_response();
    }
    let docker_id = match db::get_container_id_by_server_id(&state.db, db_id).await.ok().flatten() {
        Some(cid) => cid,
        None => return (StatusCode::NOT_FOUND, "Server not found").into_response(),
    };
    let volume_dir = docker::get_volume_dir(&state.docker, &docker_id).await
        .unwrap_or_else(|_| docker_id.clone());
    let volume_path = docker::volume_dir_to_path(&volume_dir);

    let mut errors: Vec<String> = Vec::new();
    for line in form.paths.lines() {
        let p = line.trim();
        if p.is_empty() { continue; }
        let target = match resolve_path_no_follow(&volume_path, p) {
            Some(t) => t,
            None => { errors.push(format!("Access denied: {}", p)); continue; }
        };
        if is_volume_root(&volume_path, &target) {
            errors.push("Cannot delete volume root".to_string());
            continue;
        }
        if let Err(e) = remove_confined_entry(&volume_path, &target).await {
            errors.push(format!("{}: {}", p, e));
        }
    }
    if !errors.is_empty() {
        return (StatusCode::INTERNAL_SERVER_ERROR, errors.join("\n")).into_response();
    }
    let count = form.paths.lines().filter(|l| !l.trim().is_empty()).count();
    let actor = auth::session_username(&jar).unwrap_or_default();
    let _ = db::audit_log(&state.db, &actor, "file.bulk_delete", "", &format!("#{} count={}", db_id, count), &ip, &auth::user_agent(&headers)).await;
    (
        StatusCode::OK,
        axum::http::HeaderMap::from_iter([(
            axum::http::header::HeaderName::from_static("hx-trigger"),
            axum::http::HeaderValue::from_static("file-created"),
        )]),
    ).into_response()
}

// ── MOVE a file/directory to another directory ────────────────────────────────
pub async fn move_file(
    State(state): State<AppState>,
    jar: PrivateCookieJar,
    addr: ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Path(db_id): Path<i64>,
    Form(form): Form<super::templates::CopyFileForm>,
) -> impl IntoResponse {
    let ip = auth::client_ip(&headers, addr);
    if !can_write_files(&state, &jar, db_id).await {
        return (StatusCode::FORBIDDEN, "Access denied").into_response();
    }
    let docker_id = match db::get_container_id_by_server_id(&state.db, db_id).await.ok().flatten() {
        Some(cid) => cid,
        None => return (StatusCode::NOT_FOUND, "Server not found").into_response(),
    };
    let volume_dir = docker::get_volume_dir(&state.docker, &docker_id).await
        .unwrap_or_else(|_| docker_id.clone());
    let volume_path = docker::volume_dir_to_path(&volume_dir);

    let src = match resolve_path(&volume_path, &form.src) {
        Some(p) => p,
        None => return (StatusCode::FORBIDDEN, "Access denied (src)").into_response(),
    };
    let dst_dir = match resolve_path(&volume_path, &form.dst_dir) {
        Some(p) => p,
        None => return (StatusCode::FORBIDDEN, "Access denied (dst)").into_response(),
    };
    if !src.exists() {
        return (StatusCode::NOT_FOUND, "Source not found").into_response();
    }
    let fname = match src.file_name().and_then(|s| s.to_str()) {
        Some(n) => n.to_string(),
        None => return (StatusCode::BAD_REQUEST, "Bad source name").into_response(),
    };
    let canon_root = canon_vol_root(&volume_path);
    let dst = dst_dir.join(&fname);
    if !dst.starts_with(&canon_root) && !dst.starts_with(&volume_path) {
        return (StatusCode::FORBIDDEN, "Access denied (dst path)").into_response();
    }
    if dst.exists() {
        return (StatusCode::CONFLICT, "Destination already exists").into_response();
    }
    // Try cheap rename; fall back to Alpine mv for cross-device
    match tokio::fs::rename(&src, &dst).await {
        Ok(_) => {}
        Err(e) => {
            let rel_src = strip_vol_prefix(&volume_path, &src);
            let rel_dst = strip_vol_prefix(&volume_path, &dst);
            let cmd = format!("mv -- '/mnt/{}' '/mnt/{}'", sh_esc(&rel_src), sh_esc(&rel_dst));
            if let Err(e2) = docker_volume_cmd(&volume_path, &cmd).await {
                return (StatusCode::INTERNAL_SERVER_ERROR,
                    format!("Move failed: {} / {}", e, e2)).into_response();
            }
        }
    }
    let actor = auth::session_username(&jar).unwrap_or_default();
    let _ = db::audit_log(&state.db, &actor, "file.move", &form.src, &format!("#{} -> {}", db_id, form.dst_dir), &ip, &auth::user_agent(&headers)).await;
    (
        StatusCode::OK,
        axum::http::HeaderMap::from_iter([(
            axum::http::header::HeaderName::from_static("hx-trigger"),
            axum::http::HeaderValue::from_static("file-created"),
        )]),
    ).into_response()
}

// ── DOWNLOAD a single file (with Range / partial-content support) ─────────────
pub async fn download_file(
    State(state): State<AppState>,
    jar: PrivateCookieJar,
    addr: ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Path(db_id): Path<i64>,
    Query(query): Query<FileContentQuery>,
) -> impl IntoResponse {
    if !can_read_files(&state, &jar, db_id).await {
        return (StatusCode::FORBIDDEN, "Access denied").into_response();
    }
    let docker_id = match db::get_container_id_by_server_id(&state.db, db_id).await.ok().flatten() {
        Some(cid) => cid,
        None => return (StatusCode::NOT_FOUND, "Server not found").into_response(),
    };
    let volume_dir = docker::get_volume_dir(&state.docker, &docker_id).await
        .unwrap_or_else(|_| docker_id.clone());
    let volume_path = docker::volume_dir_to_path(&volume_dir);

    let resolved = match resolve_path(&volume_path, &query.path) {
        Some(p) => p,
        None => return (StatusCode::FORBIDDEN, "Access denied").into_response(),
    };

    let meta = match tokio::fs::metadata(&resolved).await {
        Ok(m) if m.is_file() => m,
        Ok(_) => return (StatusCode::BAD_REQUEST, "Not a file").into_response(),
        Err(_) => return (StatusCode::NOT_FOUND, "File not found").into_response(),
    };

    let file_size = meta.len();
    let raw_filename = resolved.file_name().and_then(|n| n.to_str()).unwrap_or("download");
    let filename: String = raw_filename
        .chars()
        .filter(|c| !matches!(c, '\r' | '\n' | '\0'))
        .collect();
    let filename = if filename.is_empty() { "download".to_string() } else { filename };
    let encoded_name = urlencoding::encode(&filename).into_owned();
    let disposition = format!("attachment; filename=\"{}\"; filename*=UTF-8''{}",
        filename.replace('"', "\\\""), encoded_name);

    let range_val = headers.get(axum::http::header::RANGE)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| parse_byte_range(s, file_size));

    if let Some((start, end)) = range_val {
        let length = end - start + 1;
        let mut file = match tokio::fs::File::open(&resolved).await {
            Ok(f) => f,
            Err(_) => return (StatusCode::INTERNAL_SERVER_ERROR, "Cannot open file").into_response(),
        };
        use tokio::io::{AsyncSeekExt, AsyncReadExt};
        if file.seek(std::io::SeekFrom::Start(start)).await.is_err() {
            return (StatusCode::INTERNAL_SERVER_ERROR, "Seek failed").into_response();
        }
        let stream = ReaderStream::new(file.take(length));
        let body = axum::body::Body::from_stream(stream);
        return axum::response::Response::builder()
            .status(StatusCode::PARTIAL_CONTENT)
            .header("Content-Type", "application/octet-stream")
            .header("Content-Disposition", &disposition)
            .header("Content-Range", format!("bytes {}-{}/{}", start, end, file_size))
            .header("Content-Length", length.to_string())
            .header("Accept-Ranges", "bytes")
            .body(body)
            .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response());
    }

    let file = match tokio::fs::File::open(&resolved).await {
        Ok(f) => f,
        Err(_) => return (StatusCode::INTERNAL_SERVER_ERROR, "Cannot open file").into_response(),
    };
    let stream = ReaderStream::new(file);
    let body = axum::body::Body::from_stream(stream);

    let ip = auth::client_ip(&headers, addr);
    let actor = auth::session_username(&jar).unwrap_or_default();
    let _ = db::audit_log(&state.db, &actor, "file.download", &query.path,
        &format!("#{}", db_id), &ip, &auth::user_agent(&headers)).await;

    axum::response::Response::builder()
        .status(StatusCode::OK)
        .header("Content-Type", "application/octet-stream")
        .header("Content-Disposition", &disposition)
        .header("Content-Length", file_size.to_string())
        .header("Accept-Ranges", "bytes")
        .body(body)
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

fn parse_byte_range(header: &str, file_size: u64) -> Option<(u64, u64)> {
    let s = header.strip_prefix("bytes=")?;
    let mut parts = s.split('-');
    let start: u64 = parts.next()?.trim().parse().ok()?;
    let end_str = parts.next()?.trim();
    let end = if end_str.is_empty() {
        file_size.saturating_sub(1)
    } else {
        end_str.parse::<u64>().ok()?.min(file_size.saturating_sub(1))
    };
    if start > end { return None; }
    Some((start, end))
}

// ── DOWNLOAD multiple files / folders as a streaming tar.gz ──────────────────
pub async fn download_bulk(
    State(state): State<AppState>,
    jar: PrivateCookieJar,
    addr: ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Path(db_id): Path<i64>,
    Form(form): Form<DownloadBulkForm>,
) -> impl IntoResponse {
    if !can_read_files(&state, &jar, db_id).await {
        return (StatusCode::FORBIDDEN, "Access denied").into_response();
    }
    let docker_id = match db::get_container_id_by_server_id(&state.db, db_id).await.ok().flatten() {
        Some(cid) => cid,
        None => return (StatusCode::NOT_FOUND, "Server not found").into_response(),
    };
    let volume_dir = docker::get_volume_dir(&state.docker, &docker_id).await
        .unwrap_or_else(|_| docker_id.clone());
    let volume_path = docker::volume_dir_to_path(&volume_dir);

    let base_dir = match resolve_path(&volume_path, &form.dir) {
        Some(p) => p,
        None => return (StatusCode::FORBIDDEN, "Access denied").into_response(),
    };

    let names: Vec<String> = form.paths
        .lines()
        .filter_map(|line| {
            let line = line.trim();
            if line.is_empty() { return None; }
            let item = resolve_path(&volume_path, line)?;
            if item.parent()? != base_dir { return None; }
            let name = item.file_name()?.to_str()?.to_string();
            if name.is_empty() || name.contains('/') { return None; }
            Some(name)
        })
        .collect();

    if names.is_empty() {
        return (StatusCode::BAD_REQUEST, "No valid items selected").into_response();
    }

    let canon_root = volume_path.canonicalize().unwrap_or_else(|_| volume_path.clone());
    let rel_dir = base_dir
        .strip_prefix(&canon_root)
        .or_else(|_| base_dir.strip_prefix(&volume_path))
        .map(|p| p.display().to_string())
        .unwrap_or_default();
    let cd_part = if rel_dir.is_empty() {
        "cd /mnt".to_string()
    } else {
        format!("cd -- '/mnt/{}'", sh_esc(&rel_dir))
    };
    let targets: String = names.iter()
        .map(|n| format!("'./{}'", sh_esc(n)))
        .collect::<Vec<_>>()
        .join(" ");
    let sh_cmd = format!("{} && tar czf - -- {}", cd_part, targets);

    let mount_arg = format!("{}:/mnt:ro", volume_path.display());
    let mut child = match tokio::process::Command::new(crate::runtime::cli_binary())
        .args(["run", "--rm", "-v", &mount_arg, "alpine", "sh", "-c", &sh_cmd])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
    {
        Ok(c) => c,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, format!("Failed to start: {e}")).into_response(),
    };

    let stdout = match child.stdout.take() {
        Some(s) => s,
        None => return (StatusCode::INTERNAL_SERVER_ERROR, "No stdout").into_response(),
    };

    // Reap child after stream is consumed
    tokio::spawn(async move { let _ = child.wait().await; });

    let stream = ReaderStream::new(stdout);
    let body = axum::body::Body::from_stream(stream);

    let ip = auth::client_ip(&headers, addr);
    let actor = auth::session_username(&jar).unwrap_or_default();
    let _ = db::audit_log(&state.db, &actor, "file.download.bulk", &form.dir,
        &format!("#{} items={}", db_id, names.len()), &ip, &auth::user_agent(&headers)).await;

    axum::response::Response::builder()
        .status(StatusCode::OK)
        .header("Content-Type", "application/gzip")
        .header("Content-Disposition", "attachment; filename=\"download.tar.gz\"")
        .body(body)
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

#[cfg(test)]
mod tests {
    use super::resolve_path;

    fn temp_path(prefix: &str) -> std::path::PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        std::env::temp_dir().join(format!("{}_{}_{}", prefix, std::process::id(), nanos))
    }

    #[test]
    fn resolve_path_blocks_parent_traversal() {
        let root = temp_path("yunexal-files-test");
        let volume = root.join("volume");
        std::fs::create_dir_all(&volume).expect("create test volume");

        let resolved = resolve_path(&volume, "../../etc/passwd");
        assert!(resolved.is_none());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn resolve_path_blocks_symlink_escape() {
        use std::os::unix::fs::symlink;

        let root = temp_path("yunexal-files-test-symlink");
        let volume = root.join("volume");
        let outside = root.join("outside");
        std::fs::create_dir_all(&volume).expect("create volume");
        std::fs::create_dir_all(&outside).expect("create outside dir");

        let link_path = volume.join("escape");
        symlink(&outside, &link_path).expect("create symlink");

        let resolved = resolve_path(&volume, "escape/secret.txt");
        assert!(resolved.is_none());

        let _ = std::fs::remove_dir_all(&root);
    }
}
