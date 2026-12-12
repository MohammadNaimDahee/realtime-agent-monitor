# Architecture decision records

Significant design decisions for FleetPerch, one file each, in the usual
Context / Decision / Consequences format. To change an accepted decision, add a new record with
the next number and mark the old one "Superseded by NNNN".

| # | Decision | Status |
|---|---|---|
| [0001](0001-rust-daemon-and-embedded-react-ui.md) | Rust daemon with an embedded React dashboard | Accepted |
| [0002](0002-deterministic-event-ids-and-idempotent-ingest.md) | Deterministic event IDs and idempotent ingest | Accepted |
| [0003](0003-local-only-security-model.md) | Local-only security model: 127.0.0.1, Host/Origin checks, per-install token | Accepted; token handling superseded by 0009 |
| [0004](0004-approvals-via-blocking-hooks-fail-open.md) | Dashboard approvals through blocking hooks that fail open | Accepted |
| [0005](0005-macos-notifications-via-osascript.md) | macOS desktop notifications through osascript | Accepted |
| [0006](0006-opt-in-remote-notification-channels.md) | Opt-in remote notification channels | Accepted |
| [0007](0007-opencode-plugin-and-readonly-db-import.md) | OpenCode through a plugin plus a read-only database import | Accepted |
| [0008](0008-cursor-observe-only-hooks-and-aider-project-logs.md) | Cursor through observe-only hooks; Aider through per-project history files | Accepted |
| [0009](0009-dashboard-cookie-auth.md) | Authenticate every data request; the dashboard signs in with a one-time link and a cookie | Accepted |
| [0010](0010-phone-access.md) | Phone access: opt-in TLS listener on the local network, QR pairing, per-device keys | Proposed |
