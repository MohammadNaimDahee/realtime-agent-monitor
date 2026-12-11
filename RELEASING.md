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

## Distribution channels

| Channel | Status | What users run | Upgrade |
| --- | --- | --- | --- |
| Shell / PowerShell installer | live | `curl … \| sh`, `irm … \| iex` | `fleetperch update` |
| crates.io | ready, manual | `cargo install fleetperch --locked` | `cargo install fleetperch --locked` |
| Homebrew tap | ready, disabled | `brew install MohammadNaimDahee/tap/fleetperch` | `brew upgrade fleetperch` |
| npm wrapper | ready, disabled | `npx fleetperch` or `npm i -g fleetperch` | `npm i -g fleetperch@latest` |
| winget | manifests ready | `winget install FleetPerch.FleetPerch` | `winget upgrade --id FleetPerch.FleetPerch` |
| Scoop | manifest ready | `scoop install fleetperch/fleetperch` | `scoop update fleetperch` |

`fleetperch update` recognizes Homebrew, Scoop, winget, npm and cargo installs and prints
the right upgrade command instead of replacing a file that a package manager owns. Agent
hooks and the login service point at the package manager's stable path (Homebrew
`<prefix>/bin/fleetperch`, Scoop `apps/fleetperch/current/`), so they keep working
after an upgrade deletes the old version's directory. User data in `~/.fleetperch` is never
inside a package directory, so it survives upgrades and uninstalls.

Everything that is disabled is switched on in `dist-workspace.toml`. Each block there
lists its secrets and was checked with dist 0.34.0. The rules that apply to all of them:

1. **Create the secrets first.** Settings → Secrets and variables → Actions → New
   repository secret. Never put a token in a file, a commit or a log.
2. Uncomment the block. Merge `installers` and `publish-jobs` into one list each (TOML
   allows each key once).
3. Run `dist generate`, then `dist plan --tag=vX.Y.Z`, and commit the config together
   with the regenerated `v-release.yml`. If the two disagree, `dist plan` fails on every
   PR and release.
4. Every publish job must succeed before the `announce` job runs, and Windows signing must
   succeed before `host` uploads anything. A missing or wrong secret stops the release
   with an error. It never publishes a half-configured release.
5. Try it with a pre-release tag first (`vX.Y.Z-rc.1`). dist skips the Homebrew, npm and
   custom publish jobs for pre-releases, so an RC exercises the builds and signing without
   publishing to those channels.

## Homebrew

1. Create the **public** repo `MohammadNaimDahee/homebrew-tap` with a README. The
   `homebrew-` prefix is what makes `brew install MohammadNaimDahee/tap/fleetperch` work.
2. Optional: seed it now with `packaging/homebrew/fleetperch.rb` (v0.2.1, same layout dist
   generates) copied to `Formula/fleetperch.rb`. To refresh that file for another version,
   take the four checksums from `gh release download vX.Y.Z -p sha256.sum -O -`.
3. Create a fine-grained personal access token: Resource owner = you, Repository access =
   only `homebrew-tap`, Permissions → Contents: **Read and write**. Choose an expiry and set
   a reminder to rotate it. Save it as the repo secret `HOMEBREW_TAP_TOKEN`.
4. Uncomment the Homebrew block in `dist-workspace.toml`, then `dist generate`. Check that
   `dist plan` lists `fleetperch.rb` and that `v-release.yml` gained a
   `publish-homebrew-formula` job.
5. After the next release, check on a Mac:
   ```sh
   brew install MohammadNaimDahee/tap/fleetperch && fleetperch --version
   brew audit --tap MohammadNaimDahee/tap    # optional lint
   ```

Homebrew downloads formula archives itself and they get no quarantine flag, so Homebrew
users don't need signing or notarization.

## npm wrapper (`npx fleetperch`)

dist's `npm` installer builds a small package whose `postinstall` downloads the right
prebuilt binary from the GitHub Release (checksum-verified) for macOS, Linux and Windows.

1. **Pick the name** (availability can't be checked offline, so check on npmjs.com):
   - **`fleetperch`** (recommended): `npx fleetperch`, `npm i -g fleetperch`. No extra config.
   - **`@fleetperch/cli`**: create the npm organization `fleetperch` first, and set
     `npm-scope = "@fleetperch"` and `npm-package = "cli"`. Users then run
     `npx @fleetperch/cli`. Also change `NPM_PACKAGE` in `crates/fleetperch/src/update.rs`.
2. **Stage 1 (safe, publishes nothing to npm):** add `"npm"` to `installers`. The release
   gains `fleetperch-npm-package.tar.gz`, and `v-release.yml` does not change. Test it with
   `npm i -g ./fleetperch-npm-package.tar.gz && fleetperch --version`.
3. **Stage 2 (publishes):** on npmjs.com create a *granular access token* with read and
   write access limited to that package (for the very first publish, scope it to "all
   packages", then narrow it once the package exists). npm caps the lifetime of write
   tokens, so note the expiry. Save it as `NPM_TOKEN`, add `"npm"` to `publish-jobs`, and run
   `dist generate`.
4. Recommend `npm i -g fleetperch` for everyday use. `npx fleetperch` is fine for a
   one-off look, but agent hooks and the login service record the binary's path, and the
   npx cache can be cleaned at any time. After `npx fleetperch init`, re-run `init` from a
   global install.

Later improvement: npm trusted publishing (OIDC, no long-lived token). dist 0.34's npm job
authenticates with `NPM_TOKEN` only, so it would need a custom publish job.

## winget

The manifests (schema 1.10.0, portable zip) live in `packaging/winget/templates/`.
Package identifier: `FleetPerch.FleetPerch` (also in `crates/fleetperch/src/update.rs`).
Every release needs a pull request to `microsoft/winget-pkgs`. Microsoft's bots validate it
and a moderator merges it, usually within a day or two.

**First submission (once):**

```sh
packaging/winget/render.sh X.Y.Z          # -> target/winget/manifests/f/FleetPerch/FleetPerch/X.Y.Z/
```

On a Windows machine:

```powershell
winget validate --manifest target\winget\manifests\f\FleetPerch\FleetPerch\X.Y.Z
winget settings --enable LocalManifestFiles      # admin, once
winget install --manifest target\winget\manifests\f\FleetPerch\FleetPerch\X.Y.Z
fleetperch --version; winget uninstall FleetPerch.FleetPerch
wingetcreate submit --token <PAT> target\winget\manifests\f\FleetPerch\FleetPerch\X.Y.Z
```

`<PAT>` is a GitHub classic token with `public_repo` scope (wingetcreate forks winget-pkgs
under your account and opens the PR). Pass it on the command line or via `WINGET_CREATE_GITHUB_TOKEN`.
Never commit it.

**Every later release** (after the first PR is merged), either tool:

```powershell
wingetcreate update FleetPerch.FleetPerch --version X.Y.Z `
  --urls https://github.com/MohammadNaimDahee/realtime-agent-monitor/releases/download/vX.Y.Z/fleetperch-x86_64-pc-windows-msvc.zip `
  --submit --token <PAT>
```

```sh
# komac runs on macOS/Linux too (GITHUB_TOKEN in the environment)
komac update FleetPerch.FleetPerch --version X.Y.Z \
  --urls https://github.com/MohammadNaimDahee/realtime-agent-monitor/releases/download/vX.Y.Z/fleetperch-x86_64-pc-windows-msvc.zip \
  --submit
```

Both download the zip, recompute the checksum and keep the portable settings. If you change
the templates (for example add an arm64 build), update them and use `render.sh` again.

## Scoop

`packaging/scoop/fleetperch.json` is a bucket manifest for v0.2.1 with `checkver`
(latest GitHub release) and `autoupdate` (zip URL, checksum from the `.sha256` asset).

1. Create the public repo `MohammadNaimDahee/scoop-bucket` from the template
   <https://github.com/ScoopInstaller/BucketTemplate>. Its Excavator workflow runs
   `checkver` on a schedule and commits new versions on its own, using the built-in
   `GITHUB_TOKEN`. No extra secret is needed.
2. Copy `packaging/scoop/fleetperch.json` to `bucket/fleetperch.json` in that repo.
3. Test on Windows:
   ```powershell
   scoop bucket add fleetperch https://github.com/MohammadNaimDahee/scoop-bucket
   scoop install fleetperch/fleetperch; fleetperch --version
   ```
4. To bump by hand instead: in the bucket repo, `.\bin\checkver.ps1 fleetperch -u`, then
   commit.

Submitting to Scoop's official `main` bucket requires the project to be reasonably well
known. Try that later and keep the own bucket meanwhile.

## Code signing and notarization

Unsigned binaries work. The `curl | sh` and PowerShell installers and Homebrew don't attach
a quarantine flag, so macOS Gatekeeper doesn't block them. Signing matters for archives
downloaded in a browser (macOS Gatekeeper, Windows SmartScreen) and for winget/scoop users'
trust.

### macOS: Developer ID signing and notarization

What to buy and create:

1. **Apple Developer Program** membership (USD 99/year; individual or organization).
2. A **Developer ID Application** certificate (Certificates, IDs & Profiles → Certificates →
   +). Only the Account Holder can create one. Create the CSR in Keychain Access, download
   the certificate, double-click to install, then export it with its private key from
   Keychain Access as `.p12` with a strong password.
3. Repo secrets for signing (these are the names dist reads):
   - `CODESIGN_CERTIFICATE`: `base64 -i DeveloperID.p12 | pbcopy`, then paste
   - `CODESIGN_CERTIFICATE_PASSWORD`: the `.p12` password
   - `CODESIGN_IDENTITY`: the exact name, such as `Developer ID Application: Your Name (TEAMID1234)`
     (`security find-identity -v -p codesigning`)
4. Repo secrets for notarization, one of:
   - **App Store Connect API key (recommended):** App Store Connect → Users and Access →
     Integrations → Team Keys → +, role Developer. `APPLE_API_KEY` = `base64 -i AuthKey_XXXX.p8`,
     `APPLE_API_KEY_ID` = the key ID, `APPLE_API_ISSUER` = the issuer ID.
   - **Apple ID:** `APPLE_ID` (email), `APPLE_TEAM_ID`, `APPLE_PASSWORD` = an
     app-specific password from account.apple.com (never the real password).

   (These replace the `APPLE_CERTIFICATE` / `APPLE_CERTIFICATE_PASSWORD` names some other
   tools use. dist reads only the `CODESIGN_*` names.)

To enable: uncomment `macos-sign = true` (safe even before the secrets exist: dist then
warns and ships unsigned), and add `"./notarize-macos"` to `publish-jobs`. Then
`dist generate`. dist signs in the build job with the hardened runtime
(`CODESIGN_OPTIONS=runtime`, set in `.github/build-setup.yml`). dist has no notarization
of its own, so `.github/workflows/notarize-macos.yml` runs after the release is created and
submits each signed binary to Apple's notary service. Notarization doesn't change the file,
so the published archives become notarized in place.

Check after a release:

```sh
codesign --verify --strict --verbose=2 fleetperch && codesign -dv fleetperch 2>&1 | grep -E 'Authority|flags'
spctl --assess --type execute --verbose fleetperch     # "accepted, source=Notarized Developer ID"
```

**Branded notifications (see `docs/adr/0005`).** Signing the CLI binary is not enough for
notifications under FleetPerch's own name and icon. `UNUserNotificationCenter` needs an
**app bundle** (`FleetPerch.app` with its own bundle ID) that is signed with the same
Developer ID certificate and notarized. Once the certificate exists, a small signed helper
app (or the planned Tauri app) can replace the `osascript` path, so notifications stop
appearing under "Script Editor". That work is separate from this release setup.

### Windows: Authenticode signing

dist signs `fleetperch.exe` (and the PowerShell installer) on the build runner. x64 only.
Since 2023, code-signing keys must live in a hardware security module, so both supported
options are cloud signing services. **Pick one**: dist refuses both at once.

- **Azure Artifact Signing** (formerly Trusted Signing; recommended if you're eligible:
  cheapest, about USD 10/month, and nothing to store but IDs). Check that your
  country and entity type qualify for public-trust identity validation.
  1. In Azure: create an Artifact Signing account, complete **identity validation**
     (public trust), and create a **certificate profile**.
  2. Create a Microsoft Entra app registration. Add a **federated credential** for GitHub
     Actions with subject `repo:MohammadNaimDahee/realtime-agent-monitor:environment:release`,
     and give it the role **Artifact Signing Certificate Profile Signer** on the profile.
  3. In GitHub: create the environment **`release`** (Settings → Environments). Optionally
     restrict it to `v*` tags. Add the secrets `AZURE_CLIENT_ID`, `AZURE_TENANT_ID` and
     `AZURE_SUBSCRIPTION_ID`. These are identifiers, not passwords: login uses OIDC.
  4. Uncomment the `[dist.azure-windows-sign]` table (at the end of the file) with your
     endpoint, account and profile names, then `dist generate`.
- **SSL.com eSigner**: buy an OV or EV code-signing certificate from SSL.com with eSigner
  cloud signing, and enroll eSigner (you get a TOTP secret and a credential ID). Secrets:
  `SSLDOTCOM_USERNAME`, `SSLDOTCOM_PASSWORD`, `SSLDOTCOM_TOTP_SECRET`,
  `SSLDOTCOM_CREDENTIAL_ID`. Uncomment `ssldotcom-windows-sign = "prod"` (use `"test"` with
  an SSL.com sandbox account first), then `dist generate`.

Unlike macOS, Windows signing **fails the release** when its secrets are missing. Enable it
only after the secrets exist, and test with an `-rc` tag. Check a signed binary with
`Get-AuthenticodeSignature .\fleetperch.exe` (Status: Valid).

## Supply chain: provenance and SBOM

Uncomment `github-attestations = true` (build provenance for every archive, through GitHub's
OIDC token; no secret) and `cargo-cyclonedx = true` (adds `fleetperch.cdx.xml` to the
release). Then `dist generate`. Users verify with
`gh attestation verify fleetperch-aarch64-apple-darwin.tar.xz --repo MohammadNaimDahee/realtime-agent-monitor`.

## Publishing to crates.io (manual)

`cargo install fleetperch` needs the three crates on crates.io, in dependency order. The
dashboard is not in git, so copy it into the crate first:

```sh
scripts/package-crate.sh                       # builds ui/ and copies it to crates/fleetperch/ui-dist
cargo package -p fleetperch-core -p fleetperch-adapters -p fleetperch --allow-dirty --no-verify   # dry check
cargo publish -p fleetperch-core
cargo publish -p fleetperch-adapters
cargo publish -p fleetperch --allow-dirty      # ui-dist/ is untracked on purpose
rm -rf crates/fleetperch/ui-dist
```

Run `cargo login` once with a crates.io API token (scopes: publish-new, publish-update;
limit it to the `fleetperch*` crates once they exist). The workspace `version` and the
`version` on the two path dependencies in the root `Cargo.toml` must match the release.
Check first that the three names are still free on crates.io. A published version can be
yanked but never replaced.

## Not set up yet

- musl Linux builds (add `x86_64-unknown-linux-musl` / `aarch64-unknown-linux-musl` to `targets`)
- Windows arm64 build (`aarch64-pc-windows-msvc`; dist's Windows signing covers x64 only)
- Automated winget PRs (a custom publish job running `komac update --submit` with a PAT secret)
- npm trusted publishing (OIDC) instead of `NPM_TOKEN`
