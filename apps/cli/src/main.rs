use clap::{Parser, Subcommand};
use serde_json::{json, Value};
use std::{path::PathBuf, process::ExitCode, time::Duration};
use szu_ipc::call;

#[derive(Parser)]
#[command(version, about = "SZU Network Guardian · 校园网守护")]
struct Cli {
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    #[cfg(windows)]
    #[command(hide = true)]
    WatchDesktop {
        pid: u32,
    },
    Status,
    /// Configure an account using a hidden prompt. No passwords on the command line.
    Setup {
        #[arg(long)]
        username: Option<String>,
        #[arg(long,default_value="auto",value_parser=["auto","teaching","dorm"])]
        zone: String,
        #[arg(long, conflicts_with = "system_credential")]
        remember: bool,
        #[arg(long)]
        system_credential: bool,
        #[arg(long)]
        auto_guard: bool,
    },
    /// Import a user-selected legacy .env into the operating system vault.
    Import {
        path: PathBuf,
    },
    Start,
    Stop,
    Pause,
    Resume,
    Check,
    Login,
    Doctor,
    Shutdown,
    Logs {
        #[arg(long, default_value_t = 50)]
        limit: u64,
    },
    Stats {
        #[arg(long, default_value_t = 7)]
        days: u64,
        #[arg(long)]
        from: Option<u64>,
        #[arg(long)]
        to: Option<u64>,
    },
    Config {
        #[command(subcommand)]
        action: Config,
    },
    Service {
        #[command(subcommand)]
        action: Service,
    },
    Version,
}
#[derive(Subcommand)]
enum Config {
    Show,
    Set {
        #[arg(long)]
        interval: Option<u64>,
        #[arg(long)]
        timeout: Option<u64>,
        #[arg(long)]
        auth_timeout: Option<u64>,
        #[arg(long,action=clap::ArgAction::Set)]
        auto_guard: Option<bool>,
        #[arg(long,value_parser=["auto","teaching","dorm"])]
        zone: Option<String>,
    },
    /// Permit unencrypted HTTP on the current dorm network. Password can be intercepted.
    AllowDormHttp {
        #[arg(long, required = true)]
        accept_plaintext_risk: bool,
    },
    RevokeDormHttp,
}
#[derive(Subcommand)]
enum Service {
    Install,
    Uninstall,
}

async fn connect_or_start() -> Result<Value, String> {
    match call(json!({"op":"status"})).await {
        Err(e) if e == "Guardian unavailable" => {}
        result => return result,
    }
    szu_ipc::ensure_daemon()?;
    for _ in 0..40 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        if let Ok(v) = call(json!({"op":"status"})).await {
            return Ok(v);
        }
    }
    Err("Cannot start daemon. Run szu-netd in a terminal for diagnostics.".into())
}

async fn run(command: Command) -> Result<Value, String> {
    use Command::*;
    if matches!(
        command,
        Start | Setup { .. } | Import { .. } | Doctor | Check | Login | Config { .. }
    ) {
        connect_or_start().await?;
    }
    let request = match command {
        #[cfg(windows)]
        WatchDesktop { pid } => {
            return szu_platform::monitor::watch(pid)
                .map(|_| json!(true))
                .map_err(|_| "Desktop monitor unavailable".into())
        }
        Version => return Ok(json!({"version":env!("CARGO_PKG_VERSION")})),
        Service { action } => {
            szu_platform::service(matches!(action, self::Service::Install))?;
            return Ok(json!(true));
        }
        Setup {
            username,
            zone,
            remember,
            system_credential,
            auto_guard,
        } => {
            let user = match username {
                Some(name) => name,
                None => {
                    eprint!("Account: ");
                    let mut line = String::new();
                    std::io::stdin()
                        .read_line(&mut line)
                        .map_err(|_| "Cannot read account")?;
                    line.trim().to_owned()
                }
            };
            if user.trim().is_empty() {
                return Err("Missing account".into());
            }
            let mut req = json!({"op":"configure","username":user,"remember":remember||system_credential,
                "system_credential":system_credential,"config":{"zone":zone,"auto_guard":auto_guard}});
            if !system_credential {
                let pwd =
                    rpassword::prompt_password("Password: ").map_err(|_| "Cannot read password")?;
                if pwd.is_empty() {
                    return Err("Empty password".into());
                }
                req["password"] = json!(pwd);
            }
            req
        }
        Import { path } => {
            json!({"op":"import","path":path.canonicalize().map_err(|_|"Cannot locate legacy file")?})
        }
        Config { action } => match action {
            self::Config::Show => return Ok(call(json!({"op":"status"})).await?["config"].take()),
            self::Config::Set {
                interval,
                timeout,
                auth_timeout,
                auto_guard,
                zone,
            } => {
                let mut patch = json!({"interval":interval,"timeout":timeout,"auth_timeout":auth_timeout,"auto_guard":auto_guard,"zone":zone});
                patch.as_object_mut().unwrap().retain(|_, v| !v.is_null());
                json!({"op":"configure","config":patch})
            }
            self::Config::AllowDormHttp {
                accept_plaintext_risk: true,
            } => {
                let status = call(json!({"op":"status"})).await?;
                if status["zone"] != "dorm"
                    || status["network_id"].is_null()
                    || status["state"] != "AuthRequired"
                {
                    return Err("Run doctor on the dorm network before granting consent".into());
                }
                json!({"op":"configure","config":{"dorm_network":status["network_id"]}})
            }
            self::Config::AllowDormHttp { .. } => return Err("Consent required".into()),
            self::Config::RevokeDormHttp => {
                json!({"op":"configure","config":{"dorm_network":null}})
            }
        },
        Logs { limit } => json!({"op":"logs","limit":limit}),
        Stats { days, from, to } => json!({"op":"stats","days":days,"from":from,"to":to}),
        Start | Resume => json!({"op":"resume"}),
        Stop => json!({"op":"stop"}),
        Pause => json!({"op":"pause"}),
        Status => json!({"op":"status"}),
        Doctor => json!({"op":"doctor"}),
        Check => json!({"op":"check"}),
        Login => json!({"op":"login"}),
        Shutdown => json!({"op":"shutdown"}),
    };
    let wait = matches!(request["op"].as_str(), Some("doctor" | "check" | "login"));
    let mut result = call(request).await?;
    if wait && matches!(command_kind(&result), Some("Checking")) {
        for _ in 0..600 {
            tokio::time::sleep(Duration::from_millis(350)).await;
            result = call(json!({"op":"status"})).await?;
            if !matches!(
                command_kind(&result),
                Some("Checking" | "Authenticating" | "Verifying")
            ) {
                break;
            }
        }
    }
    Ok(result)
}

fn command_kind(data: &Value) -> Option<&str> {
    data.get("state")?.as_str()
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    let probe = matches!(
        cli.command,
        Command::Check | Command::Login | Command::Doctor
    );
    match run(cli.command).await {
        Ok(data) => {
            if cli.json {
                println!("{data}");
            } else if let Some(state) = command_kind(&data) {
                println!(
                    "{} · {} · {}",
                    state,
                    data["zone"].as_str().unwrap_or_default(),
                    data["detail"].as_str().unwrap_or_default()
                );
            } else {
                println!("{}", serde_json::to_string_pretty(&data).unwrap());
            }
            if probe && data["state"] != "Online" {
                ExitCode::from(3)
            } else {
                ExitCode::SUCCESS
            }
        }
        Err(e) => {
            if cli.json {
                println!("{}", json!({"error":e}));
            } else {
                eprintln!("{e}");
            }
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn interface() {
        use clap::CommandFactory;
        Cli::command().debug_assert();
        assert!(Cli::try_parse_from(["szu-net", "status", "--json"]).is_ok());
        assert!(Cli::try_parse_from(["szu-net", "setup", "--password", "plaintext"]).is_err());
        assert!(Cli::try_parse_from(["szu-net", "config", "allow-dorm-http"]).is_err());
    }
}
