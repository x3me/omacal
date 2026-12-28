#!/usr/bin/env bash
# Point the Flatpak manifest at a release tag. With no argument it follows
# whatever GitHub currently calls latest.
#
# Flathub runs flatpak-external-data-checker against the manifest's
# x-checker-data block and opens this same bump as a pull request by itself
# once the app is published there. This script does the job locally.
set -euo pipefail

cd "$(dirname "$0")"

if ! sed --version >/dev/null 2>&1; then
  echo "bump.sh needs GNU sed (on macOS: brew install gnu-sed, then put gsed's gnubin first on PATH)" >&2
  exit 1
fi

repo=x3me/omacal
manifest=io.extremelabs.omacal.yml
metainfo=io.extremelabs.omacal.metainfo.xml

version=${1:-}
if [ -z "$version" ]; then
  version=$(curl -fsSL "https://api.github.com/repos/$repo/releases/latest" \
    | sed -n 's/.*"tag_name": *"v\{0,1\}\([^"]*\)".*/\1/p' | head -1)
fi
[ -n "$version" ] || { echo "could not determine a version" >&2; exit 1; }

url="https://github.com/$repo/archive/refs/tags/v${version}.tar.gz"
echo "fetching $url"

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
curl -fL --progress-bar "$url" -o "$tmp/omacal.tar.gz"
sha=$(sha256sum "$tmp/omacal.tar.gz" | cut -d' ' -f1)
date=$(curl -fsSL "https://api.github.com/repos/$repo/releases/tags/v$version" \
  | sed -n 's/.*"published_at": *"\([0-9-]*\)T.*/\1/p' | head -1)

count=$(grep -c "^ *url: https://github.com/$repo/archive/refs/tags/.*\.tar\.gz$" "$manifest")
[ "$count" = 1 ] || { echo "expected 1 omacal source archive url in $manifest, found $count" >&2; exit 1; }

sed -i \
  -e "s|^\( *url: \)https://github.com/$repo/archive/refs/tags/.*\.tar\.gz$|\1$url|" \
  "$manifest"
sed -i \
  -e "\|^ *url: https://github.com/$repo/archive/refs/tags/.*\.tar\.gz\$|{n;s|^\( *sha256: \)[0-9a-f]\{64\}\$|\1$sha|}" \
  "$manifest"

if command -v flatpak-cargo-generator >/dev/null 2>&1; then
  tar -xzf "$tmp/omacal.tar.gz" -C "$tmp" --wildcards "*/Cargo.lock"
  lockfile=$(find "$tmp" -name Cargo.lock | head -1)
  [ -n "$lockfile" ] || { echo "Cargo.lock missing from release tarball" >&2; exit 1; }
  flatpak-cargo-generator "$lockfile" -o cargo-sources.json
else
  echo "warning: flatpak-cargo-generator not found; regenerate cargo-sources.json from Cargo.lock before submitting" >&2
fi

entry="<release version=\"$version\" date=\"${date:-$(date -u +%F)}\"/>"
if grep -q "<release version=\"$version\"" "$metainfo"; then
  echo "metainfo already lists $version"
else
  sed -i -e "0,/^\( *\)<release /s||\1$entry\n\1<release |" "$metainfo"
fi

echo "manifest now at $version"
grep -n "url: https://github.com/$repo/archive\|sha256:" "$manifest"
grep -n "<release " "$metainfo"
