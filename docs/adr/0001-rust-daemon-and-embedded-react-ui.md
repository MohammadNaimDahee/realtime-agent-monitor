# 1. Rust daemon with an embedded React dashboard

- Status: Accepted
- Date: 2026-12-10

## Context

FleetPerch runs on each user's own machine, including people who are not developers. It has to
watch agent log files, receive hook calls that must return within milliseconds, store events in
SQLite, push them to a browser in real time, and ship as one easy download for macOS, Linux and
Windows. A Node/Next.js backend would need a runtime on the user's machine and a heavier install.

## Decision

- One Rust binary, `fleetperch`, is both the daemon and the CLI (`crates/fleetperch`): Axum +
  Tokio for HTTP and WebSocket, `rusqlite` (bundled, WAL, FTS5) for storage, `notify` for file
  watching, `clap` for the CLI. `fleetperch hook <agent>` is the same binary, so hooks need no
  extra runtime.
- Domain logic lives in libraries: `fleetperch-core` (event schema, store, rules, redaction) and
  `fleetperch-adapters` (one module per agent). The binary wires them together.
- The dashboard is React + Vite + TypeScript (strict) + Tailwind in `ui/`. `pnpm -C ui build`
  writes `ui/dist`, which `rust-embed` compiles into the binary (`crates/fleetperch/src/ui.rs`);
  the daemon serves it with an SPA fallback.
- SQLite is never used on the async runtime directly: handlers go through `spawn_blocking`
  (`with_store`), and the tailer ingests each read as one batch in one transaction.

## Consequences

- One self-contained download (cargo-dist, Homebrew, installers); no Node on users' machines.
- The UI must be built before a release build of the binary, or the daemon serves a placeholder
  page explaining how to build it.
- The Rust types are the source of truth for the API; the UI's TypeScript types follow them.
- A desktop app (Tauri) can later reuse `ui/` and the core crates unchanged.
