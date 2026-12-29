//! Only the installed Windows x64 app can run an update. A signed copy of
//! the current release must be available locally before switching versions.
use base64::{engine::general_purpose::STANDARD, Engine};
use ring::{digest, signature};
use semver::Version;
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};
use tauri::{AppHandle, Manager};

const PUBLIC: &str = include_str!("../../../../packaging/windows/update-v1.pub");
const MAX: u64 = 128 * 1024 * 1024;
const NETWORK: &str = "Package unavailable";
const INVALID: &str = "Invalid update signature";
const DISK: &str = "Cannot store update";
const CURRENT: &str = env!("CARGO_PKG_VERSION");
static INSTALL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn installed() -> bool {
    cfg!(all(windows, target_arch = "x86_64"))
        && std::env::current_exe().is_ok_and(|p| p.with_file_name("uninstall.exe").is_file())
}
fn root(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(app
        .path()
        .app_local_data_dir()
        .map_err(|_| DISK)?
        .join("updates"))
}
fn payload(version: &Version, bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut text = format!("szu-net/windows-x64/{version}/");
    for b in digest::digest(&digest::SHA256, bytes).as_ref() {
        write!(text, "{b:02x}").unwrap();
    }
    text
}
fn verify(key: &[u8], version: &Version, bytes: &[u8], sig: &[u8]) -> Result<(), String> {
    signature::UnparsedPublicKey::new(&signature::ECDSA_P256_SHA256_FIXED, key)
        .verify(payload(version, bytes).as_bytes(), sig)
        .map_err(|_| INVALID.into())
}
fn checked(version: &Version, bytes: &[u8], sig: &[u8]) -> Result<(), String> {
    verify(
        &STANDARD.decode(PUBLIC.trim()).map_err(|_| INVALID)?,
        version,
        bytes,
        sig,
    )
}
fn asset(v: &Version) -> String {
    format!("SZU-Guardian-{v}-windows-x64-setup.exe")
}
fn rollback(dir: &Path) -> Option<Version> {
    let version = fs::read_to_string(dir.join("previous"))
        .ok()?
        .parse::<Version>()
        .ok()?;
    (version.cmp_precedence(&CURRENT.parse().ok()?).is_lt() && dir.join(asset(&version)).is_file())
        .then_some(version)
}
#[tauri::command]
pub fn installation(app: AppHandle) -> Value {
    json!({"installed":installed(),"previous":root(&app).ok().and_then(|d|rollback(&d)).map(|v|v.to_string())})
}
async fn get(client: &reqwest::Client, url: String, limit: u64) -> Result<Vec<u8>, String> {
    let mut res = client.get(url).send().await.map_err(|_| NETWORK)?;
    if crate::updates::rate_limited(&res) {
        return Err("Update rate limited".into());
    }
    if !res.status().is_success() || res.content_length().is_some_and(|n| n > limit) {
        return Err(NETWORK.into());
    }
    let mut data = Vec::new();
    while let Some(chunk) = res.chunk().await.map_err(|_| NETWORK)? {
        if (data.len() + chunk.len()) as u64 > limit {
            return Err(NETWORK.into());
        }
        data.extend_from_slice(&chunk);
    }
    Ok(data)
}
fn save(dir: &Path, name: &str, data: &[u8]) -> Result<(), String> {
    use std::io::Write;
    let mut f = tempfile::NamedTempFile::new_in(dir).map_err(|_| DISK)?;
    f.write_all(data)
        .and_then(|_| f.as_file().sync_all())
        .map_err(|_| DISK)?;
    f.persist(dir.join(name)).map_err(|_| DISK)?;
    Ok(())
}
fn cached(dir: &Path, v: &Version) -> Result<Vec<u8>, String> {
    let path = dir.join(asset(v));
    let sig = dir.join(format!("{}.sig", asset(v)));
    if fs::metadata(&path).map_err(|_| DISK)?.len() > MAX
        || fs::metadata(&sig).map_err(|_| DISK)?.len() != 64
    {
        return Err(INVALID.into());
    }
    let data = fs::read(path).map_err(|_| DISK)?;
    checked(v, &data, &fs::read(sig).map_err(|_| DISK)?)?;
    Ok(data)
}
async fn fetch(dir: &Path, v: &Version) -> Result<Vec<u8>, String> {
    if let Ok(data) = cached(dir, v) {
        return Ok(data);
    }
    let client = reqwest::Client::builder()
        .https_only(true)
        .timeout(Duration::from_secs(120))
        .redirect(reqwest::redirect::Policy::limited(4))
        .build()
        .map_err(|_| NETWORK)?;
    let name = asset(v);
    let url = format!("https://github.com/AatroxChen77/szu-net/releases/download/v{v}/{name}");
    let sig = get(&client, format!("{url}.sig"), 64).await?;
    let data = get(&client, url, MAX).await?;
    checked(v, &data, &sig)?;
    save(dir, &format!("{name}.sig"), &sig)?;
    save(dir, &name, &data)?;
    Ok(data)
}

#[tauri::command]
pub async fn install_release(app: AppHandle, target: String, revert: bool) -> Result<(), String> {
    let _lock = INSTALL.try_lock().map_err(|_| "Update in progress")?;
    if !installed() {
        return Err("Installed edition required".into());
    }
    let dir = root(&app)?;
    let current = Version::parse(CURRENT).map_err(|_| INVALID)?;
    let v = Version::parse(&target).map_err(|_| INVALID)?;
    fs::create_dir_all(&dir).map_err(|_| DISK)?;
    let data = if revert {
        if rollback(&dir).as_ref() != Some(&v) {
            return Err(INVALID.into());
        }
        cached(&dir, &v)?
    } else {
        if !v.cmp_precedence(&current).is_gt() {
            return Err("Release changed".into());
        }
        crate::updates::confirm(&target).await?;
        fetch(&dir, &current).await.map_err(|e| {
            if e == "Update rate limited" {
                e
            } else {
                "No signed rollback package".to_string()
            }
        })?;
        let data = fetch(&dir, &v).await?;
        save(&dir, "previous", CURRENT.as_bytes())?;
        data
    };
    // Fresh staging prevents running a stale or replaced cached file.
    // Only purge earlier launch copies. Keep signed originals for offline recovery.
    if let Ok(entries) = fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            if name.to_string_lossy().starts_with("setup-")
                && entry.file_type().is_ok_and(|t| t.is_dir())
            {
                if let Ok(files) = fs::read_dir(entry.path()) {
                    for file in files.flatten() {
                        let filename = file.file_name();
                        let filename = filename.to_string_lossy();
                        if filename.starts_with("SZU-Guardian-")
                            && filename.ends_with("-windows-x64-setup.exe")
                            && file.file_type().is_ok_and(|t| t.is_file())
                        {
                            let _ = fs::remove_file(file.path());
                        }
                    }
                }
                let _ = fs::remove_dir(entry.path());
            }
        }
    }
    let stage = tempfile::Builder::new()
        .prefix("setup-")
        .tempdir_in(&dir)
        .map_err(|_| DISK)?;
    let name = asset(&v);
    save(stage.path(), &name, &data)?;
    let launch = stage.path().join(name);
    if let Err(e) = crate::recovery::shutdown().await {
        if e != "Guardian unavailable" {
            return Err(e);
        }
    }
    #[cfg(windows)]
    szu_ipc::monitor::disarm(if revert { "rollback" } else { "upgrade" });
    tokio::time::sleep(Duration::from_millis(600)).await;
    if std::process::Command::new(launch)
        .args(["/P", "/UPDATE", "/R"])
        .spawn()
        .is_err()
    {
        #[cfg(windows)]
        szu_ipc::monitor::arm();
        crate::recovery::resume_after_failed_launch().await;
        return Err("Installer launch failed".into());
    }
    let _ = stage.keep();
    app.exit(0);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_tampering_and_version_substitution() {
        use signature::KeyPair;
        let rng = ring::rand::SystemRandom::new();
        let alg = &signature::ECDSA_P256_SHA256_FIXED_SIGNING;
        let pk = signature::EcdsaKeyPair::generate_pkcs8(alg, &rng).unwrap();
        let pair = signature::EcdsaKeyPair::from_pkcs8(alg, pk.as_ref(), &rng).unwrap();
        let key = pair.public_key().as_ref();
        let v = Version::new(2, 0, 1);
        let sig = pair.sign(&rng, payload(&v, b"fixture").as_bytes()).unwrap();
        assert!(verify(key, &v, b"fixture", sig.as_ref()).is_ok());
        assert!(verify(key, &v, b"tampered", sig.as_ref()).is_err());
        assert!(verify(key, &Version::new(2, 0, 2), b"fixture", sig.as_ref()).is_err());
        assert!(checked(&v, b"fixture", sig.as_ref()).is_err());
    }
    #[test]
    fn missing_or_newer_rollback_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        save(p, "previous", b"1.0.0").unwrap();
        assert!(rollback(p).is_none());
        save(p, "previous", b"99.0.0").unwrap();
        save(p, &asset(&Version::new(99, 0, 0)), b"fake").unwrap();
        assert!(rollback(p).is_none());
    }
    #[tokio::test]
    #[ignore = "downloads public release assets into a temporary directory without executing them"]
    async fn live_anonymous_download_and_rollback_cache() {
        let dir = tempfile::tempdir().unwrap();
        for tag in ["2.0.0-beta.7", "2.0.0-beta.8"] {
            let v = Version::parse(tag).unwrap();
            let bytes = fetch(dir.path(), &v).await.unwrap();
            assert!(bytes.starts_with(b"MZ"));
            assert_eq!(cached(dir.path(), &v).unwrap(), bytes);
            eprintln!("Verified anonymous download and cache for {tag}");
        }
    }
    #[test]
    #[ignore = "requires a local signed distribution"]
    fn verify_local_package_if_supplied() {
        {
            let dir = std::env::var_os("GUARDIAN_SIGNED_TEST_DIR").unwrap();
            cached(Path::new(&dir), &CURRENT.parse().unwrap()).unwrap();
        }
    }
}
