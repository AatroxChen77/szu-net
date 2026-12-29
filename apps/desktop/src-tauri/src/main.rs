#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
use serde_json::{json, Value};
use std::fs;
use tauri::{
    image::Image,
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Emitter, Manager,
};
use tauri_plugin_autostart::ManagerExt;
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_notification::NotificationExt;

fn show(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

mod installer;
mod recovery;
mod updates;
#[tauri::command]
async fn request(request: Value) -> Result<Value, String> {
    if request["op"] == "status" {
        recovery::status().await
    } else {
        szu_ipc::call(request).await
    }
}

#[tauri::command]
async fn quit_all(app: AppHandle) -> Result<(), String> {
    match recovery::shutdown().await {
        Err(e) if e != "Guardian unavailable" => Err(e),
        _ => {
            #[cfg(windows)]
            szu_ipc::monitor::disarm("quit-all");
            app.exit(0);
            Ok(())
        }
    }
}

fn sanitized(s: &Value) -> Value {
    let mut diagnostics = json!({});
    let d = &s["diagnostics"];
    for key in [
        "physical",
        "tunnel",
        "proxy",
        "fake",
        "adapter_dns",
        "campus_fallback",
        "via_tunnel",
        "recent",
        "system_dns",
        "internet",
        "access",
        "default_route",
    ] {
        if let Some(v) = d[key].as_bool() {
            diagnostics[key] = json!(v);
        }
    }
    if matches!(
        d["session"].as_str(),
        Some(
            "verified"
                | "conflict"
                | "unverified"
                | "limited"
                | "online"
                | "offline"
                | "mismatch"
                | "unknown"
                | "skipped"
        )
    ) {
        diagnostics["session"] = d["session"].clone();
    }
    if matches!(
        d["campus_path"].as_str(),
        Some("resolved" | "virtual" | "dns" | "timeout" | "transport" | "unknown")
    ) {
        diagnostics["campus_path"] = d["campus_path"].clone();
    }
    for key in ["primary", "secondary", "retry"] {
        if matches!(
            d[key].as_str(),
            Some(
                "ok" | "dns"
                    | "timeout"
                    | "transport"
                    | "srun"
                    | "portal"
                    | "redirect"
                    | "response"
                    | "skipped"
            )
        ) {
            diagnostics[key] = d[key].clone();
        }
    }
    json!({"diagnostics":diagnostics,"version":s["version"],"state":s["state"],"zone":s["zone"],"last_check":s["last_check"],"latency_ms":s["latency_ms"]})
}

#[tauri::command]
async fn export_stats(app: AppHandle, from: u64, to: u64) -> Result<bool, String> {
    if from >= to || to - from > 90 * 86400 + 3600 {
        return Err("Invalid range".into());
    }
    let Some(path) = app
        .dialog()
        .file()
        .set_file_name("guardian-stats.json")
        .add_filter("JSON", &["json"])
        .blocking_save_file()
    else {
        return Ok(false);
    };
    let path = path.into_path().map_err(|_| "Invalid path")?;
    if path
        .extension()
        .is_none_or(|v| !v.eq_ignore_ascii_case("json"))
    {
        return Err("Expected JSON".into());
    }
    let mut report = szu_ipc::call(json!({"op":"stats","from":from,"to":to-1})).await?;
    let count = report["quality"]["issue_count"]
        .as_u64()
        .ok_or("Incompatible statistics")?;
    for page in 1..count.div_ceil(100) {
        let batch = szu_ipc::call(json!({"op":"stats","from":from,"to":to-1,"page":page})).await?;
        if batch["quality"]["issue_count"] != count {
            return Err("Statistics changed".into());
        }
        report["quality"]["issues"]
            .as_array_mut()
            .ok_or("Statistics unavailable")?
            .extend_from_slice(
                batch["quality"]["issues"]
                    .as_array()
                    .ok_or("Missing page")?,
            );
    }
    report["quality"]["timeline_order"] =
        json!(["offline_seconds", "online_seconds", "uncertain_seconds"]);
    let mut output = tempfile::NamedTempFile::new_in(path.parent().ok_or("Invalid path")?)
        .map_err(|_| "Cannot write report")?;
    serde_json::to_writer_pretty(&mut output, &report).map_err(|_| "Cannot write report")?;
    output.persist(path).map_err(|_| "Cannot save report")?;
    Ok(true)
}

#[tauri::command]
async fn export_report(app: AppHandle) -> Result<bool, String> {
    let snapshot = szu_ipc::call(json!({"op":"status"})).await?;
    let Some(path) = app
        .dialog()
        .file()
        .set_file_name("guardian-report.json")
        .add_filter("JSON", &["json"])
        .blocking_save_file()
    else {
        return Ok(false);
    };
    let path = path.into_path().map_err(|_| "Invalid path")?;
    fs::write(path, sanitized(&snapshot).to_string()).map_err(|_| "Cannot write report")?;
    Ok(true)
}

#[tauri::command]
fn preferences(app: AppHandle, changes: Value) -> Result<Value, String> {
    let root = app
        .path()
        .app_config_dir()
        .map_err(|_| "Cannot find preferences")?;
    let flag = root.join("hidden");
    let manager = app.autolaunch();
    if let Some(value) = changes["startup"].as_bool() {
        if value {
            manager.enable()
        } else {
            manager.disable()
        }
        .map_err(|_| "Cannot update autostart")?;
    }
    if let Some(value) = changes["hidden"].as_bool() {
        fs::create_dir_all(root).map_err(|_| "Cannot save preferences")?;
        fs::write(&flag, if value { "1" } else { "0" }).map_err(|_| "Cannot save preferences")?;
    }
    Ok(
        json!({"startup":manager.is_enabled().ok(),"hidden":fs::read_to_string(flag).ok().as_deref()==Some("1"),"tray":app.tray_by_id("guardian").is_some()}),
    )
}

#[tauri::command]
fn indicator(
    app: AppHandle,
    state: String,
    label: String,
    english: bool,
    alert: bool,
    active: bool,
    configured: bool,
) {
    if let Some(actions) = app.try_state::<Actions>() {
        for (id, zh, en, item) in &actions.0 {
            let _ = item.set_text(if english { *en } else { *zh });
            let _ = item.set_enabled(enabled(id, &state, active, configured));
        }
    }
    let name = if english {
        "SZU Network Guardian"
    } else {
        "SZU 校园网守护"
    };
    if let Some(tray) = app.tray_by_id("guardian") {
        let bytes: &[u8] = match state.as_str() {
            "Online" => include_bytes!("../icons/19c895.png"),
            "NoNetwork" | "DnsFailure" | "CredentialsInvalid" => {
                include_bytes!("../icons/ef645d.png")
            }
            "OutsideCampus" => include_bytes!("../icons/377beb.png"),
            "Paused" | "Unavailable" => include_bytes!("../icons/9595a4.png"),
            _ => include_bytes!("../icons/e99a27.png"),
        };
        if let Ok(icon) = Image::from_bytes(bytes) {
            let _ = tray.set_icon(Some(icon));
        }
        let _ = tray.set_tooltip(Some(format!("{name} · {label}")));
    }
    if alert {
        let _ = app.notification().builder().title(name).body(label).show();
    }
}

type Action = (
    &'static str,
    &'static str,
    &'static str,
    MenuItem<tauri::Wry>,
);
struct Actions(Vec<Action>);

fn enabled(id: &str, state: &str, active: bool, configured: bool) -> bool {
    let available = state != "Unavailable";
    let idle = available
        && !matches!(
            state,
            "Checking" | "Authenticating" | "Verifying" | "Initializing"
        );
    match id {
        "pause" => available && active,
        "resume" => available && !active && configured,
        "login" => idle && configured && !matches!(state, "CredentialsInvalid" | "Backoff"),
        "check" => idle,
        _ => true,
    }
}

fn install_tray(app: &AppHandle) -> tauri::Result<()> {
    let menu = Menu::new(app)?;
    let mut actions = Vec::new();
    for (id, zh, en) in [
        ("show", "打开", "Open"),
        ("diagnostics", "网络诊断", "Diagnostics"),
        ("check", "检测", "Check"),
        ("login", "重新认证", "Reauthenticate"),
        ("pause", "暂停", "Pause"),
        ("resume", "恢复", "Resume"),
        ("settings", "设置", "Settings"),
        ("ui", "仅退出桌面端", "Quit UI only"),
        ("quit", "退出守护", "Quit all"),
    ] {
        let item = MenuItem::with_id(
            app,
            id,
            zh,
            enabled(id, "Unavailable", false, false),
            None::<&str>,
        )?;
        menu.append(&item)?;
        actions.push((id, zh, en, item));
    }
    app.manage(Actions(actions));
    TrayIconBuilder::with_id("guardian")
        .menu(&menu)
        .icon(Image::from_bytes(include_bytes!("../icons/icon.png"))?)
        .tooltip("SZU Network Guardian")
        .show_menu_on_left_click(false)
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show(tray.app_handle())
            }
        })
        .on_menu_event(|app, event| match event.id().as_ref() {
            "show" => show(app),
            target @ ("settings" | "diagnostics") => {
                show(app);
                let _ = app.emit("navigate", if target == "settings" { 4 } else { 1 });
            }
            "ui" => {
                #[cfg(windows)]
                szu_ipc::monitor::disarm("quit-desktop-only");
                app.exit(0)
            }
            "quit" => {
                let handle = app.clone();
                tauri::async_runtime::spawn(async move {
                    if let Err(error) = quit_all(handle.clone()).await {
                        show(&handle);
                        let _ = handle.emit("tray-error", error);
                    }
                });
            }
            op @ ("check" | "login" | "pause" | "resume") => {
                let request = json!({"op":op});
                let handle = app.clone();
                tauri::async_runtime::spawn(async move {
                    if let Err(error) = szu_ipc::call(request).await {
                        show(&handle);
                        let _ = handle.emit("tray-error", error);
                    } else {
                        let _ = handle.emit("refresh", ());
                    }
                });
            }
            _ => (),
        })
        .build(app)?;
    Ok(())
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, args, _| {
            if !args.iter().any(|a| a == "--recover") {
                show(app)
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_autostart::Builder::new().build())
        .plugin(tauri_plugin_notification::init())
        .setup(|app| {
            #[cfg(windows)]
            {
                szu_ipc::monitor::record("desktop-start");
                szu_ipc::monitor::arm();
                tauri::async_runtime::spawn(recovery::supervise());
            }
            let handle = app.handle();
            let supported = !cfg!(target_os = "linux")
                || std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|s| {
                    ["KDE", "XFCE", "Cinnamon", "MATE"]
                        .iter()
                        .any(|d| s.contains(d))
                });
            let tray = supported && install_tray(handle).is_ok();
            let hidden = std::env::args_os().any(|arg| arg == "--recover")
                || handle
                    .path()
                    .app_config_dir()
                    .ok()
                    .and_then(|dir| fs::read_to_string(dir.join("hidden")).ok())
                    .as_deref()
                    == Some("1");
            if !tray || !hidden {
                show(handle)
            } else {
                let handle = handle.clone();
                tauri::async_runtime::spawn(async move {
                    let ready = request(json!({"op":"status"}))
                        .await
                        .is_ok_and(|s| s["configured"] == true);
                    if !ready {
                        show(&handle);
                    }
                });
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if window.app_handle().tray_by_id("guardian").is_some() && window.hide().is_ok() {
                    api.prevent_close();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            request,
            quit_all,
            preferences,
            indicator,
            updates::check_updates,
            installer::install_release,
            installer::installation,
            export_stats,
            export_report
        ])
        .run(tauri::generate_context!())
        .expect("Failed to run SZU Network Guardian");
}

#[cfg(test)]
mod tests {
    #[test]
    fn tray_respects_state() {
        use super::enabled;
        assert!(!enabled("login", "Backoff", true, true));
        assert!(!enabled("resume", "Paused", false, false));
        assert!(enabled("resume", "Paused", false, true));
        assert!(!enabled("pause", "Paused", false, true));
        assert!(enabled("pause", "Verifying", true, true));
        assert!(!enabled("check", "Verifying", true, true));
        assert!(enabled("quit", "Unavailable", false, false));
    }
    #[test]
    fn report_whitelists_metadata() {
        let value = super::sanitized(
            &serde_json::json!({"diagnostics":{"campus_path":"virtual","via_tunnel":true,"fake":true,"primary":"dns","retry":"srun","secondary":"private","session":"private","secret":"private"},"username":"private","detail":"private","network_id":"private","state":"Online","config":{"dorm_network":"private"}}),
        );
        assert_eq!(value["state"], "Online");
        assert_eq!(value["diagnostics"]["retry"], "srun");
        assert_eq!(value["diagnostics"]["primary"], "dns");
        assert_eq!(value["diagnostics"]["fake"], true);
        assert_eq!(value["diagnostics"]["campus_path"], "virtual");
        assert_eq!(value["diagnostics"]["via_tunnel"], true);
        assert!(
            super::sanitized(&serde_json::json!({"diagnostics":{"campus_path":"private"}}))
                ["diagnostics"]["campus_path"]
                .is_null()
        );
        assert!(!value.to_string().contains("private"));
    }
}
