#!/usr/bin/env bash
# Build the fleetperch CLI and place it where Tauri expects the sidecar:
# desktop/binaries/fleetperch-<target-triple>[.exe]
#
# Usage: desktop/scripts/prepare-sidecar.sh [--release] [--target <triple>]
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo="$(cd "$here/../.." && pwd)"
profile="debug"
cargo_args=()
target=""

while [[ $# -gt 0 ]]; do
  case "$1" in
    --release) profile="release"; cargo_args+=(--release); shift ;;
    --target) target="$2"; cargo_args+=(--target "$2"); shift 2 ;;
    *) echo "unknown option: $1" >&2; exit 2 ;;
  esac
done

if [[ -z "$target" ]]; then
  target="$(rustc -vV | sed -n 's/^host: //p')"
fi

ext=""
[[ "$target" == *windows* ]] && ext=".exe"

# "${a[@]+...}" keeps bash 3.2 (macOS) happy with an empty array under `set -u`.
(cd "$repo" && cargo build -p fleetperch ${cargo_args[@]+"${cargo_args[@]}"})

if [[ " ${cargo_args[*]-} " == *" --target "* ]]; then
  built="$repo/target/$target/$profile/fleetperch$ext"
else
  built="$repo/target/$profile/fleetperch$ext"
fi

mkdir -p "$here/../binaries"
cp "$built" "$here/../binaries/fleetperch-$target$ext"
echo "sidecar ready: desktop/binaries/fleetperch-$target$ext"
