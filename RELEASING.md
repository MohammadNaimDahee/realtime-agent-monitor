# Releasing FleetPerch

Releases are built and published by [dist](https://axodotdev.github.io/cargo-dist/book/)
(cargo-dist) from `.github/workflows/v-release.yml`. Pushing a tag that starts with `v`
(for example `v0.2.0`) is the only thing that publishes. The same tag also runs
`.github/workflows/desktop.yml`, which attaches the desktop app's installers to that release
(see "Desktop app"). Pull requests and pushes to `main` run only the checks in
`.github/workflows/ci.yml` (see "CI").

Each release contains:

- `fleetperch-<target>.tar.xz` (or `.zip` on Windows) for `aarch64-apple-darwin`,
  `x86_64-apple-darwin`, `aarch64-unknown-linux-gnu`, `x86_64-unknown-linux-gnu` and
  `x86_64-pc-windows-msvc`. Each archive has a `.sha256` file next to it.
- `fleetperch-installer.sh` and `fleetperch-installer.ps1`
- `sha256.sum` and `source.tar.gz`
- the desktop app, added a few minutes later by `desktop.yml`: `FleetPerch_X.Y.Z_aarch64.dmg`,
  `FleetPerch_X.Y.Z_x64.dmg`, `FleetPerch_X.Y.Z_x64_en-US.msi`, `FleetPerch_X.Y.Z_x64-setup.exe`,
  `FleetPerch_X.Y.Z_amd64.AppImage` and `FleetPerch_X.Y.Z_amd64.deb`, each with a `.sha256`
  file (they are not in `sha256.sum`, which dist writes before they exist)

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
   - `desktop/Cargo.toml` → `version = "X.Y.Z"` and `desktop/tauri.conf.json` → `"version": "X.Y.Z"`

   Then run `cargo check` and `cargo check --manifest-path desktop/Cargo.toml` so both
   `Cargo.lock` files update. `desktop.yml` fails when the desktop versions differ from the tag.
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
6. **Watch the runs:** `gh run watch` (two runs: Release and Desktop app). The release is
   created only after every platform build succeeds; the desktop installers appear on it
   shortly after. Then smoke-test an install:
   ```sh
   curl --proto '=https' --tlsv1.2 -LsSf https://github.com/MohammadNaimDahee/realtime-agent-monitor/releases/download/vX.Y.Z/fleetperch-installer.sh | sh
   fleetperch --version
   ```

If a build fails, the release is never created. Fix the problem, delete the tag
(`git push --delete origin vX.Y.Z && git tag -d vX.Y.Z`), and tag again.

## Desktop app (`desktop.yml`)

`.github/workflows/desktop.yml` builds the Tauri app in `desktop/` for every `v*` tag and
attaches the installers to the release dist creates for that tag. It builds on its own
runners in parallel with dist, then its `publish` job waits (up to 90 minutes) until the
release exists and uploads with `gh release upload --clobber`. If dist fails, there is no
release to upload to and `publish` fails too; the installers stay on the run's page as
artifacts for 14 days.

| Target | Runner | Files |
| --- | --- | --- |
| `aarch64-apple-darwin` | `macos-15` | `FleetPerch_X.Y.Z_aarch64.dmg` |
| `x86_64-apple-darwin` | `macos-15` (cross-compiled) | `FleetPerch_X.Y.Z_x64.dmg` |
| `x86_64-pc-windows-msvc` | `windows-latest` | `FleetPerch_X.Y.Z_x64_en-US.msi`, `FleetPerch_X.Y.Z_x64-setup.exe` |
| `x86_64-unknown-linux-gnu` | `ubuntu-22.04` | `FleetPerch_X.Y.Z_amd64.AppImage`, `FleetPerch_X.Y.Z_amd64.deb` |

Each job builds the dashboard, builds the `fleetperch` CLI for the target and places it as
the sidecar (`desktop/scripts/prepare-sidecar.sh --release --target <triple>`), then runs
`cargo tauri build --target <triple>` with the Tauri CLI version pinned in the workflow
(`TAURI_CLI_VERSION`; keep it on the same 2.x line as `desktop/Cargo.lock`). macOS ships
two disk images instead of one universal image: each is half the size and they match the
CLI's per-architecture archives.

- **Pre-releases** (`vX.Y.Z-rc.N`) build and upload too, to dist's pre-release. Windows
  Installer requires a numeric version, so an RC ships the NSIS `-setup.exe` but no `.msi`.
- **Re-run or rebuild** for an existing tag: `gh workflow run desktop.yml -f tag=vX.Y.Z`
  (add `-f upload=false` to build without touching the release). The workflow file comes
  from `main`, the code from the tag.

### macOS: ad-hoc signing and the first launch

Until a Developer ID certificate exists, the app is **ad-hoc signed**
(`bundle.macOS.signingIdentity: "-"` in `desktop/tauri.conf.json`). Without any signature,
Apple silicon Macs report a downloaded app as "damaged" and offer only to move it to the
Bin. With the ad-hoc signature, macOS says it cannot verify the developer, and the user
allows it once:

- **macOS 15 (Sequoia) and later:** open the app once (it is blocked), then
  **System Settings → Privacy & Security**, scroll to Security, **Open Anyway**, and confirm.
- **macOS 14 and earlier:** Control-click (right-click) the app in Applications → **Open**
  → **Open**. (macOS 15 removed this shortcut.)
- From a terminal, either version: `xattr -dr com.apple.quarantine /Applications/FleetPerch.app`.

The download page and the docs must say this until signing is on. Check a build with
`codesign -dv FleetPerch.app` (`Signature=adhoc`) and
`codesign --verify --deep --strict FleetPerch.app`.

### macOS: enabling Developer ID signing and notarization

The workflow switches it on by itself when the secrets exist; nothing to edit. It reads the
same secrets as the CLI (see "Code signing and notarization" below), under either name:

| Purpose | Secret (Tauri name, or the CLI's name as fallback) |
| --- | --- |
| Certificate (`base64` of the `.p12`) | `APPLE_CERTIFICATE` or `CODESIGN_CERTIFICATE` |
| Its password | `APPLE_CERTIFICATE_PASSWORD` or `CODESIGN_CERTIFICATE_PASSWORD` |
| Identity, `Developer ID Application: Name (TEAMID)` | `APPLE_SIGNING_IDENTITY` or `CODESIGN_IDENTITY` |
| Notarization, API key (recommended) | `APPLE_API_KEY` (`base64` of the `.p8`), `APPLE_API_KEY_ID`, `APPLE_API_ISSUER` |
| Notarization, Apple ID | `APPLE_ID`, `APPLE_PASSWORD` (app-specific), `APPLE_TEAM_ID` |

With a certificate and identity, Tauri imports them into a temporary keychain and signs with
the hardened runtime; with notary credentials too, it notarizes and staples the app. Only
the certificate: signed, not notarized (the run warns). No secrets: ad-hoc, and the run
still passes. The decoded API key is deleted at the end of the job. Test with an `-rc` tag,
then check the downloaded app with
`spctl --assess --type execute --verbose FleetPerch.app` ("source=Notarized Developer ID").

Windows installers are not signed yet (SmartScreen warns: **More info → Run anyway**).
Tauri can sign through `bundle.windows.signCommand` (for example with Azure Artifact
Signing); see "Not set up yet".

## CI (`ci.yml`)

Every pull request and every push to `main` runs `.github/workflows/ci.yml`. A newer push
to the same PR or branch cancels the older run. Jobs:

- **Rust fmt + clippy** (Linux): `cargo fmt --all --check`,
  `cargo clippy --workspace --all-targets --locked -- -D warnings`.
- **Rust tests** on Linux, macOS and Windows: `cargo test --workspace --locked`. The
  dashboard is not built (`build.rs` creates an empty `ui/dist`), which no test needs.
- **cargo-deny**: advisories (RustSec), licenses, bans and sources, configured in
  `deny.toml`. Run it locally with `cargo deny check`
  (`cargo install cargo-deny --locked`). To accept an advisory, add it to
  `[advisories] ignore` with a reason, never silently.
- **Desktop app clippy** (macOS): the desktop crate depends on `fleetperch-core`, so a core
  change can break it.
- **Dashboard**: `pnpm -C ui typecheck`, `pnpm -C ui test` (Vitest), `pnpm -C ui build`.
- **Website**: `pnpm -C site check`, `pnpm -C site build`.
- **dist**: `dist generate --check` (fails when `v-release.yml` was edited by hand or not
  regenerated) and `dist plan`, with the dist version from `dist-workspace.toml`.

Rust jobs cache with `Swatinem/rust-cache`; only runs on `main` save the cache, so PRs
reuse it without evicting each other. All third-party actions are pinned to a commit SHA.

## Distribution channels

| Channel | Status | What users run | Upgrade |
| --- | --- | --- | --- |
| Shell / PowerShell installer | live, automatic | `curl … \| sh`, `irm … \| iex` | `fleetperch update` |
| Homebrew tap | live, automatic (from the release after 0.3.0) | `brew trust mohammadnaimdahee/tap`, `brew install MohammadNaimDahee/tap/fleetperch` | `brew upgrade fleetperch` |
| Scoop bucket | live, automatic (Excavator) | `scoop install fleetperch/fleetperch` | `scoop update fleetperch` |
| npm | live, manual publish | `npm i -g fleetperch` | `npm i -g fleetperch@latest` |
| crates.io | live, manual publish | `cargo install fleetperch --locked` | `cargo install fleetperch --locked` |
| winget | first PR in review (microsoft/winget-pkgs#504719) | `winget install FleetPerch.FleetPerch` | `winget upgrade --id FleetPerch.FleetPerch` |

After every release, the manual steps are: npm (see below), crates.io (see below) and
winget (`komac update`, see below). Homebrew, Scoop and the installers need nothing.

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

**Live.** The public repo `MohammadNaimDahee/homebrew-tap` holds `Formula/fleetperch.rb`
(0.3.0 was committed by hand; `packaging/homebrew/fleetperch.rb` is a copy). Homebrew
publishing is on in `dist-workspace.toml` (`installers` includes `homebrew`, `tap`,
`publish-jobs = ["homebrew"]`), so every release after 0.3.0 generates the formula and the
`publish-homebrew-formula` job commits it to the tap.

- Secret `HOMEBREW_TAP_TOKEN`: fine-grained PAT `fleetperch-homebrew-tap`, repository
  `homebrew-tap` only, Contents read and write. **It expires on 2027-03-12.** Renew it
  before then (same settings) and save it again with
  `gh secret set HOMEBREW_TAP_TOKEN -R MohammadNaimDahee/realtime-agent-monitor`.
  A missing or expired token fails the release at the Homebrew job.
- Recent Homebrew refuses formulae from taps the user has not trusted, so users run
  `brew trust mohammadnaimdahee/tap` once before `brew install`. The docs say so.
- To check after a release (needs the tap trusted):
  `brew install MohammadNaimDahee/tap/fleetperch && fleetperch --version`.
- `brew audit` flags the description (dist copies the canonical one-liner, which is longer
  than 80 characters and starts with the name) and the missing `test do` block. Neither
  matters for a tap. Both matter for homebrew-core, which also requires building from
  source and a notable project (about 75+ stars); that is a separate formula.

Homebrew downloads formula archives itself and they get no quarantine flag, so Homebrew
users don't need signing or notarization.

## npm wrapper (`npm i -g fleetperch`)

**Live** as the unscoped package `fleetperch` (account `mdahee`). dist's `npm` installer
builds a small package whose `postinstall` downloads the right prebuilt archive from the
GitHub Release for macOS, Linux and Windows. It is in `installers`, so every release
carries `fleetperch-npm-package.tar.gz`. dist 0.34's npm package does **not** verify a
checksum of the downloaded archive; it relies on HTTPS to GitHub.

**Publishing is manual** (the dist `npm` publish job stays off). After a release:

```sh
gh release download vX.Y.Z -p fleetperch-npm-package.tar.gz -D /tmp/fp
npm publish /tmp/fp/fleetperch-npm-package.tar.gz --access public   # confirms with your passkey
npm view fleetperch dist-tags.latest                                   # X.Y.Z, after review
```

- The npm account must have 2FA on (a passkey works; with an authenticator app add
  `--otp=<code>`), or the publish fails with E403.
- npm stages new publishes: the version shows as "Validating" on the package's Versions
  tab and goes live after an automated review, about a minute for 0.3.0. The very first
  publish also created a placeholder version `0.0.0-stage`.
- Why not `NPM_TOKEN` in CI: npm is restricting tokens that bypass 2FA (from January
  2027), so a token-based publish job would break. The durable route is npm trusted
  publishing (GitHub OIDC, no token), which dist 0.34 doesn't support: it needs a small
  custom publish job. See "Not set up yet".
- Recommend `npm i -g fleetperch` for everyday use. `npx fleetperch` is fine for a
  one-off look, but agent hooks and the login service record the binary's path, and the
  npx cache can be cleaned at any time. After `npx fleetperch init`, re-run `init` from a
  global install.

## winget

The manifests (schema 1.10.0, portable zip) live in `packaging/winget/templates/`.
Package identifier: `FleetPerch.FleetPerch` (also in `crates/fleetperch/src/update.rs`).
Every release needs a pull request to `microsoft/winget-pkgs`. Microsoft's bots validate it
and a moderator merges it, usually within a day or two.

**First submission: done for 0.3.0** (microsoft/winget-pkgs#504719, submitted with komac
from the fork `MohammadNaimDahee/winget-pkgs`; the maintainer signed Microsoft's CLA on that
PR, which covers later PRs). The steps, for reference:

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

**Live** in `MohammadNaimDahee/scoop-bucket` (created from the template; nothing to do per
release). `packaging/scoop/fleetperch.json` is a copy of its manifest (v0.3.0) with `checkver`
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

**Live** since 0.3.0 (`fleetperch-core`, `fleetperch-adapters`, `fleetperch`). Publish every
release, in dependency order. The dashboard build and the OpenCode plugin files live outside
the `fleetperch` crate, so the script copies both into it first (`ui-dist/`,
`opencode-plugin/`, both git-ignored; `build.rs` uses them when the crate is built outside
the repo):

```sh
scripts/package-crate.sh                       # builds ui/ and copies it to crates/fleetperch/ui-dist
cargo package -p fleetperch-core -p fleetperch-adapters -p fleetperch --allow-dirty --no-verify   # dry check
cargo publish -p fleetperch-core
cargo publish -p fleetperch-adapters
cargo publish -p fleetperch --allow-dirty      # ui-dist/ and opencode-plugin/ are untracked on purpose
rm -rf crates/fleetperch/ui-dist crates/fleetperch/opencode-plugin
```

Don't pass `--no-verify` to the real `cargo publish`: the verify step builds the packaged
crate and is what catches files that live outside it. `cargo login` is already done on the
maintainer's Mac; on another machine, run it once with a crates.io API token (scopes: publish-new, publish-update;
limit it to the `fleetperch*` crates once they exist). The workspace `version` and the
`version` on the two path dependencies in the root `Cargo.toml` must match the release.
A published version can be yanked but never replaced.

## Not set up yet

- musl Linux builds (add `x86_64-unknown-linux-musl` / `aarch64-unknown-linux-musl` to `targets`)
- Windows arm64 build (`aarch64-pc-windows-msvc`; dist's Windows signing covers x64 only)
- Automated winget PRs (a custom publish job running `komac update --submit` with a PAT secret)
- npm trusted publishing (OIDC): a custom publish job, so npm no longer needs a manual publish
- Desktop app: Windows code signing (`bundle.windows.signCommand`), Linux arm64 and Windows
  arm64 builds, and the Tauri updater (needs its own signing key)
