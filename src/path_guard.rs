use std::net::IpAddr;
use std::path::{Component, Path, PathBuf};

/// Truncates a string to at most `max_bytes` bytes without ever splitting a UTF-8 codepoint.
pub fn truncate_utf8(s: &str, max_bytes: usize) -> &str {
    if s.len() <= max_bytes {
        return s;
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

/// Constant-time byte slice comparison to prevent timing side channels on API keys / tokens.
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// Escapes a string for safe inclusion as a single POSIX `sh` single-quoted argument.
/// Inside single quotes in POSIX `sh`, backslashes are literal — only `'` needs escaping.
pub fn sh_esc(s: &str) -> String {
    s.replace('\'', "'\\''")
}

/// Sanitizes a backup filename prefix to strict `[A-Za-z0-9_-]`, capped at 64 chars.
pub fn sanitize_backup_prefix(raw: &str) -> String {
    let cleaned: String = raw
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(64)
        .collect();
    if cleaned.is_empty() {
        "backup".to_string()
    } else {
        cleaned
    }
}

/// Validates a single directory/file entry name (no slashes, null bytes, `.` or `..`).
pub fn is_safe_entry_name(name: &str) -> bool {
    let n = name.trim();
    if n.is_empty() || n == "." || n == ".." {
        return false;
    }
    if n.contains('/') || n.contains('\\') || n.contains('\0') {
        return false;
    }
    if n.contains("..") {
        return false;
    }
    true
}

/// Resolves a relative path inside `volume_path`, preventing both `..` traversal AND
/// symlink escapes (including dangling symlinks and multi-level non-existent paths through symlinks).
///
/// - When `allow_dangling_final` is `false` (default for read/write/open/create/mkdir/extract):
///   every symlink along the path — including the final entry — MUST resolve to an existing target
///   strictly inside the canonical `volume_path`. Broken/dangling symlinks are rejected.
/// - When `allow_dangling_final` is `true` (ONLY for non-following operations such as `lstat` or
///   unlinking a symlink itself via `remove_file`):
///   all ancestor directories must resolve inside `volume_path`, while the final entry may be a
///   dangling symlink without following it.
pub fn resolve_confined_path(
    volume_path: &Path,
    rel: &str,
    allow_dangling_final: bool,
) -> Option<PathBuf> {
    if rel.contains('\0') {
        return None;
    }

    let volume_root = match volume_path.canonicalize() {
        Ok(c) => c,
        Err(_) => {
            // If the volume directory does not exist yet, only allow a clean lexical absolute root.
            if !volume_path.is_absolute() {
                return None;
            }
            volume_path.to_path_buf()
        }
    };

    let rel_trimmed = rel.trim_start_matches('/');
    if rel_trimmed.is_empty() {
        return Some(volume_root);
    }

    // Normalize relative components lexically first; reject escaping `..`, root dir, or prefixes.
    let mut normalized_components: Vec<std::ffi::OsString> = Vec::new();
    for component in Path::new(rel_trimmed).components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                normalized_components.pop()?;
            }
            Component::Normal(c) => normalized_components.push(c.to_os_string()),
            Component::RootDir | Component::Prefix(_) => return None,
        }
    }

    if normalized_components.is_empty() {
        return Some(volume_root);
    }

    let total = normalized_components.len();
    let mut current = volume_root.clone();

    for (idx, comp) in normalized_components.into_iter().enumerate() {
        let is_last = idx + 1 == total;
        current.push(&comp);

        match std::fs::symlink_metadata(&current) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    if is_last && allow_dangling_final {
                        // Parent was already verified to be inside `volume_root`; do not follow final symlink.
                        if !current.starts_with(&volume_root) {
                            return None;
                        }
                        return Some(current);
                    }
                    // Follow and verify symlink target stays inside volume_root.
                    // Dangling symlinks fail canonicalize() and are rejected here.
                    let canon = std::fs::canonicalize(&current).ok()?;
                    if !canon.starts_with(&volume_root) {
                        return None;
                    }
                    current = canon;
                } else if !current.starts_with(&volume_root) {
                    return None;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                // This component does not exist yet; every existing ancestor above it has already
                // been verified to live strictly inside `volume_root`. Keep appending the rest
                // of the normalized `Normal` components lexically.
                if !current.starts_with(&volume_root) {
                    return None;
                }
            }
            Err(_) => {
                // Fail closed on unexpected filesystem / permission errors.
                return None;
            }
        }
    }

    if !current.starts_with(&volume_root) {
        return None;
    }

    Some(current)
}

/// Returns true if `ip` is a loopback, private, link-local, CGNAT, multicast, or otherwise
/// non-globally-routable address (used for SSRF defense).
pub fn is_non_global_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let octets = v4.octets();
            let is_cgnat = octets[0] == 100 && (octets[1] & 0b1100_0000) == 64; // 100.64.0.0/10
            let is_benchmark = octets[0] == 198 && (octets[1] == 18 || octets[1] == 19);
            let is_reserved = octets[0] >= 240;
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_broadcast()
                || v4.is_documentation()
                || v4.is_multicast()
                || v4.is_unspecified()
                || octets[0] == 0
                || is_cgnat
                || is_benchmark
                || is_reserved
        }
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_non_global_ip(IpAddr::V4(v4));
            }
            let seg0 = v6.segments()[0];
            let is_unique_local = (seg0 & 0xfe00) == 0xfc00; // fc00::/7
            let is_link_local = (seg0 & 0xffc0) == 0xfe80;   // fe80::/10
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || is_unique_local
                || is_link_local
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(prefix: &str) -> PathBuf {
        use rand::RngExt;
        let rnd: u64 = rand::rng().random();
        let dir = std::env::temp_dir().join(format!("{}_{}_{:x}", prefix, std::process::id(), rnd));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn truncate_utf8_handles_cyrillic_and_emoji() {
        let s = "Привіт, світ! 🚀🔥 Тест обрізання рядка";
        for max in 0..=s.len() + 5 {
            let out = truncate_utf8(s, max);
            assert!(out.len() <= max);
            assert!(s.starts_with(out));
        }
    }

    #[test]
    fn sanitize_backup_prefix_strips_traversal() {
        assert_eq!(sanitize_backup_prefix("../../etc/cron.d/pwn"), "etccrondpwn");
        assert_eq!(sanitize_backup_prefix("/tmp/evil"), "tmpevil");
        assert_eq!(sanitize_backup_prefix("  my-server_01  "), "my-server_01");
        assert_eq!(sanitize_backup_prefix("///..."), "backup");
    }

    #[test]
    fn sh_esc_preserves_backslashes_and_escapes_single_quotes() {
        assert_eq!(sh_esc(r"a\b'c"), r"a\b'\''c");
    }

    #[test]
    fn constant_time_eq_works() {
        assert!(constant_time_eq(b"secret123", b"secret123"));
        assert!(!constant_time_eq(b"secret123", b"secret124"));
        assert!(!constant_time_eq(b"secret", b"secret1"));
    }

    #[test]
    fn resolve_confined_blocks_parent_traversal() {
        let root = temp_dir("yx-guard-parent");
        let vol = root.join("vol");
        std::fs::create_dir_all(&vol).unwrap();
        assert!(resolve_confined_path(&vol, "../../etc/passwd", false).is_none());
        assert!(resolve_confined_path(&vol, "a/b/../../../etc/passwd", false).is_none());
        assert!(resolve_confined_path(&vol, "ok/sub/file.txt", false).is_some());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn resolve_confined_blocks_all_symlink_escapes() {
        use std::os::unix::fs::symlink;

        let root = temp_dir("yx-guard-symlink");
        let vol = root.join("vol");
        let outside = root.join("outside");
        std::fs::create_dir_all(&vol).unwrap();
        std::fs::create_dir_all(&outside).unwrap();

        // 1. Direct symlink to existing outside dir
        symlink(&outside, vol.join("esc")).unwrap();
        assert!(resolve_confined_path(&vol, "esc", false).is_none());
        assert!(resolve_confined_path(&vol, "esc/secret.txt", false).is_none());
        // 2. Multi-level non-existent path through symlink (previously bypassed!)
        assert!(resolve_confined_path(&vol, "esc/newdir/nested/pwn.txt", false).is_none());

        // 3. Dangling symlink to non-existent outside file (previously bypassed!)
        let dangling_target = outside.join("does_not_exist_yet");
        symlink(&dangling_target, vol.join("dangling")).unwrap();
        assert!(resolve_confined_path(&vol, "dangling", false).is_none());
        // Allowed ONLY when explicitly non-following (e.g. unlinking the symlink itself)
        assert!(resolve_confined_path(&vol, "dangling", true).is_some());

        // 4. Valid internal symlink pointing inside volume is still allowed
        std::fs::create_dir_all(vol.join("real")).unwrap();
        symlink(vol.join("real"), vol.join("internal_link")).unwrap();
        let resolved = resolve_confined_path(&vol, "internal_link/cfg.yml", false);
        assert!(resolved.is_some());
        assert!(resolved.unwrap().starts_with(vol.canonicalize().unwrap()));

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn non_global_ip_blocks_private_and_metadata() {
        assert!(is_non_global_ip("127.0.0.1".parse().unwrap()));
        assert!(is_non_global_ip("10.0.0.1".parse().unwrap()));
        assert!(is_non_global_ip("192.168.1.1".parse().unwrap()));
        assert!(is_non_global_ip("169.254.169.254".parse().unwrap()));
        assert!(is_non_global_ip("100.64.0.1".parse().unwrap()));
        assert!(is_non_global_ip("::1".parse().unwrap()));
        assert!(is_non_global_ip("fc00::1".parse().unwrap()));
        assert!(is_non_global_ip("::ffff:127.0.0.1".parse().unwrap()));
        assert!(!is_non_global_ip("8.8.8.8".parse().unwrap()));
        assert!(!is_non_global_ip("1.1.1.1".parse().unwrap()));
    }
}
