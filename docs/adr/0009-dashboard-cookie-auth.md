# 9. Authenticate every data request; the dashboard signs in with a one-time link and a cookie

- Status: Accepted
- Date: 2026-12-11
- Supersedes: the token-in-`<meta>` part of [0003](0003-local-only-security-model.md)

## Context

ADR 0003 required the token only on non-GET requests and put it into the served `index.html`.
The Host and Origin checks stop web pages, but not non-browser clients on the same machine: a
Docker container (through `host.docker.internal`), another OS user, or any process that can open
a TCP connection to `127.0.0.1` can send `Host: 127.0.0.1:7420` and no `Origin`. Such a client
could `GET /` to read the token, then read every transcript through `GET /api/*` and answer
Claude Code permission prompts. Binding to `127.0.0.1` does not make the port private to one
user.

## Decision

- **Credential on every data request.** The guard requires either the token header
  (`x-fleetperch-token`) or the dashboard cookie on all of `/api/*`, reads included, on `/ws`,
  and on every non-GET request. Public without a credential: the page (`index.html`, now served
  as built, with no secret), its static assets, `GET /auth` and `GET /api/health` (name, version
  and port only; `status`, `start` and the desktop app probe it before they know the data
  directory). `/v1/*` (OTLP) keeps its header-token rule. Host and Origin checks are unchanged
  and still run first.
- **Programs** (hooks, CLI, TUI, `fleetperch run`, the OpenCode plugin, OTLP exporters) keep
  using the token header, read from the 0600 `token` file.
- **Browsers never see the token.** `POST /api/auth/link` (token header only; a cookie is not
  enough) returns a one-time path `/auth?k=<nonce>`: 256 random bits, single use, valid for two
  minutes, kept in memory (at most 32 outstanding; the oldest is dropped). `GET /auth` redeems it,
  sets the cookie and answers `303` to `/` or to a `next` path that must be a same-origin path
  (starts with `/`, not `//`, no backslash, visible ASCII only). A bad or used link gets a small
  static page saying to run `fleetperch open`, and no cookie. Responses carry
  `Referrer-Policy: no-referrer` and `Cache-Control: no-store`.
- **The cookie** is `fleetperch_ui_<port>=<ui-secret>; Path=/; Max-Age=34560000; HttpOnly;
  SameSite=Strict` (no `Secure`: the origin is plain `http://127.0.0.1`). Its value is a separate
  per-install secret (32 random bytes, hex) in `ui-secret`, created 0600 next to `token`, so
  cookies survive daemon restarts and the hook token never reaches a browser. The port is in the
  name because browsers share cookies across all ports of a host.
- `fleetperch open` (and `fleetperch start` in the foreground, which mints the nonce in-process)
  opens the link; `--print` prints it. The desktop app asks for a link with the token and
  navigates its webview there.
- Tokens, cookie values and nonces are compared in constant time.
- The dashboard shows a full-page "Open FleetPerch with `fleetperch open`" message on any 401
  (from a fetch, or from `/api/auth/check` after its WebSocket closes, since browsers hide the
  handshake status).

## Consequences

- A process that cannot read the data directory (a container, another OS user) gets no data and
  cannot act, even though it can reach the port.
- Cookie-authorized POSTs rely on the Origin check plus `SameSite=Strict` against CSRF, as the
  token-in-page design relied on the Origin check before.
- Users must sign each browser in once with `fleetperch open`; existing open tabs stop working
  after the upgrade until they do. Bookmarks keep working afterwards for about 400 days.
- Deleting `ui-secret` and restarting signs every browser out.
- Residual risk: any server on `127.0.0.1` at another port receives the cookie if the user's
  browser visits it (cookies ignore ports). Only a local process can listen there, and processes
  running as the same user can read the data directory anyway.
- `/api/health` stays readable without a credential; it reveals that FleetPerch runs and its
  version, nothing about the user's agents.
