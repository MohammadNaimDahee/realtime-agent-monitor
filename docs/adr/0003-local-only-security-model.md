# 3. Local-only security model: 127.0.0.1, Host/Origin checks and a per-install token

- Status: Accepted; the token rules are superseded by [0009](0009-dashboard-cookie-auth.md)
- Date: 2026-12-10

## Context

The daemon holds everything the user's agents did, and some endpoints change state (answer a
permission prompt, change settings, delete data, stop the daemon). Any web page the user visits
can send requests to `127.0.0.1`, and DNS rebinding can make a foreign hostname resolve to it.
There is no account and no central server.

## Decision

- The server binds to `127.0.0.1` only (default port 7420).
- A middleware (`guard` in `crates/fleetperch/src/server.rs`) runs on every request:
  - the `Host` header must be exactly `127.0.0.1:<port>`, `localhost:<port>` or `[::1]:<port>`
    (stops DNS rebinding);
  - when an `Origin` header is present it must be `http://` plus one of those hosts (stops
    cross-site requests, including WebSocket upgrades);
  - every non-GET request must carry the per-install token in `x-fleetperch-token`
    (superseded: ADR 0009 requires a credential on all data requests, GET included).
- The token is 24 random bytes (hex), created on first run as `token` in the data dir with mode
  0600. The daemon injects it into the dashboard's `index.html` as a `<meta>` tag, which only a
  same-origin page can read. Hooks read it from the file. (Superseded: non-browser local clients
  could read the page too. ADR 0009 removes the token from the page; browsers sign in with a
  one-time link and an HttpOnly cookie.)
- The dashboard page is sent with `X-Frame-Options: DENY` and `Cache-Control: no-store`.
- Secrets are redacted before anything is stored, broadcast or notified.

## Consequences

- Other machines on the network cannot reach the dashboard, and other web pages cannot read data
  through rebinding or change anything.
- Any local process running as the same user can read the token file. That is accepted: such a
  process can read the agents' own logs anyway.
- Reaching the dashboard from a phone or another computer is not possible without a separate,
  deliberate design. The opt-in outbound channels of ADR 0006 open no inbound port.
