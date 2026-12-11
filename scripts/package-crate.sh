#!/bin/sh
# Prepare the `fleetperch` crate for crates.io: build the dashboard and copy it
# into crates/fleetperch/ui-dist (git-ignored), which build.rs embeds when present.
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
echo "Dashboard copied to crates/fleetperch/ui-dist. Check with:"
echo "  cargo package -p fleetperch --allow-dirty --list | grep ui-dist | head"
