---
name: release
description: Release checklist for FleetPerch: versioning, changelog, cargo-dist builds, Homebrew/winget/npm channels, site and llms.txt updates, and announcement. Use it when preparing or cutting a release. It never publishes without the user's explicit confirmation.
---

# Cut a release

**Never push tags, publish packages or create releases without the user explicitly confirming the version and the channels in this conversation.**

## 1. Readiness
- The `main` branch is green in CI (fmt, clippy, tests, `cargo deny`, UI checks).
- The **`verify-fleetperch`** skill has passed on macOS. Ask the user whether Linux and Windows smoke tests are needed.
- No open Critical or High findings from the `code-reviewer` or `security-auditor` agents on changes since the last release.
- Database migrations have been tested from the previous release's database.

## 2. Version and changelog
- Semver: an adapter fix is a patch, a new agent or feature is a minor, and a breaking change to the schema or config is a major (also bump `SCHEMA_VERSION` if needed).
- Update `CHANGELOG.md` from conventional commits, written in user language: "Added: Copilot CLI support" rather than "feat(adapters): …".
- Bump the versions in the workspace `Cargo.toml`, `ui/package.json` and the npm wrapper.

## 3. Build and distribute (via the `devops-release-engineer` agent)
- `cargo dist plan` shows the expected targets: macOS arm64 and x64, Linux x64 and arm64 (gnu and musl), Windows x64.
- After the user confirms: tag `vX.Y.Z` → CI builds, signs (when certificates are configured), uploads with checksums, an SBOM and provenance, and updates the Homebrew tap and installer script. Run the winget/scoop PRs and the npm wrapper publish only if the user approves those channels.

## 4. Discoverability updates
- Site: the "What's new" or changelog page, the supported-agents table, and the per-agent pages for any new agents.
- Regenerate `llms.txt` and `llms-full.txt`.
- README: refresh the badges, the supported-agents list and the install one-liner if they changed.
- GitHub release notes: start with the canonical one-line description, then the highlights, then upgrade notes.

## 5. Post-release
- Smoke-test the install paths (`brew install`, `curl | sh`) on a clean machine or VM if one is available.
- Draft (do not post) the announcement texts for the user: GitHub Discussions, X/LinkedIn, and Show HN for major releases.
