use fs2::FileExt;
use std::{
    fs::{self, DirBuilder, File, OpenOptions},
    io::{self, ErrorKind},
    os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
};
use tokio::net::UnixListener;

pub type Stream = tokio::net::UnixStream;

fn private_dir(dir: &Path, uid: u32) -> io::Result<()> {
    match DirBuilder::new().mode(0o700).create(dir) {
        Err(e) if e.kind() != ErrorKind::AlreadyExists => return Err(e),
        _ => {}
    }
    let meta = fs::symlink_metadata(dir)?;
    if !meta.is_dir() || meta.uid() != uid || meta.mode() & 0o077 != 0 {
        return Err(ErrorKind::PermissionDenied.into());
    }
    Ok(())
}

fn endpoint() -> io::Result<PathBuf> {
    // Use the same short path for GUI, CLI and systemd sessions.
    let uid = unsafe { libc::geteuid() };
    let mut dir = PathBuf::from(format!("/tmp/szu-net-v2-{uid}"));
    if cfg!(test) {
        dir.set_file_name(format!("szu-net-test-{uid}-{}", std::process::id()));
    }
    private_dir(&dir, uid)?;
    Ok(dir.join("daemon.sock"))
}

pub async fn connect() -> io::Result<Stream> {
    Stream::connect(endpoint()?).await
}

pub struct Listener {
    inner: UnixListener,
    path: PathBuf,
    _lock: File,
}

impl Listener {
    pub fn bind() -> io::Result<Self> {
        let path = endpoint()?;
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(path.with_extension("lock"))?;
        lock.try_lock_exclusive()?;
        // Only the lock holder may clean up a socket left by a crash.
        match fs::symlink_metadata(&path) {
            Ok(m) if m.file_type().is_socket() => fs::remove_file(&path)?,
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            _ => return Err(ErrorKind::AddrInUse.into()),
        }
        let inner = UnixListener::bind(&path)?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
        Ok(Self {
            inner,
            path,
            _lock: lock,
        })
    }

    pub async fn accept(&mut self) -> io::Result<Stream> {
        self.inner.accept().await.map(|(stream, _)| stream)
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

#[test]
fn rejects_public_directory() {
    let dir = endpoint().unwrap().with_extension("public");
    fs::create_dir(&dir).unwrap();
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(
        private_dir(&dir, unsafe { libc::geteuid() })
            .unwrap_err()
            .kind(),
        ErrorKind::PermissionDenied
    );
    fs::remove_dir(dir).unwrap();
}
