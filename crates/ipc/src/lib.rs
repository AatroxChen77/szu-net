//! One bounded, versioned JSON request per local connection.
use serde_json::{json, Value};
use std::{io, time::Duration};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

pub async fn read(stream: &mut (impl AsyncRead + Unpin)) -> io::Result<Value> {
    let len = stream.read_u32().await? as usize;
    if len == 0 || len > 1024 * 1024 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut data = vec![0; len];
    stream.read_exact(&mut data).await?;
    serde_json::from_slice(&data).map_err(|_| io::ErrorKind::InvalidData.into())
}

pub async fn write(stream: &mut (impl AsyncWrite + Unpin), data: &Value) -> io::Result<()> {
    let bytes = serde_json::to_vec(data)?;
    if bytes.len() > 1024 * 1024 {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    stream.write_u32(bytes.len() as u32).await?;
    stream.write_all(&bytes).await?;
    stream.flush().await
}

pub async fn call(request: Value) -> Result<Value, String> {
    let exchange = async {
        let mut pipe = szu_platform::connect().await?;
        write(&mut pipe, &json!({"v":1,"request":request})).await?;
        read(&mut pipe).await
    };
    let response = tokio::time::timeout(Duration::from_secs(20), exchange)
        .await
        .map_err(|_| "Guardian timed out")?
        .map_err(|_| "Guardian unavailable")?;
    if response["v"] != 1 {
        return Err("Incompatible daemon version".into());
    }
    response.get("data").cloned().ok_or_else(|| {
        response["error"]
            .as_str()
            .unwrap_or("Invalid response")
            .to_owned()
    })
}

pub fn ensure_daemon() -> Result<(), String> {
    let exe = std::env::current_exe()
        .map_err(|_| "Unknown application path")?
        .with_file_name(format!("szu-netd{}", std::env::consts::EXE_SUFFIX));
    launch(&exe).map_err(|_| "Cannot launch szu-netd beside this executable".into())
}

#[cfg(windows)]
use szu_platform::launch_daemon as launch;

#[cfg(unix)]
fn launch(exe: &std::path::Path) -> io::Result<()> {
    use std::process::{Command, Stdio};
    let mut cmd = Command::new(exe);
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

#[cfg(windows)]
pub use szu_platform::monitor;

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn bounded_frames() {
        let (mut a, mut b) = tokio::io::duplex(64);
        write(&mut a, &json!({"v":1})).await.unwrap();
        assert_eq!(read(&mut b).await.unwrap()["v"], 1);
        a.write_u32(u32::MAX).await.unwrap();
        assert!(read(&mut b).await.is_err());
    }
}
