## Why
A probe outage caused 249 unnecessary login triggers in one day. The new engine separates connectivity, authorization and recovery, and supports headless operation.

## What Changes
- Replace the Python desktop runtime with a Rust daemon, CLI and Tauri client.
- Require positive campus evidence before authentication. Preserve opt-in migration and rollback.
- Store secrets outside configuration and publish redacted events only.

## Impact
- Affected specs: gui, network-auth, guardian
- Affected code: apps, crates and packaging. Retain the Python entry points during validation.
