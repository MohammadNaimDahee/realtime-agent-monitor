# FleetPerch desktop app (preview)

The FleetPerch dashboard in its own window, with a tray icon, built with [Tauri 2](https://v2.tauri.app/).

- **Tray menu:** Open dashboard, Pause notifications (the monitor's own desktop notification switch), Quit FleetPerch.
- **Single instance:** launching it again brings the open window forward.
- **Closing the window** keeps the app and the monitor running in the tray. On macOS, clicking the Dock icon brings the window back.

## How it works

The app does not contain its own copy of the monitor. It ships the `fleetperch` CLI as a Tauri [sidecar](https://v2.tauri.app/develop/sidecar/) and drives it with the same commands you use in a terminal:

1. On launch it reads `daemon.json` in the data directory (`$FLEETPERCH_HOME` or `~/.fleetperch`). If a monitor answers there, the app attaches to it.
2. Otherwise it runs `fleetperch start --detach --no-open` and waits until the monitor answers.
3. The window moves from a bundled "Starting…" page to `http://127.0.0.1:<port>/`, the dashboard the monitor serves.
4. **Quit** stops the monitor only if the app started it. A monitor you started from a terminal keeps running.

So the app, the CLI and `fleetperch tui` always share one monitor, one database and one set of settings. Running the daemon in-process instead would need the `fleetperch` crate split into a library, and two monitors could then fight over the same data directory.

## Security

- The dashboard is served by the local monitor and loaded as a remote page. It gets **no Tauri capability**: `capabilities/shell-page.json` grants nothing and lists no remote URLs, so the dashboard cannot call Tauri IPC. No shell, fs or opener plugins are included.
- Navigation is limited to the bundled start page and `http://127.0.0.1:<port>`. Any other `http(s)` link opens in your default browser.
- The monitor's own protections still apply: Host and Origin checks, and the per-install token for every change.

## Build

Requirements: Rust (stable, 1.92 or newer), plus the [Tauri system dependencies](https://v2.tauri.app/start/prerequisites/) for your OS (WebKitGTK on Linux, WebView2 on Windows, nothing extra on macOS). Building the dashboard UI first (`pnpm -C ui build`) makes the sidecar serve the real dashboard.

```sh
# 1. Build the CLI and copy it to desktop/binaries/fleetperch-<target-triple>
desktop/scripts/prepare-sidecar.sh            # add --release for a release build

# 2. Run the app
cd desktop
cargo run

# 3. Or build installers (.app/.dmg, .msi/.exe, .deb/.AppImage) with the Tauri CLI
cargo install tauri-cli --version "^2" --locked
desktop/scripts/prepare-sidecar.sh --release
cd desktop && cargo tauri build
```

On Windows, run the script from Git Bash, or copy `target\release\fleetperch.exe` by hand to `desktop\binaries\fleetperch-x86_64-pc-windows-msvc.exe`.

To try it against demo data instead of your real monitor, start a scratch monitor and point the app at its data directory:

```sh
python3 scripts/demo/generate.py /tmp/fp-demo
CLAUDE_CONFIG_DIR=/tmp/fp-demo/claude CODEX_HOME=/tmp/fp-demo/codex \
  cargo run -p fleetperch -- --data-dir /tmp/fp-demo/data start -d --port 7498
FLEETPERCH_HOME=/tmp/fp-demo/data cargo run --manifest-path desktop/Cargo.toml
```

This crate is not a member of the main Cargo workspace (it is listed in the root `exclude` and has its own `[workspace]`), so `cargo build` and CI at the repository root never need webview libraries.

## Icons

`icons/` was generated from `crates/fleetperch/assets/icon-256.png`. For sharper large icons, regenerate the full set from a 1024 px source with `cargo tauri icon <source.png>`.

## Status and known gaps

- Verified: `cargo clippy --all-targets -- -D warnings` and `cargo test` on macOS (Apple silicon). Not yet run as a window on Linux or Windows. The macOS arm64 bundle builds with `cargo tauri build` and is ad-hoc signed; not yet Developer ID signed or notarized.
- Links that the dashboard opens in a new window (`target="_blank"`) are not yet routed to the browser.
- The tray uses the full-colour app icon; a monochrome macOS menu-bar (template) icon would look more native.
- Released by `.github/workflows/desktop.yml` (not dist): each `v*` tag attaches `.dmg` (arm64, x64), `.msi`/`-setup.exe` and `.AppImage`/`.deb` to the GitHub Release. macOS builds are ad-hoc signed until a Developer ID certificate exists; see "Desktop app" in `RELEASING.md` for the first-launch step and how to enable signing.
