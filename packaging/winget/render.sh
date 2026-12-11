#!/bin/sh
# Render the winget manifests for a published FleetPerch release.
#
#   packaging/winget/render.sh 0.2.1            # -> target/winget/manifests/f/FleetPerch/FleetPerch/0.2.1/
#   packaging/winget/render.sh 0.2.1 /some/dir  # -> /some/dir/manifests/f/FleetPerch/FleetPerch/0.2.1/
#
# Read-only: it downloads the zip's .sha256 file from the public GitHub Release and
# submits nothing. Submit the result with wingetcreate or komac (see RELEASING.md).
set -eu

version=${1:?usage: render.sh <version without v> [outdir]}
version=${version#v}
root=$(cd "$(dirname "$0")/../.." && pwd)
out=${2:-$root/target/winget}
repo=MohammadNaimDahee/realtime-agent-monitor
id=FleetPerch.FleetPerch
asset=fleetperch-x86_64-pc-windows-msvc.zip
base=https://github.com/$repo/releases/download/v$version

sha=$(curl --proto '=https' --tlsv1.2 -fsSL "$base/$asset.sha256" | awk '{print toupper($1)}')
case $sha in
  [0-9A-F][0-9A-F][0-9A-F][0-9A-F][0-9A-F][0-9A-F][0-9A-F][0-9A-F]*) ;;
  *) echo "error: no sha256 for $asset in v$version" >&2; exit 1 ;;
esac
if [ "${#sha}" -ne 64 ]; then
  echo "error: unexpected sha256 '$sha'" >&2
  exit 1
fi

# The release's publish date (UTC), or today if gh is unavailable.
date=$(gh release view "v$version" --repo "$repo" --json publishedAt --jq '.publishedAt[0:10]' 2>/dev/null || true)
[ -n "$date" ] || date=$(date -u +%Y-%m-%d)

dir=$out/manifests/f/FleetPerch/FleetPerch/$version
mkdir -p "$dir"
for t in "$root"/packaging/winget/templates/*.yaml; do
  sed -e "s/@VERSION@/$version/g" -e "s/@SHA256@/$sha/g" -e "s/@RELEASE_DATE@/$date/g" \
    -e '/^# Template:/d' "$t" > "$dir/$(basename "$t")"
done

echo "Rendered $id $version (sha256 $sha, released $date) into:"
echo "  $dir"
