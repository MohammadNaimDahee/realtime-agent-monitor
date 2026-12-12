#!/bin/sh
# Prepare the `fleetperch` crate for crates.io: build the dashboard and copy it
# into crates/fleetperch/ui-dist, plus the OpenCode plugin into crates/fleetperch/opencode-plugin
# (both git-ignored), which build.rs picks when the crate is built outside the repo.
# Publishing itself is manual and needs your crates.io token:
#   cargo publish -p fleetperch-core
#   cargo publish -p fleetperch-adapters
#   cargo publish -p fleetperch --allow-dirty   # ui-dist is untracked on purpose
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
pnpm -C "$root/ui" install --frozen-lockfile
pnpm -C "$root/ui" build
rm -rf "$root/crates/fleetperch/ui-dist"
cp -R "$root/ui/dist" "$root/crates/fleetperch/ui-dist"
# The OpenCode plugin files that opencode_plugin.rs embeds (also git-ignored in the crate).
rm -rf "$root/crates/fleetperch/opencode-plugin"
mkdir -p "$root/crates/fleetperch/opencode-plugin"
cp "$root/integrations/opencode-plugin/index.js" "$root/integrations/opencode-plugin/forwarder.js" \
  "$root/crates/fleetperch/opencode-plugin/"
echo "Dashboard copied to crates/fleetperch/ui-dist. Check with:"
echo "  cargo package -p fleetperch --allow-dirty --list | grep ui-dist | head"
