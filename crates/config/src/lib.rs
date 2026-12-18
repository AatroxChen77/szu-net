use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};
type Result<T> = std::result::Result<T, String>;

#[derive(Serialize, Deserialize, Clone)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub username: String,
    pub remember: bool,
    pub auto_guard: bool,
    pub zone: String,
    pub interval: u64,
    pub timeout: u64,
    pub auth_timeout: u64,
    pub dorm_network: Option<String>,
    pub stopped: bool,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            username: String::new(),
            remember: false,
            auto_guard: false,
            zone: "auto".into(),
            interval: 60,
            timeout: 3,
            auth_timeout: 10,
            dorm_network: None,
            stopped: false,
        }
    }
}

pub fn directory() -> Result<PathBuf> {
    let dir = dirs::config_dir()
        .ok_or("Cannot resolve user config directory")?
        .join("szu-net");
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder
        .recursive(true)
        .create(&dir)
        .map_err(|_| "Cannot create config directory")?;
    Ok(dir)
}
impl Settings {
    pub fn load(dir: &Path) -> Result<Self> {
        let path = dir.join("config.toml");
        match fs::read_to_string(path) {
            Ok(s) => toml::from_str::<Self>(&s)
                .map_err(|_| "Invalid config.toml")?
                .validated(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(_) => Err("Cannot read config.toml".into()),
        }
    }
    fn validated(self) -> Result<Self> {
        if !matches!(self.zone.as_str(), "auto" | "teaching" | "dorm")
            || !(5..=86400).contains(&self.interval)
            || !(1..=60).contains(&self.timeout)
            || !(1..=120).contains(&self.auth_timeout)
            || self.username.len() > 128
            || self.username.chars().any(char::is_control)
            || self
                .dorm_network
                .as_ref()
                .is_some_and(|id| id.len() != 64 || !id.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            return Err("Invalid zone, account, consent or timing".into());
        }
        Ok(self)
    }
    pub fn public(&self) -> Value {
        json!({"zone":self.zone,"interval":self.interval,"timeout":self.timeout,
            "auth_timeout":self.auth_timeout,"auto_guard":self.auto_guard,"dorm_network":self.dorm_network})
    }
    pub fn save(&self, dir: &Path) -> Result<()> {
        let data = toml::to_string(self).map_err(|_| "Config serialization failed")?;
        let temp = dir.join("config.tmp");
        let mut options = fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut f = options.open(&temp).map_err(|_| "Cannot stage config")?;
        f.write_all(data.as_bytes())
            .and_then(|_| f.sync_all())
            .map_err(|_| "Cannot save config")?;
        drop(f);
        fs::rename(temp, dir.join("config.toml")).map_err(|_| "Cannot replace config".into())
    }
    pub fn password(&self) -> Result<Option<String>> {
        if !self.remember {
            return Ok(None);
        }
        let Some(record) = szu_platform::load_secret()? else {
            return Ok(None);
        };
        if std::env::var_os("CREDENTIALS_DIRECTORY").is_some() && cfg!(target_os = "linux") {
            return Ok(Some(record));
        }
        let (user, password): (String, String) =
            serde_json::from_str(&record).map_err(|_| "Invalid saved credential")?;
        Ok((user == self.username).then_some(password))
    }
    pub fn update(
        &self,
        dir: &Path,
        request: &Value,
        network: Option<&str>,
        session: Option<String>,
    ) -> Result<(Self, Option<String>)> {
        let mut merged = serde_json::to_value(self).unwrap();
        if let Some(patch) = request.get("config") {
            for (k, v) in patch.as_object().ok_or("Invalid config")? {
                if self.public().get(k).is_none() {
                    return Err("Unknown setting".into());
                }
                merged[k] = v.clone();
            }
        }
        if let Some(user) = request.get("username") {
            merged["username"] = json!(user.as_str().ok_or("Invalid account")?.trim());
        }
        if let Some(remember) = request.get("remember") {
            merged["remember"] = remember.clone();
        }
        let mut next = serde_json::from_value::<Self>(merged)
            .map_err(|_| "Invalid settings")?
            .validated()?;
        if next.auto_guard != self.auto_guard {
            next.stopped = false;
        }
        if next.dorm_network != self.dorm_network
            && next.dorm_network.is_some()
            && next.dorm_network.as_deref() != network
        {
            return Err("Confirm consent on the current network".into());
        }
        let supplied = request
            .get("password")
            .and_then(Value::as_str)
            .filter(|p| !p.is_empty());
        if supplied.is_some_and(|p| p.len() > 1024 || p.contains(['\0', '\n', '\r'])) {
            return Err("Invalid password".into());
        }
        let system = request["system_credential"] == true;
        let password = if system {
            if !cfg!(target_os = "linux") || std::env::var_os("CREDENTIALS_DIRECTORY").is_none() {
                return Err("Missing systemd credential".into());
            }
            next.password()?
        } else if let Some(p) = supplied {
            Some(p.to_owned())
        } else if next.username == self.username {
            session
        } else {
            return Err("Enter password for new account".into());
        };
        if password.is_some() && next.username.is_empty() {
            return Err("Missing account".into());
        }
        let write_secret = !system && next.remember && (supplied.is_some() || !self.remember);
        let forget = self.remember && !next.remember;
        let previous = if write_secret || forget {
            szu_platform::load_secret()?
        } else {
            None
        };
        if write_secret {
            let secret = password.as_ref().ok_or("Missing password")?;
            let value = json!([next.username, secret]).to_string();
            szu_platform::save_secret(&value)?;
        } else if forget {
            szu_platform::delete_secret()?;
        }
        if let Err(err) = next.save(dir) {
            if write_secret || forget {
                if let Some(old) = previous {
                    szu_platform::save_secret(&old)?;
                } else {
                    szu_platform::delete_secret()?;
                }
            }
            return Err(err);
        }
        Ok((next, password))
    }
}

/// Read a user-selected legacy file without mutating the process environment.
pub fn import(path: &Path) -> Result<Value> {
    if !path.is_absolute()
        || !path.is_file()
        || path.metadata().map_err(|_| "Invalid file")?.len() > 65536
    {
        return Err("Choose a local .env file up to 64 KiB".into());
    }
    let mut req =
        json!({"op":"configure","remember":true,"config":{"auto_guard":false,"dorm_network":null}});
    for row in dotenvy::from_path_iter(path).map_err(|_| "Cannot open legacy configuration")? {
        let (key, value) = row.map_err(|_| "Invalid legacy configuration")?;
        match key.as_str() {
            "SRUN_USERNAME" => req["username"] = json!(value),
            "SRUN_PASSWORD" => req["password"] = json!(value),
            "NETWORK_ZONE" => req["config"]["zone"] = json!(value),
            "REQUEST_TIMEOUT" | "CHECK_INTERVAL" => {
                let field = if key == "CHECK_INTERVAL" {
                    "interval"
                } else {
                    "auth_timeout"
                };
                req["config"][field] = json!(value
                    .parse::<u64>()
                    .map_err(|_| "Invalid legacy interval")?);
            }
            _ => {}
        }
    }
    if ["username", "password"]
        .iter()
        .any(|k| req[k].as_str().is_none_or(str::is_empty))
    {
        return Err("Incomplete legacy account".into());
    }
    Ok(req)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn legacy_import_is_explicit_and_does_not_enable_guard_or_http() {
        let path = std::env::temp_dir().join(format!("guardian-legacy-{}.env", std::process::id()));
        let source = "SRUN_USERNAME='fixture'\nSRUN_PASSWORD='dummy!123'\nNETWORK_ZONE=dorm\nCHECK_INTERVAL=300\nREQUEST_TIMEOUT=8\nSTART_MINIMIZED=true\n";
        let mut file = fs::File::create_new(&path).unwrap();
        file.write_all(source.as_bytes()).unwrap();
        drop(file);
        let request = import(&path).unwrap();
        assert_eq!(
            request["config"],
            json!({"zone":"dorm","interval":300,"auth_timeout":8,"auto_guard":false,"dorm_network":null})
        );
        assert_eq!(request["password"], "dummy!123");
        assert_eq!(fs::read_to_string(&path).unwrap(), source);
        fs::remove_file(path).unwrap();
    }
    #[test]
    fn older_config_defaults_are_safe_and_future_fields_are_preserved_on_error() {
        let dir = std::env::temp_dir().join(format!("guardian-compat-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("config.toml");
        fs::write(&path, "interval=300").unwrap();
        let cfg = Settings::load(&dir).unwrap();
        assert_eq!(cfg.interval, 300);
        assert!(!cfg.auto_guard && !cfg.remember && cfg.dorm_network.is_none());
        fs::write(&path, "future_flag=true").unwrap();
        assert!(Settings::load(&dir).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "future_flag=true");
        fs::remove_file(path).unwrap();
        fs::remove_dir(dir).unwrap();
    }
    #[test]
    fn session_roundtrip() {
        let dir = std::env::temp_dir().join(format!("szu-config-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let req = json!({"username":"fixture","password":"dummysecret","remember":false,"config":{"interval":42}});
        let (cfg, pwd) = Settings::default().update(&dir, &req, None, None).unwrap();
        assert_eq!(pwd.as_deref(), Some("dummysecret"));
        assert_eq!(Settings::load(&dir).unwrap().interval, 42);
        assert!(!fs::read_to_string(dir.join("config.toml"))
            .unwrap()
            .contains("dummysecret"));
        assert!(cfg
            .update(&dir, &json!({"config":{"interval":0}}), None, None)
            .is_err());
        assert!(cfg
            .update(
                &dir,
                &json!({"config":{"dorm_network":"a".repeat(64)}}),
                None,
                None
            )
            .is_err());
        fs::remove_file(dir.join("config.toml")).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}
