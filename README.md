# SZU Network Guardian 2.0

[简体中文](README_zh.md) · [Python 1.x](README_v1.md) · [Linux services](packaging/linux/README.md) · [MIT](LICENSE)

A desktop and headless network guardian for Shenzhen University. **2.0.0-beta.11** is a Windows-first preview. Campus validation and long-duration testing are pending. Treat dormitory support and other platforms as experimental.

![Guardian dashboard with synthetic data](assets/guardian-v2.png)

## First run

Install the Windows x64 setup package or extract the full portable archive and run `szu-net-desktop.exe`. Keep the daemon, CLI and WebView2 loader beside the app. Setup starts paused. Choose your zone and enter your own account, or select a trusted local v1 `.env` file to import. Stop the old guardian before enabling automatic monitoring. Use **Diagnostics** to check connectivity without authenticating. The tray can close just the UI or stop both processes.

The CLI and desktop share one per-user daemon. Check credentials interactively with the campus provider before relying on unattended operation. A saved account is not a verified login. Session passwords disappear when the daemon exits. Persistent storage uses Windows Credential Manager, macOS Keychain or Linux Secret Service. Import explicitly saves the password, leaves the original file intact and pauses monitoring. Revoke dorm consent from Settings. The dorm portal transmits passwords over unencrypted HTTP. Enable this only on a trusted dorm network after reviewing the warning.

## Desktop controls

Use Ctrl+1 through Ctrl+6 to switch sections or Ctrl+, for settings. Save account edits and timing separately. General switches apply immediately. Preview builds check GitHub daily by default. Disable this or check manually in About. Installed Windows builds show an Update and restart button on Overview. Preview builds include prereleases. No account or logs are sent. On installed Windows x64 builds, confirm to download and verify both the current rollback package and the newer installer. Missing or invalid signatures block the upgrade. About also offers offline rollback to the previously cached signed version. Portable users should keep separate directories and exit both processes before switching.

## Windows VPN behavior

Campus probes and sign-in ignore HTTP proxy settings. In Teaching mode, Windows selects the physical default adapter or the only eligible physical adapter behind a tunnel. When a tunnel owns the default route, Windows system DNS is tried first so cached answers can be reused. Otherwise the adapter DNS is tried first. Slow or unusable answers trigger the other resolver. The request stays bound to the selected source address. VPN policies that intercept or block local connections still apply. Behind a tunnel, up to three physical candidates can be disambiguated by anonymous HTTPS checks. Ambiguous results block login. Teaching checks run at most 60 seconds apart. After confirmed database corruption the original files are retained and a new history starts with automatic monitoring stopped.

## Windows recovery

Keep the desktop or tray running for automatic daemon recovery. Repeated launch failures delay restarts by up to five minutes. Use the tray to quit both processes. A crash preserves a temporary pause but discards session-only credentials. A clean restart follows the automatic monitoring setting. The daemon discards stale probes on network changes and after suspend. Repeated authentication failures extend cooldown to six hours while connectivity checks continue. Verified connectivity shortens the remaining delay to at most 15 seconds. Rejected credentials remain blocked until changed.

## CLI

Run the following from the binary directory or add it to PATH. On Windows PowerShell prefix local commands with `.\`.

```sh
szu-net setup --zone teaching --remember
szu-net doctor
szu-net start
szu-net status --json
szu-net config set --interval 60 --timeout 3 --auth-timeout 10
szu-net stats --days 7
szu-net logs --limit 20
szu-net pause
szu-net resume
szu-net stop
szu-net shutdown
```

`pause` lasts for this session. `stop` persists across restarts. `start` or `resume` clears that override. Use `config set --auto-guard true` for automatic monitoring on daemon launch. `check` and `doctor` run a diagnostic cycle. `login` requires fresh campus evidence. Use `--help` for import, consent and service commands. Exit codes are 0 for success, 1 for a command error, 2 for invalid arguments and 3 for a completed check without confirmed connectivity. JSON status includes account and network metadata. Use the desktop's sanitized report for sharing.

## Behavior and storage

On Windows, Teaching and Auto modes check the school's HTTPS session status alongside the probes. An explicit offline response can initiate sign-in when the school's page confirms the discovered access point and the physical adapter's address. An active session suppresses redundant login even when connectivity checks fail. Teaching mode rechecks unknown redirects within one minute.

Run Diagnostics to compare the default route and source-bound connectivity. Both paths ignore HTTP proxy settings. Physical probes filter 198.18.0.0/15 and, when a virtual default adapter has a nearby DNS server, suspect answers in its /16 outside the physical source /16. This is a heuristic, not a list of VPN vendors. Changing the default IPv4 source invalidates cached results.

A physical 172.31/16 campus link can retry an anonymous HTTPS request at the fixed campus endpoint after DNS failure, timeout or transport failure. This preserves the original TLS name. Portal checks and sign-in reuse the selected addresses within the same inspection. The fallback never replays credentials. A backup response with the expected body can verify Internet reachability independently of campus status. Only a matching active campus session permits a last anonymous public probe over the default tunnel if both physical probes fail to resolve or connect. Diagnostics identify this path.

The Windows desktop checks its daemon every five seconds with crash-loop backoff. Quitting both processes stops monitoring until the app starts again. Remembering a verified teaching network restricts sign-in to the list of up to 32 network fingerprints. Clear the list to restore automatic discovery. Older versions ignore teaching-trust.json during rollback.

A private Srun IPv4 redirect with a matching client address is a hint only. If status is unavailable, the guardian verifies a reconstructed page on the fixed campus HTTPS origin before allowing a teaching login. It never follows the private redirect. IPv6 connectivity alone does not establish an IPv4 session.

A successful primary HTTP 204 probe avoids extra traffic. On failure a second provider checks for exact content. DNS errors, timeouts and unexpected redirects do not authorize login. The client rechecks the route and recognized portal before submitting credentials. A successful portal response requires another connectivity check. Unrecognized captive pages, missing gateway data and tunnel-only routes may require manual sign-in.

Configuration and SQLite history live under the OS configuration directory in `szu-net/`. Events are retained for seven days and coverage samples for 90 days. Local calendar days use the host time zone. Availability is sampled internet reachability during monitoring, excluding unobserved periods. Successful probes alone cannot identify the campus. No analytics backend is used. Probes contact MIUI and, on failure, Microsoft.

## Build and verify

Use stable Rust, the host compiler, Node 24, pnpm 11 and the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/). Only Rust and native build dependencies are needed for headless builds.

```sh
cargo build --locked --release
cargo test --locked --workspace
cargo clippy --locked --workspace --all-targets -- -D warnings
cd apps/desktop
pnpm install --frozen-lockfile
pnpm build
pnpm test
```

See [desktop packaging](apps/desktop/README.md) and [CI](.github/workflows/guardian.yml). The workspace and desktop have separate lockfiles. The tagged workflow prepares a draft for review. Verify installer signatures, platform tests and the campus checklist before public release. For rollback, quit both v2 processes, disable v2 autostart, then launch your existing Python environment with its original configuration.

### Connection statistics

Coverage includes uncertain probes. Verified uptime divides online time by monitored time. Gaps, sleep and unobserved history are excluded. The timeline ends at the selected range boundary. Starting in beta.7, adjacent failures form incidents, automatic recovery requires acceptance and a successful first recheck on the same network, and online probe durations include DNS and session verification. JSON export includes all incident pages and Unix timestamps. It contains usage times but no account or network addresses.
