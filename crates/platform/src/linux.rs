use std::{
    fs::{self, File},
    io::{ErrorKind, Read},
    path::{Path, PathBuf},
    process::Command,
};

pub(super) fn credential(dir: &Path) -> Result<String, String> {
    const ERROR: &str = "Invalid or unavailable systemd credential";
    if !dir.is_absolute() {
        return Err(ERROR.into());
    }
    let mut secret = String::new();
    File::open(dir.join("szu-password"))
        .and_then(|f| f.take(1025).read_to_string(&mut secret))
        .map_err(|_| ERROR.to_owned())?;
    validate(secret)
}

fn validate(secret: String) -> Result<String, String> {
    if secret.len() > 1024 || secret.is_empty() || secret.contains(['\0', '\r', '\n']) {
        return Err("Invalid systemd credential".into());
    }
    Ok(secret)
}

const UNIT: &str = "szu-netd.service";
const TEMPLATE: &str = include_str!("../../../packaging/linux/szu-netd.service");

fn systemctl(args: &[&str]) -> Result<(), String> {
    match Command::new("systemctl").arg("--user").args(args).status() {
        Ok(status) if status.success() => Ok(()),
        _ => Err(format!("systemctl --user {} failed", args[0])),
    }
}

fn render(path: &Path) -> Result<String, String> {
    let bin = path
        .to_str()
        .filter(|p| p.starts_with('/') && !p.chars().any(char::is_control))
        .ok_or("Unsupported daemon path")?;
    let escaped = bin
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('%', "%%")
        .replace('$', "$$");
    Ok(TEMPLATE.replace("%h/.local/bin/szu-netd", &escaped))
}

pub fn service(install: bool) -> Result<(), String> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .filter(|p| p.is_absolute())
        .ok_or("Missing user config directory")?;
    let dir = base.join("systemd/user");
    let file = dir.join(UNIT);
    match fs::symlink_metadata(&file) {
        Err(e) if e.kind() == ErrorKind::NotFound && !install => return Ok(()),
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        Err(_) => return Err("Cannot access service file".into()),
        Ok(meta)
            if !meta.is_file()
                || !fs::read_to_string(&file)
                    .map(|unit| unit.starts_with("# Managed by SZU Network Guardian v2"))
                    .unwrap_or(false) =>
        {
            return Err("Existing user unit is not managed by SZU Network Guardian v2".into())
        }
        Ok(_) => {}
    }
    if install {
        let bin = std::env::current_exe()
            .map_err(|_| "Cannot locate executable")?
            .with_file_name("szu-netd");
        if !bin.is_file() {
            return Err("Install szu-netd next to the CLI".into());
        }
        let unit = render(&bin)?;
        fs::create_dir_all(&dir).map_err(|_| "Cannot create systemd user directory")?;
        let tmp = dir.join(format!(".szu-netd-{}.tmp", std::process::id()));
        let mut output = File::create_new(&tmp).map_err(|_| "Cannot create service file")?;
        use std::io::Write;
        if output
            .write_all(unit.as_bytes())
            .and_then(|_| fs::rename(&tmp, &file))
            .is_err()
        {
            let _ = fs::remove_file(tmp);
            return Err("Cannot install service file".into());
        }
        systemctl(&["daemon-reload"])?;
        systemctl(&["enable", "--now", UNIT])
    } else {
        systemctl(&["disable", "--now", UNIT])?;
        fs::remove_file(file).map_err(|_| "Cannot remove service file")?;
        systemctl(&["daemon-reload"])
    }
}

#[test]
fn unit_escapes_path() {
    let unit = render(Path::new("/opt/100% test/$bin/szu-netd")).unwrap();
    assert!(unit.contains("ExecStart=\"/opt/100%% test/$$bin/szu-netd\""));
    assert!(render(Path::new("/bin/\nfoo")).is_err());
}

#[test]
fn headless_password_keeps_spaces_and_rejects_multiline() {
    assert_eq!(validate(" x ".into()).unwrap(), " x ");
    assert!(validate("x".repeat(1024)).is_ok());
    for invalid in ["", "x\n", "\0", &"x".repeat(1025)] {
        assert!(validate(invalid.into()).is_err());
    }
}
