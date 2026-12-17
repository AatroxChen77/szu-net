//! Windows release acceptance driver. Run next to the installed app with the desktop closed.
//! Calls the same Tauri commands as About, with no mock network or alternate release URL.
#[allow(dead_code)]
#[path = "../src/installer.rs"]
mod installer;
#[allow(dead_code)]
#[path = "../src/recovery.rs"]
mod recovery;
#[path = "../src/updates.rs"]
mod updates;

fn main() {
    let mut args = std::env::args().skip(1);
    let op = args.next().unwrap_or_default();
    let expected = args.next().unwrap_or_default();
    assert!(matches!(op.as_str(), "check" | "upgrade" | "rollback"));
    assert!(args.next().is_none());
    if op != "check" {
        assert!(semver::Version::parse(&expected).is_ok());
    }
    let mut context = tauri::generate_context!();
    context.config_mut().app.windows.clear();
    tauri::Builder::default()
        .setup(move |app| {
            let app = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let ctx = installer::installation(app.clone());
                println!("version={} installation={ctx}", env!("CARGO_PKG_VERSION"));
                let result = if op == "check" {
                    updates::check_updates()
                        .await
                        .map(|next| println!("newer={next:?}"))
                } else {
                    installer::install_release(app.clone(), expected, op == "rollback").await
                };
                if let Err(error) = result {
                    eprintln!("Failed: {error}");
                    app.exit(1);
                } else if op == "check" {
                    app.exit(0);
                }
            });
            Ok(())
        })
        .build(context)
        .unwrap()
        .run(|_, _| {});
}
