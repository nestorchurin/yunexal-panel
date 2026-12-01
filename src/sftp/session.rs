use std::collections::HashMap;
use std::path::{Path, PathBuf};

use russh_sftp::protocol::{
    Attrs, Data, File, FileAttributes, Handle, Name, OpenFlags, Status, StatusCode, Version,
};
use tokio::fs;
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};

use crate::path_guard::resolve_confined_path;

/// Maximum bytes allocated per SFTP READ request (prevents 4 GiB client OOM DoS).
const MAX_SFTP_READ_LEN: usize = 256 * 1024;
/// Maximum open file/directory handles per SFTP session.
const MAX_OPEN_HANDLES: usize = 256;

pub struct SftpSession {
    root: PathBuf,
    can_write: bool,
    open_files: HashMap<String, fs::File>,
    open_dirs: HashMap<String, Vec<fs::DirEntry>>,
    next_handle: u64,
}

impl SftpSession {
    pub fn new(root: PathBuf, can_write: bool) -> Self {
        let canonical_root = root.canonicalize().unwrap_or(root);
        Self {
            root: canonical_root,
            can_write,
            open_files: HashMap::new(),
            open_dirs: HashMap::new(),
            next_handle: 0,
        }
    }

    fn alloc_handle(&mut self) -> Result<String, StatusCode> {
        if self.open_files.len() + self.open_dirs.len() >= MAX_OPEN_HANDLES {
            return Err(StatusCode::Failure);
        }
        self.next_handle += 1;
        Ok(self.next_handle.to_string())
    }

    /// Resolve a client-supplied path safely within the SFTP root (symlink-escape safe).
    fn resolve(&self, path: &str) -> Result<PathBuf, StatusCode> {
        resolve_confined_path(&self.root, path, false).ok_or(StatusCode::PermissionDenied)
    }

    /// Resolve without following the final symlink component (ONLY for lstat / unlinking).
    fn resolve_no_follow(&self, path: &str) -> Result<PathBuf, StatusCode> {
        resolve_confined_path(&self.root, path, true).ok_or(StatusCode::PermissionDenied)
    }

    fn require_write(&self) -> Result<(), StatusCode> {
        if self.can_write {
            Ok(())
        } else {
            Err(StatusCode::PermissionDenied)
        }
    }

    fn is_root(&self, path: &Path) -> bool {
        path == self.root
    }

    fn strip_root(&self, path: &Path) -> String {
        path.strip_prefix(&self.root)
            .map(|p| {
                let s = p.display().to_string();
                if s.is_empty() {
                    "/".to_string()
                } else {
                    format!("/{}", s)
                }
            })
            .unwrap_or_else(|_| "/".to_string())
    }
}

fn ok_status(id: u32) -> Status {
    Status {
        id,
        status_code: StatusCode::Ok,
        error_message: "Ok".to_string(),
        language_tag: "en-US".to_string(),
    }
}

fn io_to_sftp(e: &std::io::Error) -> StatusCode {
    match e.kind() {
        std::io::ErrorKind::NotFound => StatusCode::NoSuchFile,
        std::io::ErrorKind::PermissionDenied => StatusCode::PermissionDenied,
        _ => StatusCode::Failure,
    }
}

impl russh_sftp::server::Handler for SftpSession {
    type Error = StatusCode;

    fn unimplemented(&self) -> Self::Error {
        StatusCode::OpUnsupported
    }

    async fn init(
        &mut self,
        _version: u32,
        _extensions: HashMap<String, String>,
    ) -> Result<Version, Self::Error> {
        Ok(Version::new())
    }

    async fn realpath(&mut self, id: u32, path: String) -> Result<Name, Self::Error> {
        let resolved = self.resolve(&path)?;
        let display = self.strip_root(&resolved);
        Ok(Name {
            id,
            files: vec![File::dummy(&display)],
        })
    }

    async fn stat(&mut self, id: u32, path: String) -> Result<Attrs, Self::Error> {
        let resolved = self.resolve(&path)?;
        let meta = fs::metadata(&resolved).await.map_err(|e| io_to_sftp(&e))?;
        Ok(Attrs { id, attrs: FileAttributes::from(&meta) })
    }

    async fn lstat(&mut self, id: u32, path: String) -> Result<Attrs, Self::Error> {
        let resolved = self.resolve_no_follow(&path)?;
        let meta = fs::symlink_metadata(&resolved).await.map_err(|e| io_to_sftp(&e))?;
        Ok(Attrs { id, attrs: FileAttributes::from(&meta) })
    }

    async fn fstat(&mut self, id: u32, handle: String) -> Result<Attrs, Self::Error> {
        let file = self.open_files.get(&handle).ok_or(StatusCode::Failure)?;
        let meta = file.metadata().await.map_err(|e| io_to_sftp(&e))?;
        Ok(Attrs { id, attrs: FileAttributes::from(&meta) })
    }

    async fn opendir(&mut self, id: u32, path: String) -> Result<Handle, Self::Error> {
        let resolved = self.resolve(&path)?;
        let mut read_dir = fs::read_dir(&resolved).await.map_err(|e| io_to_sftp(&e))?;
        let mut entries = Vec::new();
        while let Ok(Some(entry)) = read_dir.next_entry().await {
            entries.push(entry);
        }
        let handle = self.alloc_handle()?;
        self.open_dirs.insert(handle.clone(), entries);
        Ok(Handle { id, handle })
    }

    async fn readdir(&mut self, id: u32, handle: String) -> Result<Name, Self::Error> {
        let entries = self.open_dirs.get_mut(&handle).ok_or(StatusCode::Failure)?;
        if entries.is_empty() {
            return Err(StatusCode::Eof);
        }

        let batch: Vec<fs::DirEntry> = entries.drain(..entries.len().min(64)).collect();
        let mut files = Vec::with_capacity(batch.len());
        for entry in batch {
            let name = entry.file_name().to_string_lossy().to_string();
            // Use symlink_metadata so we do not leak metadata of external symlink targets.
            let attrs = match fs::symlink_metadata(entry.path()).await {
                Ok(m) => FileAttributes::from(&m),
                Err(_) => FileAttributes::default(),
            };
            files.push(File::new(&name, attrs));
        }

        Ok(Name { id, files })
    }

    async fn close(&mut self, id: u32, handle: String) -> Result<Status, Self::Error> {
        self.open_files.remove(&handle);
        self.open_dirs.remove(&handle);
        Ok(ok_status(id))
    }

    async fn open(
        &mut self,
        id: u32,
        filename: String,
        pflags: OpenFlags,
        _attrs: FileAttributes,
    ) -> Result<Handle, Self::Error> {
        let wants_write = pflags.intersects(
            OpenFlags::WRITE | OpenFlags::CREATE | OpenFlags::TRUNCATE | OpenFlags::APPEND,
        );
        if wants_write {
            self.require_write()?;
        }

        let resolved = self.resolve(&filename)?;
        if self.is_root(&resolved) {
            return Err(StatusCode::PermissionDenied);
        }
        let std_opts: std::fs::OpenOptions = pflags.into();
        let file = tokio::fs::OpenOptions::from(std_opts)
            .open(&resolved)
            .await
            .map_err(|e| io_to_sftp(&e))?;
        let handle = self.alloc_handle()?;
        self.open_files.insert(handle.clone(), file);
        Ok(Handle { id, handle })
    }

    async fn read(
        &mut self,
        id: u32,
        handle: String,
        offset: u64,
        len: u32,
    ) -> Result<Data, Self::Error> {
        let file = self.open_files.get_mut(&handle).ok_or(StatusCode::Failure)?;
        file.seek(std::io::SeekFrom::Start(offset))
            .await
            .map_err(|e| io_to_sftp(&e))?;
        let capped = (len as usize).min(MAX_SFTP_READ_LEN);
        let mut buf = vec![0u8; capped];
        let n = file.read(&mut buf).await.map_err(|e| io_to_sftp(&e))?;
        if n == 0 {
            return Err(StatusCode::Eof);
        }
        buf.truncate(n);
        Ok(Data { id, data: buf })
    }

    async fn write(
        &mut self,
        id: u32,
        handle: String,
        offset: u64,
        data: Vec<u8>,
    ) -> Result<Status, Self::Error> {
        self.require_write()?;
        let file = self.open_files.get_mut(&handle).ok_or(StatusCode::Failure)?;
        file.seek(std::io::SeekFrom::Start(offset))
            .await
            .map_err(|e| io_to_sftp(&e))?;
        file.write_all(&data).await.map_err(|e| io_to_sftp(&e))?;
        Ok(ok_status(id))
    }

    async fn remove(&mut self, id: u32, filename: String) -> Result<Status, Self::Error> {
        self.require_write()?;
        let resolved = self.resolve_no_follow(&filename)?;
        if self.is_root(&resolved) {
            return Err(StatusCode::PermissionDenied);
        }
        fs::remove_file(&resolved).await.map_err(|e| io_to_sftp(&e))?;
        Ok(ok_status(id))
    }

    async fn rename(
        &mut self,
        id: u32,
        oldpath: String,
        newpath: String,
    ) -> Result<Status, Self::Error> {
        self.require_write()?;
        let old = self.resolve_no_follow(&oldpath)?;
        let new = self.resolve(&newpath)?;
        if self.is_root(&old) || self.is_root(&new) {
            return Err(StatusCode::PermissionDenied);
        }
        fs::rename(&old, &new).await.map_err(|e| io_to_sftp(&e))?;
        Ok(ok_status(id))
    }

    async fn mkdir(
        &mut self,
        id: u32,
        path: String,
        _attrs: FileAttributes,
    ) -> Result<Status, Self::Error> {
        self.require_write()?;
        let resolved = self.resolve(&path)?;
        if self.is_root(&resolved) {
            return Err(StatusCode::PermissionDenied);
        }
        fs::create_dir(&resolved).await.map_err(|e| io_to_sftp(&e))?;
        Ok(ok_status(id))
    }

    async fn rmdir(&mut self, id: u32, path: String) -> Result<Status, Self::Error> {
        self.require_write()?;
        let resolved = self.resolve_no_follow(&path)?;
        if self.is_root(&resolved) {
            return Err(StatusCode::PermissionDenied);
        }
        let meta = fs::symlink_metadata(&resolved)
            .await
            .map_err(|e| io_to_sftp(&e))?;
        if meta.file_type().is_symlink() {
            // Never recursively delete through a symlink; just reject or unlink.
            return Err(StatusCode::PermissionDenied);
        }
        fs::remove_dir_all(&resolved)
            .await
            .map_err(|e| io_to_sftp(&e))?;
        Ok(ok_status(id))
    }

    async fn setstat(
        &mut self,
        id: u32,
        path: String,
        _attrs: FileAttributes,
    ) -> Result<Status, Self::Error> {
        self.require_write()?;
        let _ = self.resolve(&path)?;
        Ok(ok_status(id))
    }

    async fn fsetstat(
        &mut self,
        id: u32,
        handle: String,
        _attrs: FileAttributes,
    ) -> Result<Status, Self::Error> {
        self.require_write()?;
        if !self.open_files.contains_key(&handle) {
            return Err(StatusCode::Failure);
        }
        Ok(ok_status(id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn sftp_resolve_blocks_symlink_escape_and_root_delete() {
        use std::os::unix::fs::symlink;
        use rand::RngExt;

        let rnd: u64 = rand::rng().random();
        let base = std::env::temp_dir().join(format!("yx-sftp-test-{:x}", rnd));
        let vol = base.join("vol");
        let outside = base.join("outside");
        std::fs::create_dir_all(&vol).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("secret.txt"), "topsecret").unwrap();
        symlink(&outside, vol.join("escape")).unwrap();

        let sess = SftpSession::new(vol.clone(), true);
        assert!(sess.resolve("/escape/secret.txt").is_err());
        assert!(sess.resolve("/escape/newdir/file.txt").is_err());
        assert!(sess.resolve("/../../etc/passwd").is_err());

        let root_resolved = sess.resolve("/").unwrap();
        assert!(sess.is_root(&root_resolved));

        let ro_sess = SftpSession::new(vol, false);
        assert!(ro_sess.require_write().is_err());

        let _ = std::fs::remove_dir_all(&base);
    }
}
