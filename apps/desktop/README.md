# SZU Network Guardian desktop

The Tauri desktop talks only to the per-user Guardian IPC service. It starts a sibling `szu-netd` executable if no service is reachable. The browser-only build intentionally shows an unavailable state without the native bridge.

## Offline UI checks

Run from `apps/desktop` with Node 24 and pnpm 11.

```sh
pnpm install --frozen-lockfile
pnpm test
pnpm build
pnpm test:e2e
```

Playwright uses installed Edge on Windows. Elsewhere install its Chromium runtime with `pnpm exec playwright install chromium`. The browser tests use isolated fixture data with no daemon, password store or campus connection.

## Native checks and packaging

Build the frontend before checking the `custom-protocol` feature. The desktop has a separate Cargo lockfile.

```sh
cargo check --locked --manifest-path src-tauri/Cargo.toml --features custom-protocol
```

For local Tauri development, place a locally built daemon beside the executable in `src-tauri/target/debug` or use an already-running service. Launching the native application uses the real user's Guardian service.

For bundled releases, stage both `szu-netd` and `szu-net` as `src-tauri/binaries/<name>-<target-triple>` (append `.exe` on Windows). Run `pnpm tauri build --config src-tauri/bundle.conf.json --ci` from this directory. The desktop expects the daemon next to its executable without the target suffix.

Closing the window hides it when a tray is installed. On unsupported Linux desktops, closing exits only the UI. The tray menu can separately exit the UI or shut down both processes. A second launch brings an existing hidden window forward. Startup, hidden launch and automatic guarding are independent.
