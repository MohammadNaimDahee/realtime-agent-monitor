---
name: event-schema-change
description: Safe procedure for changing FleetPerch's normalized Session/Event schema or the SQLite schema, for example adding an event kind or field, renaming something, or changing the payload shape. Use it before touching crates/fleetperch-core event types or the database migrations.
---

# Change the event or database schema

The normalized schema is FleetPerch's public contract. The UI, every adapter, the rules engine, exports and third-party adapters (through JSON Schema) depend on it, and users have existing databases. Treat every change like an API change.

## Rules
- **The Rust types in `crates/fleetperch-core` are the single source of truth.** TypeScript (`ts-rs`) and JSON Schema (`schemars`) are generated from them. Never hand-edit the generated files.
- **Prefer additive changes:** a new optional field or a new event kind. Avoid renames and removals. If one is unavoidable, support the old shape for reading for at least one minor version.
- Event payloads are stored as JSON. Readers must tolerate missing or unknown fields (`#[serde(default)]`, no `deny_unknown_fields` on stored data).
- Bump `SCHEMA_VERSION` whenever the JSON Schema changes, and note it in the changelog.

## Steps
1. Ask the **`architect`** agent whether the change is the right abstraction when it adds a new concept (a new kind or a new relationship).
2. Edit the types in `crates/fleetperch-core/src/schema/`, with doc comments on every field (they flow into the JSON Schema and the docs).
3. **Database:** add a new numbered migration in `crates/fleetperch-core/migrations/`. Never edit a migration that has already shipped. Migrations must be forward-only, transactional and fast on a 1 GB database (create indexes in the migration; avoid rewriting whole tables where you can).
4. Update the FTS indexing if the new text should be searchable.
5. Regenerate the TypeScript and JSON Schema (`cargo test -p fleetperch-core --features export-types`, or whatever command the repo defines), and commit the outputs.
6. Update the adapters that can produce the new data, the rules engine if rules can match it, the UI rendering for the new kind (including a fallback for unknown kinds), and exports.
7. **Tests:** a migration test (old-version DB fixture → migrate → read), serde round-trip tests, refreshed adapter snapshots, and the UI rendering test.
8. **Docs:** the schema reference page in `site/` and the changelog entry.

## Checklist before merging
- [ ] Old databases open and migrate without data loss
- [ ] Generated TS and JSON Schema are committed and match
- [ ] UI handles both unknown kinds and missing fields gracefully
- [ ] `SCHEMA_VERSION` is bumped if the contract changed
- [ ] The `code-reviewer` agent has run on the diff
