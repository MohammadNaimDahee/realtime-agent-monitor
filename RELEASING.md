# Releasing FleetPerch

Releases are built and published by [dist](https://axodotdev.github.io/cargo-dist/book/)
(cargo-dist) from `.github/workflows/v-release.yml`. Pushing a tag that starts with `v`
(for example `v0.2.0`) is the only thing that publishes. Pull requests run `dist plan`
only, and push to `main` runs nothing.

Each release contains:

- `fleetperch-<target>.tar.xz` (or `.zip` on Windows) for `aarch64-apple-darwin`,
  `x86_64-apple-darwin`, `aarch64-unknown-linux-gnu`, `x86_64-unknown-linux-gnu` and
  `x86_64-pc-windows-msvc`. Each archive has a `.sha256` file next to it.
- `fleetperch-installer.sh` and `fleetperch-installer.ps1`
- `sha256.sum` and `source.tar.gz`

The installers write an install receipt, which `fleetperch update` (axoupdater) reads.

Configuration lives in `dist-workspace.toml`. The steps that build the dashboard before
compiling (the binary embeds `ui/dist`) live in `.github/build-setup.yml`. **Never edit
`v-release.yml` by hand.** Change the config, then run `dist generate`.

## Prerequisites (once)

```sh
cargo install cargo-dist --locked   # the binary is `dist`; match cargo-dist-version in dist-workspace.toml
```

## Cut a release

Never push the tag without the maintainer's explicit go-ahead (see `.claude/skills/release`).

1. **Start from a green `main`**: `git switch main && git pull --ff-only`.
2. **Bump the version** (semver) in:
   - `Cargo.toml` → `[workspace.package] version = "X.Y.Z"`
   - `ui/package.json` → `"version": "X.Y.Z"`

   Then run `cargo check` so `Cargo.lock` updates.
3. **Update `CHANGELOG.md`.** Add a section headed `## X.Y.Z - YYYY-MM-DD`, written for
   users ("Added: Copilot CLI support"). dist uses this section as the GitHub release notes.
4. **Check locally:**
   ```sh
   pnpm -C ui install --frozen-lockfile && pnpm -C ui build
   dist generate --check           # release.yml matches the config
   dist plan --tag=vX.Y.Z          # lists the expected archives and installers
   dist build --tag=vX.Y.Z --artifacts=local --target=aarch64-apple-darwin   # optional: host build into target/distrib/
   ```
5. **Commit and tag:**
   ```sh
   git commit -am "chore(release): vX.Y.Z"
   git tag -a vX.Y.Z -m "FleetPerch vX.Y.Z"
   git push origin main
   git push origin vX.Y.Z          # this triggers the release
   ```
   The tag must equal the Cargo version with a `v` in front, or the `plan` job fails.
   A suffix such as `v0.2.0-rc.1` produces a GitHub pre-release.
6. **Watch the run:** `gh run watch`. The release is created only after every platform
   build succeeds. Then smoke-test an install:
   ```sh
   curl --proto '=https' --tlsv1.2 -LsSf https://github.com/MohammadNaimDahee/realtime-agent-monitor/releases/download/vX.Y.Z/fleetperch-installer.sh | sh
   fleetperch --version
   ```

If a build fails, the release is never created. Fix the problem, delete the tag
(`git push --delete origin vX.Y.Z && git tag -d vX.Y.Z`), and tag again.

## Enabling Homebrew later

1. Create a public repo `MohammadNaimDahee/homebrew-tap` with a README.
2. Create a fine-grained personal access token with **Contents: read and write** on that
   tap repo only. Add it to this repo as the Actions secret `HOMEBREW_TAP_TOKEN`
   (Settings → Secrets and variables → Actions). Never put it in a file.
3. In `dist-workspace.toml`, set:
   ```toml
   installers = ["shell", "powershell", "homebrew"]
   tap = "MohammadNaimDahee/homebrew-tap"
   publish-jobs = ["homebrew"]
   ```
4. Run `dist generate`, check that `dist plan` now lists `fleetperch.rb`, and commit the
   updated workflow. The next tagged release pushes the formula, and users install with
   `brew install MohammadNaimDahee/tap/fleetperch`. Homebrew users upgrade with
   `brew upgrade`, not `fleetperch update`.

## Publishing to crates.io (manual)

`cargo install fleetperch` needs the three crates on crates.io, in dependency order. The
dashboard is not in git, so copy it into the crate first:

```sh
scripts/package-crate.sh                       # builds ui/ and copies it to crates/fleetperch/ui-dist
cargo publish -p fleetperch-core
cargo publish -p fleetperch-adapters
cargo publish -p fleetperch --allow-dirty      # ui-dist/ is untracked on purpose
rm -rf crates/fleetperch/ui-dist
```

Run `cargo login` once with a crates.io API token (scope: publish-new, publish-update).
The workspace `version` and the `version` on the two path dependencies in the root
`Cargo.toml` must match the release.

## Not set up yet

These are tracked in the release skill:

- macOS signing and notarization, and Windows signing
- SBOMs and build provenance attestations
- musl Linux builds
- winget and scoop (winget needs a PR to microsoft/winget-pkgs per release)
- the npm wrapper (cargo-dist `npm` installer; needs an `NPM_TOKEN` secret)
