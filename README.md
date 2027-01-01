# Waystone

Cross-platform game-save sync tool. Back up and share saves across Nintendo
Switch, Android, and 3DS — spanning emulator saves (mGBA, TWiLight++) and
native installed-game saves. Self-hosted WebDAV backend, open source.

## Platform & source matrix

| Platform | Native saves | mGBA saves | TWiLight++ saves |
|---|---|---|---|
| Nintendo Switch | ✓ (jksv) | — | — |
| 3DS | ✓ (jksv) | — | Planned (M4) |
| Android | Planned (M3) | ✓ (M3) | — |
| Desktop (app + CLI) | ✓ via jksv layout | ✓ | — |

v1 adapters: **jksv** (Switch/3DS native) and **mgba** (GBA/GBC/GB battery saves).

## Build status

| Milestone | Scope | Status |
|---|---|---|
| **M1** | `core` library + `desktop` CLI/TUI + `dufs` backend | Done |
| **M2** | Switch shell (C++/libnx + borealis) | Two-way engine + borealis GUI vertical slice — host-verified (compile+link); not yet run on hardware |
| **M3** | Android shell (Kotlin/Compose, core via UniFFI) | UniFFI binding foundation (`sync/` + `mobile/` crates) — host-verified; Kotlin/Compose app not yet built |
| **M4** | 3DS shell (C++/libctru + citro2d) | Not started |

M1 is buildable and testable on any desktop (no console hardware needed).

## Desktop

Download the installer for your platform from the latest GitHub Release:

| Platform | Asset |
|---|---|
| macOS (Apple silicon) | `Waystone_<version>_aarch64.dmg` |
| macOS (Intel) | `Waystone_<version>_x64.dmg` |
| Windows (x86_64) | `Waystone_<version>_x64-setup.exe` |
| Linux (x86_64) | `Waystone_<version>_amd64.AppImage` or `Waystone_<version>_amd64.deb` |

The installers are not signed with an Apple or Microsoft certificate:

- macOS: the first time, right-click Waystone in Applications and choose Open (or run
  `xattr -dr com.apple.quarantine /Applications/Waystone.app`).
- Windows: when SmartScreen stops the installer, choose More info, then Run anyway.

Other notes:

- The app updates itself: Settings > Check for updates. Updates are signed, and the app
  refuses one whose signature does not match.
- The WebDAV login is kept in the OS keychain. On Linux this needs a Secret Service provider
  (GNOME Keyring or KWallet); without one the app prompts on every run.
- Logs: `waystone.log` (rotated at 256 KiB) in the Waystone config directory.

### Command line

The app and the CLI are the same binary, `waystone`: started without arguments it opens the
window, with arguments it runs the command in the terminal (`waystone push …`,
`waystone --help`). Where to find it:

- macOS: `/Applications/Waystone.app/Contents/MacOS/waystone`
- Linux: the `.AppImage` file itself, or `/usr/bin/waystone` from the `.deb`
- Windows: `%LOCALAPPDATA%\Waystone\waystone.exe` (the default install folder)

On a headless Linux server the `.deb` still installs the webview libraries, even though the
CLI never opens a window.

#### Server and user

Several people can share one server: each has a Waystone user (a folder `users/<slug>/` on the
server), and an install syncs one of them. They share the WebDAV login.

```sh
waystone init --server https://saves.example.com --username dav --user Kévin  # creates or joins Kévin
waystone users                                       # the server's users, "*" marks this install's
waystone user Alice                                  # switch to Alice (creates her if needed)
```

#### Sources

The folders Waystone syncs live in `config.json`, shared with the app:

```sh
waystone source add --path /srv/appdata/lichii/data   # adapter and system are detected
waystone source add --path ~/roms --adapter rom_keyed --name ROMs   # override what is detected
waystone source list                                  # "#<id>  name  adapter  system  path"
waystone source remove Lichii                         # by name or by number
```

`add` also takes `--system`, `--name`, `--preset`, `--save-dir` and, for a Lichii source,
`--lichii-profile <name>` (default: Lichii's first profile).

#### Without the keychain

The global `--no-keychain` flag, or `WAYSTONE_NO_KEYCHAIN=1`, applies to every command (`init`,
`sync`, `push`, `pull`, `users`, `user`, `history`, the restores, `watch`): nothing is read from or
saved to the OS keychain. Use it where a locked KWallet or Secret Service would pop an unlock
prompt, for example a sync run in a desktop session right before a game:

```sh
WAYSTONE_NO_KEYCHAIN=1 WAYSTONE_WEBDAV_PASSWORD_FILE=~/.config/waystone/webdav-password \
  waystone sync --target Lichii
```

The WebDAV password then comes from `WAYSTONE_WEBDAV_PASSWORD` or
`WAYSTONE_WEBDAV_PASSWORD_FILE`. Without either, a command asks for it only when run in a
terminal; otherwise it exits 1 naming the two variables. `logout` does nothing.

#### Automatic sync on a server: `waystone watch`

`waystone watch` runs until stopped: one full sync at start, then it pushes a source's saves
once they stopped changing for a few seconds. It never pulls (a running emulator could write
its in-memory save over a pulled one); run `waystone sync` for that. It follows edits to
`config.json` (for example `waystone source add`) without a restart, logs to stdout and to
`waystone.log`, and ignores the app's auto sync switch. For a Lichii source it follows only
the saves (`nand/user/save`) and the profiles file, so Lichii's logs and shader cache never
delay a push.

Nobody types anything, so the secrets come from the environment. Each variable also has a
`_FILE` form naming a file that holds the value (one trailing newline is ignored):

| Variable | Use |
|---|---|
| `WAYSTONE_WEBDAV_PASSWORD` | the WebDAV password, when the config has a username (every command reads it) |
| `WAYSTONE_NO_KEYCHAIN=1` | same as the global `--no-keychain`: never touch the OS keychain (every command) |

Without `--no-keychain`, a session already in the keychain is used first. On a server, pass
`--no-keychain` (a global flag, see [Without the keychain](#without-the-keychain)): a locked
Secret Service could wait forever on an unlock prompt.

Exit codes: 0 once stopped (SIGINT or SIGTERM stop it after the save being synced; a second
signal exits at once with 130), 1 when it cannot go on without help: no server configured, a
wrong WebDAV password, a WebDAV user without a password, an unreadable or empty `_FILE`.
An unreachable or failing server (no answer, HTTP 408, 429 or 5xx) is not an error: watch
retries, waiting longer each time (up to 10 minutes).

The app and `waystone watch` (and the writing commands: `sync`, `push`, `pull`, the restores)
share a lock file, `sync.lock` in the config folder, so they never write saves at the same
time. A command that finds it taken exits 1 and asks to try again; watch retries by itself.

A systemd user unit (`~/.config/systemd/user/waystone-watch.service`):

```ini
[Unit]
Description=Waystone automatic save sync

[Service]
ExecStart=/usr/bin/waystone watch --no-keychain
LoadCredential=waystone-webdav:/home/me/.config/waystone/webdav-password
Environment=WAYSTONE_WEBDAV_PASSWORD_FILE=%d/waystone-webdav
Restart=on-failure
RestartSec=30

[Install]
WantedBy=default.target
```

`systemctl --user enable --now waystone-watch`, then `journalctl --user -u waystone-watch -f`
to follow it. A user unit cannot wait for `network-online.target` (a system unit): watch waits
for the network itself. Run `loginctl enable-linger <user>` so it runs without a login session.

### Development

```sh
pnpm --dir app/ui install
cd app && cargo tauri dev        # the app, with the UI hot-reloaded
```

`cargo tauri` comes from `cargo install tauri-cli --version "^2" --locked`.
`pnpm --dir app/ui dev` previews the UI alone in a browser, on mock data; add `?mock=setup`
or `?mock=locked` to the URL to start on the setup wizard or the unlock screen.
`cargo clippy` and `cargo test` on the workspace need `app/ui/dist`: build it once with
`pnpm --dir app/ui build`.

## Quick start

### Self-host the backend (dufs on Dokploy)

```sh
# Deploy dufs WebDAV server via Dokploy (see deploy/README for full setup)
cd deploy && docker compose up -d
```

For a persistent Dokploy deployment: point a new Docker Compose service at
`deploy/docker-compose.yml`. Add a Traefik domain for HTTPS — dufs handles
WebDAV over plain HTTP; Dokploy/Traefik supplies TLS + Let's Encrypt.

### Initialize and sync

```sh
# Build
cargo build --workspace

# Connect to the server (checks the login, stores it)
cargo run -p waystone-app -- init --server http://localhost:5000 --user Kevin

# Push saves
cargo run -p waystone-app -- push --source ~/JKSV --adapter jksv --system switch

# Pull saves on another device
cargo run -p waystone-app -- pull --dest ~/JKSV-restore --adapter jksv --system switch
```

### Lichii (Switch emulator)

A `lichii` target points at Lichii's data dir (the one holding `nand/` and `keys/`) and
shares the Switch app's saves: run the Switch app once so it publishes its game names,
and close Lichii before a pull. A save the server has for a game with no save on this PC yet
is listed and pulled only when the game is in Lichii's game list (read from its game-list cache,
which Lichii keeps by default): open Lichii once after adding a game. In `config.json`, `titles`
optionally names title ids the console never published:

```json
{
  "name": "Lichii",
  "path": "/srv/appdata/lichii/data",
  "adapter": "lichii",
  "system": "switch",
  "titles": { "0100000000010000": "Super Mario Odyssey" }
}
```

```sh
cargo run -p waystone-app -- pull --dest /srv/appdata/lichii/data --adapter lichii --system switch
```

## Crates

Cargo workspace members: `core`, `desktop`, `app`, `ffi`, `sync`, `mobile`.

| Crate | Purpose |
|---|---|
| `core` | Pure Rust, no_std — model, packaging, conflict |
| `ffi` | C ABI wrapper (cbindgen) for Switch/3DS shells |
| `sync` | Shared sync orchestration (WebDav trait + push/pull) — used by desktop and mobile |
| `mobile` | UniFFI 0.32 Kotlin binding layer (Android) |
| `desktop` | Desktop library: config, sync runs, CLI commands |
| `app` | Tauri desktop app: GUI + CLI binary `waystone` |

## Release setup

Releases are built by `.github/workflows/release.yml` from a `vX.Y.Z` tag. The desktop updater
checks signed bundles against a public key built into the app, so a release needs a key pair
once:

```sh
cargo tauri signer generate -w ~/.tauri/waystone.key
gh secret set TAURI_SIGNING_PRIVATE_KEY < ~/.tauri/waystone.key
gh secret set TAURI_SIGNING_PRIVATE_KEY_PASSWORD   # the password chosen above
```

Then paste the public key (the content of `~/.tauri/waystone.key.pub`) into
`app/tauri.conf.json`, `plugins.updater.pubkey`. The release workflow stops while the secret is
missing or the pubkey is still the placeholder.

Back up the private key and its password outside this machine. If they are lost, installed
apps can no longer update: their users have to download a new installer by hand.

## Architecture

See [ARCHITECTURE.md](ARCHITECTURE.md) for the full design: data model,
canonical packaging, server data format, sync algorithm, adapter API, and the
phased roadmap.

## License

GPL-3.0-or-later. See [LICENSE](LICENSE).
