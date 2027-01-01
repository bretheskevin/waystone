# Contributing to Waystone

## Workspace layout

```
core/        Pure-logic library: model, canonical ZIP, sha256, path slugs, conflict engine, adapters.
             No I/O of any kind — bytes in, decisions out. Compiles to any target.
desktop/     Desktop library: config, filesystem I/O, WebDAV client, sync runs, CLI commands.
app/         Tauri desktop app (binary `waystone`: GUI without arguments, CLI with them).
app/ui/      The app's React + TypeScript frontend (pnpm, Vite, Tailwind, shadcn/ui).
deploy/      Docker Compose for the dufs WebDAV backend.
design/      Shared design-system tokens (tokens.json). Consumed/ported by each shell.
docs/        Internal knowledge base (ephemeral specs, plans). Not user-facing.
```

Console and mobile shells (M2–M4) will live in `switch/`, `android/`, `3ds/`
when they land. Each requires its own toolchain — see below.

## Building and testing

The Rust crates use the standard Rust toolchain. The desktop app also needs
Node 22 with pnpm 10 for its frontend, the Tauri CLI
(`cargo install tauri-cli --version "^2" --locked`) and, on Linux, the webview
libraries (`libwebkit2gtk-4.1-dev libgtk-3-dev librsvg2-dev
libayatana-appindicator3-dev libssl-dev`, plus `libdbus-1-dev pkg-config` for
the keychain).

Tauri embeds `app/ui/dist` at compile time, so build the frontend before any
workspace build, clippy or test:

```sh
pnpm --dir app/ui install
pnpm --dir app/ui build

# Frontend checks
pnpm --dir app/ui lint
pnpm --dir app/ui test

# Run the app with the UI hot-reloaded
cd app && cargo tauri dev

# Build everything
cargo build --workspace

# Run all tests
cargo test --workspace

# Lint
cargo clippy --workspace
```

All CI gates must pass before a PR is merged.

## Golden test vectors

`core/tests/golden_vectors.rs` encodes byte-exact behavior for the canonical
ZIP format, sha256 hashing, and the path slug rule. The expected values are
hardcoded — not derived at test time.

**These vectors are the cross-platform determinism contract.** Every future
platform shell (Switch, Android, 3DS) must produce identical output for the
same inputs. Never change a vector without a deliberate, tracked spec update
and simultaneous updates to all shell test suites.

## Code style

- **Keep comments minimal.** Only explain non-standard patterns — never restate
  what the code does.
- TDD: write a failing test first, then implement. No production code without a
  failing test.
- The `core` crate must stay I/O-free. No filesystem, no networking, no `std::fs`,
  no `tokio`. Bytes in, decisions out.
- Use `cargo fmt` before committing. A **pre-commit** hook enforces this: enable
  it once per clone with `git config core.hooksPath .githooks` and it will block
  any commit that is not `cargo fmt --all --check` clean.
- A **pre-push** hook runs the full gate — `cargo fmt --all --check`, a
  build of `app/ui` when `app/ui/dist` is missing, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test
  --workspace`, and (when Docker and the `waystone-switch` image are present) a
  Switch cross-compile/link — and blocks the push on any failure. When Docker or
  the image is absent the Switch step is skipped with a loud warning; the rest
  still runs. The same `git config core.hooksPath .githooks` enable step covers
  both hooks. Bypass for a single push (not recommended): `git push --no-verify`.

## Console and mobile toolchains

The platform shells (M2–M4) each require toolchains outside the standard Rust
ecosystem:

| Shell | Toolchain |
|---|---|
| Switch (M2) | devkitPro + libnx; optionally `aarch64-switch-rs` / `cargo-nx` |
| Android (M3) | Android NDK + Kotlin; UniFFI for Rust↔Kotlin bindings |
| 3DS (M4) | devkitARM + libctru; optionally `ctru-rs` / `cargo-3ds` |

These shells are not part of the Cargo workspace and will have their own build
scripts. Desktop contributors do not need any of these installed.
