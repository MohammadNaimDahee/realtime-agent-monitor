#!/bin/sh
# Regenerate the fictional sample logs that `fleetperch demo` embeds (crates/fleetperch/demo/).
# Timestamps don't matter: the demo moves them to "just now" when it runs.
set -eu
root=$(cd "$(dirname "$0")/../.." && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
python3 "$root/scripts/demo/generate.py" "$tmp" >/dev/null
rm -rf "$root/crates/fleetperch/demo"
mkdir -p "$root/crates/fleetperch/demo"
cp -R "$tmp/claude" "$tmp/codex" "$root/crates/fleetperch/demo/"
echo "Refreshed crates/fleetperch/demo/ ($(find "$root/crates/fleetperch/demo" -type f | wc -l | tr -d ' ') files)."
