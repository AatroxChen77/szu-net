# Linux services

## Desktop session

Install `szu-net` and `szu-netd` side by side. Run the CLI service installer as
your login user. It writes a user unit with the sibling daemon's absolute
path. For manual setup, put both binaries in `~/.local/bin` and run these
commands from this directory.

```sh
install -Dm644 szu-netd.service ~/.config/systemd/user/szu-netd.service
systemctl --user daemon-reload
systemctl --user enable --now szu-netd.service
```

Stop any manually launched daemon first. Saved passwords need an unlocked
Secret Service collection on the user session bus. To remove a manual
installation, disable the unit with `systemctl --user disable --now szu-netd.service`,
remove the installed unit file and run `systemctl --user daemon-reload`.
This preserves user settings and saved credentials.

## Headless teaching network

Use a systemd host with `systemd-creds` and `LoadCredentialEncrypted=`.
Install the two release binaries as root-owned executables in
`/usr/local/bin`. On first setup, run the following from this directory in
a root Bash shell. Use a dedicated service user. The hidden prompt accepts
a single UTF-8 line up to 1024 bytes and the pipeline omits the trailing newline.

```bash
set -euo pipefail
useradd --system --user-group --home-dir /var/lib/szu-net --shell /usr/sbin/nologin szu-net
install -d -m 0700 /etc/credstore.encrypted
install -m 0644 szu-netd-headless.service /etc/systemd/system/
systemctl daemon-reload
(
    IFS= read -rs -p 'Portal password: ' secret
    printf '\n' >&2
    test -n "$secret"
    printf '%s' "$secret" | systemd-creds encrypt --name=szu-password - /etc/credstore.encrypted/szu-password
)
systemctl enable --now szu-netd-headless.service
runuser -u szu-net -- /usr/local/bin/szu-net setup --username ACCOUNT --zone teaching --system-credential --auto-guard
runuser -u szu-net -- /usr/local/bin/szu-net status
```

Replace `ACCOUNT` with the campus account. Run all CLI commands under
`szu-net` to reach the same private socket. systemd provides the decrypted
credential only at service startup. To rotate it, repeat the prompt block
with a fresh destination path, keeping `--name=szu-password`. Replace the
encrypted file with the new one and restart the unit. Password save and
delete calls are disabled while systemd manages the credential.

For removal, use `systemctl disable --now szu-netd-headless.service`, remove
the installed system unit and run `systemctl daemon-reload`. Remove the
encrypted credential separately when no longer needed. Configuration and
history remain in `/var/lib/szu-net`.
