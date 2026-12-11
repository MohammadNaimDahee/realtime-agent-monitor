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
- Bump the versions in the workspace `Cargo.toml` (also the `version` on the two path dependencies) and `ui/package.json`, then `cargo check`. The npm wrapper takes its version from Cargo automatically (dist builds it).

## 3. Build and distribute (via the `devops-release-engineer` agent)
- `RELEASING.md` is the source of truth for commands, channels, secrets and signing. `dist` is in `~/.cargo/bin` (add it to PATH; it needs `cargo` on PATH too).
- `dist generate --check` passes, and `dist plan --tag=vX.Y.Z` shows the expected targets: macOS arm64 and x64, Linux x64 and arm64 (gnu), Windows x64 (musl is not set up yet), plus the installers of every enabled channel.
- Channel status lives in the commented blocks of `dist-workspace.toml` (Homebrew, npm, signing, attestations/SBOM), all **disabled** until the user supplies accounts and secrets. Enabling one = secrets first, uncomment, `dist generate`, commit config and workflow together, test with an `-rc` tag. Never enable Windows signing before its secrets exist (it fails the release). macOS signing without secrets only warns.
- After the user confirms: tag `vX.Y.Z` → CI builds, signs (when configured), uploads with checksums, and runs the enabled publish jobs (Homebrew tap, npm, notarization). Pre-release tags skip the publish jobs.
- Manual channels, each only with the user's approval for this release:
  - winget: `packaging/winget/render.sh X.Y.Z`, then `wingetcreate update FleetPerch.FleetPerch --version X.Y.Z --urls <zip url> --submit` (or `komac update`). See RELEASING.md.
  - Scoop: the bucket's Excavator picks up the release by itself; otherwise `checkver.ps1 fleetperch -u` in the bucket repo.
  - crates.io: `scripts/package-crate.sh`, then `cargo publish` core → adapters → fleetperch.

## 4. Discoverability updates
- Site: the "What's new" or changelog page, the supported-agents table, and the per-agent pages for any new agents.
- Regenerate `llms.txt` and `llms-full.txt`.
- README: refresh the badges, the supported-agents list and the install one-liner if they changed.
- GitHub release notes: start with the canonical one-line description, then the highlights, then upgrade notes.

## 5. Post-release
- Smoke-test the install paths of every enabled channel (`curl | sh`, PowerShell, `brew install`, `npm i -g`, `winget install`, `scoop install`) on a clean machine or VM if one is available. Check `fleetperch --version` and that `fleetperch update --check` names the right upgrade command.
- Draft (do not post) the announcement texts for the user: GitHub Discussions, X/LinkedIn, and Show HN for major releases.
