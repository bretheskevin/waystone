# Waystone

Cross-platform game-save sync tool. Back up and share saves across Nintendo
Switch, Android, and 3DS — spanning emulator saves (mGBA, TWiLight++) and
native installed-game saves. Self-hosted backend, mandatory client-side E2EE,
open source.

## Platform & source matrix

| Platform | Native saves | mGBA saves | TWiLight++ saves |
|---|---|---|---|
| Nintendo Switch | ✓ (jksv) | — | — |
| 3DS | ✓ (jksv) | — | Planned (M4) |
| Android | Planned (M3) | ✓ (M3) | — |
| Desktop CLI | ✓ via jksv layout | ✓ | — |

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

Download the binary for your platform from the latest GitHub Release:

| Platform | Asset |
|---|---|
| macOS (Apple silicon) | `waystone-desktop-aarch64-apple-darwin` |
| macOS (Intel) | `waystone-desktop-x86_64-apple-darwin` |
| Linux (x86_64) | `waystone-desktop-x86_64-unknown-linux-gnu` |
| Windows (x86_64) | `waystone-desktop-x86_64-pc-windows-msvc.exe` |

```sh
mv ./waystone-desktop-aarch64-apple-darwin ./waystone && chmod +x ./waystone
# macOS binaries are unsigned: clear the quarantine flag once
xattr -d com.apple.quarantine ./waystone
./waystone tui
```

- The vault session is kept in the OS keychain. On Linux this needs a Secret Service provider
  (GNOME Keyring or KWallet); without one the app prompts on every run.
- Update in place with `waystone update`, or TUI Settings -> Check for updates.
- Logs: `waystone.log` (rotated at 256 KiB) in the Waystone config directory.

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

# Initialize vault (one-time per server)
cargo run -p waystone-desktop -- init --server http://localhost:5000

# Push saves
cargo run -p waystone-desktop -- push --source ~/JKSV --adapter jksv --system switch

# Pull saves on another device
cargo run -p waystone-desktop -- pull --dest ~/JKSV-restore --adapter jksv --system switch
```

### Lichii (Switch emulator)

A `lichii` target points at Lichii's data dir (the one holding `nand/` and `keys/`) and
shares the Switch app's saves: run the Switch app once so it publishes its game names,
and close Lichii before a pull. In `config.json`, `titles` optionally names title ids the
console never published:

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
cargo run -p waystone-desktop -- pull --dest /srv/appdata/lichii/data --adapter lichii --system switch
```

## Crates

Cargo workspace members: `core`, `desktop`, `ffi`, `sync`, `mobile`.

| Crate | Purpose |
|---|---|
| `core` | Pure Rust, no_std — model, crypto, packaging, conflict |
| `ffi` | C ABI wrapper (cbindgen) for Switch/3DS shells |
| `sync` | Shared sync orchestration (WebDav trait + push/pull) — used by desktop and mobile |
| `mobile` | UniFFI 0.32 Kotlin binding layer (Android) |
| `desktop` | CLI/TUI shell (reqwest + ratatui) |

## Architecture

See [ARCHITECTURE.md](ARCHITECTURE.md) for the full design: data model,
canonical packaging, E2EE key hierarchy, sync algorithm, adapter API, and the
phased roadmap.

## License

GPL-3.0-or-later. See [LICENSE](LICENSE).
