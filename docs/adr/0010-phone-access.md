# 10. Opt-in phone access: a second, TLS-only LAN listener with paired, least-privilege devices

- Status: Proposed
- Date: 2026-12-13
- Amends: [0003](0003-local-only-security-model.md) (adds a second listener; the `127.0.0.1`
  listener and its rules do not change) and [0009](0009-dashboard-cookie-auth.md) (adds a
  device credential that is accepted only on the new listener)

## Context

Users want to glance at their agents and answer approvals from their phone while they are away
from the keyboard, first in the phone's browser and later in a React Native (Expo) companion
app. ADR 0003 deliberately made that impossible: the server binds to `127.0.0.1`, and ADR 0009
authenticates every data request with a token or cookie that only the local machine can obtain.
There is no central server, so the phone must talk to the user's own computer directly over the
local network. That network is not trusted: home Wi-Fi is shared with guests and IoT devices,
and a laptop also joins office and café Wi-Fi, which use the same private address ranges.

The hard constraint is the browser. A phone browser cannot pin a certificate, and no public CA
will issue one for `192.168.x.x` or `*.local`. Each option has a cost:

| Option | Passive sniffer on the Wi-Fi | Active attacker (ARP spoofing, evil twin) | UX |
|---|---|---|---|
| Plain HTTP and a strong credential | reads everything, steals the cookie | full control | best |
| Self-signed TLS, accept the warning (trust on first use) | sees only metadata | wins only if the user clicks through *their* warning, at pairing or later | one warning per host (Safari), periodically again (Chrome) |
| A local CA the user installs on the phone | sees only metadata | blocked | poor: iOS needs a profile plus a trust switch; a leaked CA key lets an attacker intercept *any* site on the phone unless name constraints are honoured |
| A real certificate for the user's own domain | n/a | n/a | needs DNS and a public endpoint: excluded (no central server) |

Plain HTTP also cannot be patched up with in-page encryption: `http://192.168.x.x` is not a
secure context, so `crypto.subtle` is unavailable, and the script itself could be altered on the
way. A native app can pin the server key, so it gets strong protection from the same listener.

## Decision

### Off by default; the loopback listener does not change

- A setting **"Allow phone access"**, off by default, stored as `phone` in the settings table
  (`{ enabled, port, interfaces, tailscale, mdns }`). Turning it on or off from the dashboard
  or the CLI starts or stops a second listener at runtime; no restart is needed. The setting
  persists, so the login service brings the listener back after a reboot.
- The `127.0.0.1:7420` listener keeps its Host/Origin rules, token, cookie and every route
  exactly as before. It gains only the management endpoints under `/api/phone/*` (local-only).

### The LAN listener

- **Address:** binds `0.0.0.0:<port>`, IPv4 only, default port **7421**. A fixed port is
  required because cookies, browser certificate exceptions and the native app are all keyed by
  host and port. If the port is in use, the listener stays off and `status`, `doctor` and the
  panel say why. We never fall back to a random port.
- **Connection filter, before the TLS handshake:** the peer address must be private
  (`10/8`, `172.16/12`, `192.168/16`) or link-local (`169.254/16`). `100.64/10` (Tailscale/CGNAT)
  is accepted only when the separate `tailscale` toggle is on *and* the connection arrived on a
  local address in `100.64/10`. The local address the client connected to must belong to a
  selected interface: by default the interface(s) that look like Wi-Fi or Ethernet. The choice
  is stored by interface name (for example `en0`), so DHCP address changes need nothing.
  Docker, VM and WSL bridges are excluded unless chosen explicitly. Any other connection is
  closed without a response.
- **Limits:** at most 32 concurrent connections, a 10 s TLS handshake timeout and a 10 s HTTP
  header read timeout. Graceful shutdown happens on disable and on daemon stop.
- **Implementation:** a hand-written accept loop: `tokio::net::TcpListener`, then
  `tokio_rustls::TlsAcceptor`, then `hyper_util::server::conn::auto::Builder`, serving
  `serve_connection_with_upgrades` for WebSockets. Before TLS starts, the loop knows the peer
  and local addresses, so it can filter connections and attach them as a `ConnMeta` request
  extension. rustls is limited to TLS 1.3 and uses the aws-lc-rs provider, which `reqwest`
  already compiles in. We chose this over `axum-server` because of where filtering happens and
  because `tokio-rustls` and `hyper-util` are already in `Cargo.lock`.
- **The router:** `server::router(state, Listener::Loopback | Listener::Lan)` builds the same
  routes with the guard variant fixed per listener. The LAN guard fails closed when `ConnMeta`
  is missing.

### TLS and the certificate

- On first enable, the daemon generates an ECDSA P-256 key pair with `rcgen` and stores it in
  `phone/tls-key.pem` (mode 0600). It also writes a self-signed certificate, `phone/tls-cert.pem`,
  valid for 397 days, with the `serverAuth` EKU. Its SANs are the current private IPs plus
  `<hostname>.local`.
- The certificate is re-issued with **the same key** 30 days before it expires. Clients pin the
  **SHA-256 of the SubjectPublicKeyInfo** (SPKI), so the pin survives renewal. Browsers ask the
  user to accept the warning again after a renewal, about once a year.
- `fleetperch phone reset-cert` creates a new key. That invalidates every app pin and every
  browser exception, so paired devices must pair again.
- **Browser MVP: self-signed TLS, accept the warning once (TOFU).** The pairing panel shows the
  certificate fingerprint grouped for reading, so a careful user can compare it with the one
  the phone's warning page shows. The docs and the panel say plainly: "You will see one
  warning when you first connect. A warning at any other time means stop."
- **Native app: certificate pinning, no TOFU.** The QR code carries the SPKI pin, and the app
  accepts the server only if the key matches, whatever the CA or hostname. That needs a small
  Expo native module, because a custom trust decision cannot be made from JavaScript. The
  module covers both `fetch` and WebSocket.
- **Upgrade path, not in the MVP:** when the Tailscale toggle is on and `tailscale cert` is
  available, the daemon can serve a publicly trusted `*.ts.net` certificate, which removes the
  browser warning. That host name appears in public CT logs, so it stays opt-in.

### Devices and credentials

- Each paired phone gets its own credential, `fpd_<id>.<secret>`: `id` is 8 random bytes
  (public, used for lookup) and `secret` is 32 random bytes. The daemon stores only
  `sha256(secret)` and compares in constant time. A fast hash is enough because the secret is
  256 random bits. Records live in `phone/devices.json` (0600, atomic write):
  `id, label, kind (browser|app), secret_sha256, created_ms, last_seen_ms, last_ip, user_agent
  (truncated to 160 characters, control characters stripped), paired_via (qr|code)`. At most 20
  devices.
- The daemon keeps devices in memory and writes them to disk on every change. It updates
  `last_seen` in memory and flushes it at most every 5 minutes and at shutdown, so requests
  cause no disk writes.
- **Browser:** the cookie
  `__Host-fleetperch_dev=<credential>; Path=/; Secure; HttpOnly; SameSite=Strict; Max-Age=34560000`.
  The `__Host-` prefix forbids `Domain` and requires `Secure`, which HTTPS makes possible.
  **App:** `Authorization: Bearer <credential>` on HTTP requests and on the WebSocket upgrade.
- **Separation:** the LAN listener accepts **only** device credentials. The hook token and the
  `ui-secret` cookie are refused there, so a leaked local credential cannot be used from the
  network. The loopback listener refuses device credentials.
- **Revocation:** removing a device makes its next request answer 401. Revocation also bumps an
  epoch on a `tokio::sync::watch` channel, and every WebSocket opened by that device closes
  itself. Devices unused for 90 days expire. Disabling phone access keeps the devices, so
  enabling it again restores them. "Forget all devices" removes them.

### Pairing

- Only the computer can start pairing: `POST /api/phone/pairing`, local-only. It creates one
  ticket in memory; a new ticket replaces the previous one. A ticket holds a 256-bit secret, a
  6-digit code from the OS RNG, a 120 s expiry, 5 attempts and a single use.
- **QR (main method).** The QR encodes
  `https://<lan-ip>:<port>/pair#k=<secret>&fp=<spki-sha256-b64url>&v=1`. The secret travels in
  the fragment, so it is never sent in a request line, never stored in history as a query and
  never consumed by link prefetchers. The `/pair` page reads the fragment, asks for an
  optional device name, sends `POST /api/pair/redeem` with `{ k, label, mode: "cookie" }`, then
  removes the fragment with `history.replaceState`. The browser ignores `fp`; the app scans the
  same QR code in-app and uses `fp` as its pin with `mode: "bearer"`. One QR code serves both.
- **6-digit code (fallback).** The phone opens `https://<lan-ip>:<port>/`, which shows a code
  form when the browser is not signed in, and sends `POST /api/pair/code { code, label }`.
  Five wrong codes burn the ticket, and the computer must make a new one. On top of that, the
  pairing endpoints allow at most 5 failed attempts per peer IP per minute and 20 per minute in
  total. Because a code is short and can be read over a shoulder, a code redemption
  **creates the device as pending**: the computer's dashboard asks "Allow *iPhone · Safari*
  from 192.168.1.42?" and the credential works only after Allow. A QR redemption becomes
  active at once.
- Every new device raises a dashboard toast with a Revoke button and appears in Settings, so a
  device the user did not pair is visible.

### What a phone may do (least privilege)

The LAN guard uses its own **allow-list**. Anything not listed is refused with 403, so new
endpoints are closed to phones until someone adds them on purpose:

- **Public on LAN** (after the connection filter and Host check): the page and its assets,
  `GET /pair`, `POST /api/pair/redeem` and `POST /api/pair/code`.
- **Device, read:** sessions, session, events, summary, tools, export, event, attention,
  search, usage, activity, recent events, agents, subagent counts, `GET /api/settings`,
  `GET /api/settings/project`, approvals, `GET /api/health`, `/api/auth/check`, `/api/whoami`,
  and `/ws`.
- **Device, act:** `POST /api/attention/{id}/{action}`, `POST /api/attention/dismiss-all`,
  `POST /api/approvals/{id}` with **one-time decisions only** (`allow`, `deny`, `answer`; a
  `rule` field, which would write a lasting permission rule into the agent's settings, is
  refused with 403), and `POST /api/phone/me/forget` (the device revokes itself).
- **Refused for devices:** `/auth` and `/api/auth/link`, shutdown, approval settings,
  notification settings and test, remote notification channels (read and write), scope changes
  and purge, hooks, ingest, OTLP (`/v1/*`), and all `/api/phone/*` management endpoints.

### Host, Origin and the browser

- On the LAN listener, `Host` must equal `<local address of this TCP connection>:<port>`, or
  `<mdns-name>.local:<port>` when mDNS is on. Loopback names are refused. A present `Origin`
  must be `https://` plus the same value. Responses never carry CORS headers. Pages carry
  `X-Frame-Options: DENY`, `Cache-Control: no-store` and `Referrer-Policy: no-referrer`.
- `GET /api/whoami` returns `{ kind: "local" | "device", device?: { id, label } }`. The
  dashboard uses it to hide what a phone cannot do (Settings, purge, mute, remote channels,
  "remember this rule") and to show the pairing form, instead of the `fleetperch open` text,
  when a phone is signed out.

### CLI and diagnostics

- `fleetperch phone status | enable [--port N] [--interface NAME|auto] [--tailscale] |
  disable | pair | devices | revoke <id|label> | forget-all | reset-cert`. `pair` prints the QR
  code in the terminal (Unicode half blocks), the URL and the code. When the daemon runs, the
  CLI talks to it through the local API with the token. When it does not, the CLI changes the
  stored settings and says the change applies on the next start.
- `fleetperch status` shows `Phone access: on, https://192.168.1.23:7421 (3 devices)` or
  `off`. `fleetperch doctor` checks that the listener is bound, which interfaces and addresses
  it serves, the certificate's expiry and fingerprint, and the firewall (read-only): the macOS
  application firewall state, the Windows firewall profile, `ufw` on Linux.

### Dependencies

All licenses pass `deny.toml`. New crates: `rcgen` 0.14 (MIT OR Apache-2.0;
`default-features = false`, features `aws_lc_rs` and `pem`) with `yasna` (MIT OR Apache-2.0)
and `pem` (MIT); `qrcode` 0.15 (MIT OR Apache-2.0; `default-features = false`, feature `svg`;
no dependencies; its SVG renderer serves the dashboard through
`GET /api/phone/pairing/qr.svg`, shown as an `<img>`, and its Unicode renderer serves the CLI,
so the UI gains no dependency); `if-addrs` 0.16 (MIT OR BSD-3-Clause) to list interfaces.
`rustls`, `tokio-rustls`, `hyper-util` and `aws-lc-rs` are already in the tree. mDNS, when it
comes, uses `mdns-sd` (Apache-2.0 OR MIT).

### Out of scope

Push notifications (ntfy stays the push path; a later ntfy message can carry a `click` URL
`https://<lan-ip>:7421/#/inbox?attention=<id>` for the browser, or `fleetperch://attention/<id>`
for the app, opt-in because it tells the ntfy server a LAN address), access from outside the
local network or the tailnet, IPv6, mDNS in the MVP, and the native app itself.

## Consequences

- A phone on the same network can watch agents and answer one-time approvals. It cannot change
  settings, delete data, read notification credentials, inject events or stop the daemon.
- **Residual browser risk (accepted, documented):** an active attacker on the same network who
  intercepts the *first* connection, and whose certificate warning the user clicks through,
  gets the pairing secret and so a device credential. They can then read transcripts and answer
  waiting prompts once each until the device is revoked. The same applies to any later
  connection where the user clicks through a new warning. Chrome may ask again periodically for
  the genuine certificate too, which blurs the "a second warning means stop" rule. A passive
  sniffer learns only metadata. The native app pins the key and does not have this risk.
- If the computer's IP address changes, a browser sees a new host: a new warning, and its
  cookie is not sent, so the user pairs again. The old device entry ages out after 90 days.
  mDNS names (later) and DHCP reservations (documented) reduce this.
- With phone access on, a TCP port is open on the LAN. Turning it on can trigger the macOS
  application-firewall or Windows Defender Firewall prompt, and macOS may ask again after an
  upgrade changes the binary's signature. On café Wi-Fi, other guests can see that FleetPerch
  runs, because the page is public and they share the private ranges, but they cannot pair
  without a ticket that only the computer can create.
- The guard has two variants and an explicit phone allow-list, with a test that classifies
  every route of the router so no route is left unclassified.
- The dashboard needs a mobile layout. It currently has a fixed 240 px sidebar and almost no
  responsive classes.
