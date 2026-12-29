//! Per-user daemon transport. Framing, deadlines and request limits live in szu-ipc.
#[cfg(unix)]
#[path = "unix.rs"]
mod transport;
#[cfg(windows)]
#[path = "windows.rs"]
mod transport;
#[cfg(windows)]
pub use transport::launch_daemon;
#[cfg(windows)]
pub mod monitor;
pub use transport::{connect, Listener, Stream};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::service;

#[cfg(not(target_os = "linux"))]
pub fn service(_: bool) -> Result<(), String> {
    Err("User services require Linux with systemd".into())
}

const UNAVAILABLE: &str = "OS credential store unavailable";

fn entry() -> Result<keyring::Entry, String> {
    keyring::Entry::new("org.szu-network.guardian.v2", "portal").map_err(|_| UNAVAILABLE.into())
}

fn optional<T>(result: keyring::Result<T>) -> Result<Option<T>, String> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(_) => Err(UNAVAILABLE.into()),
    }
}

pub fn load_secret() -> Result<Option<String>, String> {
    #[cfg(target_os = "linux")]
    if let Some(dir) = std::env::var_os("CREDENTIALS_DIRECTORY") {
        return linux::credential(std::path::Path::new(&dir)).map(Some);
    }
    optional(entry()?.get_password())
}

fn writable() -> Result<keyring::Entry, String> {
    #[cfg(target_os = "linux")]
    if std::env::var_os("CREDENTIALS_DIRECTORY").is_some() {
        return Err(
            "Manage the encrypted systemd credential on the host and restart the service".into(),
        );
    }
    entry()
}

pub fn save_secret(password: &str) -> Result<(), String> {
    if password.is_empty() || password.len() > 1024 || password.contains('\0') {
        return Err("Invalid password".into());
    }
    writable()?
        .set_password(password)
        .map_err(|_| UNAVAILABLE.into())
}

pub fn delete_secret() -> Result<(), String> {
    optional(writable()?.delete_credential()).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn store_errors_are_redacted() {
        assert_eq!(optional::<()>(Err(keyring::Error::NoEntry)), Ok(None));
        assert_eq!(
            optional::<()>(Err(keyring::Error::BadEncoding(b"sensitive".to_vec()))),
            Err(UNAVAILABLE.into())
        );
    }

    #[test]
    fn local_roundtrip_and_exclusive_bind() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            tokio::time::timeout(std::time::Duration::from_secs(5), async {
                let mut listener = Listener::bind().unwrap();
                assert!(Listener::bind().is_err());
                for i in 1..=2 {
                    let mut client = connect().await.unwrap();
                    let mut peer = listener.accept().await.unwrap();
                    client.write_u8(i).await.unwrap();
                    assert_eq!(peer.read_u8().await.unwrap(), i);
                    peer.write_u8(i + 1).await.unwrap();
                    assert_eq!(client.read_u8().await.unwrap(), i + 1);
                }
                drop(listener);
                // Tokio drains pending overlapped I/O after dropping Windows
                // handles. During that interval the pipe name is still in use.
                #[cfg(windows)]
                loop {
                    match Listener::bind() {
                        Ok(_) => break,
                        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
                        }
                        Err(e) => panic!("Unable to rebind: {e}"),
                    }
                }
                #[cfg(unix)]
                Listener::bind().unwrap();
            })
            .await
            .unwrap();
        });
    }
}
