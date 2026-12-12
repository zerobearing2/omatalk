#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
source scripts/lib.sh

die() {
  echo "error: $1" >&2
  exit 1
}

newest_tag_version() {
  local tag
  local version
  local best=""
  while IFS= read -r tag; do
    if [[ ! "$tag" =~ ^v([0-9]+\.[0-9]+\.[0-9]+)(-rc\.([0-9]+))?$ ]]; then
      continue
    fi
    version="${BASH_REMATCH[1]}${BASH_REMATCH[3]:+rc${BASH_REMATCH[3]}}"
    if [ -z "$best" ] || [ "$(vercmp "$version" "${best#* }")" -gt 0 ]; then
      best="$tag $version"
    fi
  done <<< "$(git tag --list 'v*')"
  printf '%s\n' "$best"
}

for tool in makepkg vercmp sudo pacman; do
  if ! command -v "$tool" >/dev/null 2>&1; then
    die "$tool is required; nothing was changed"
  fi
done

newest="$(newest_tag_version)"
if [ -z "$newest" ]; then
  die "no vX.Y.Z or vX.Y.Z-rc.N tag in this clone; run: git fetch --tags. Nothing was changed"
fi
tag="${newest% *}"
base="${newest#* }"
pkgver="$base.r$(git rev-list --count "$tag..HEAD").g$(git rev-parse --short HEAD)"
if [ "$(vercmp "$pkgver" "$base")" -ne 1 ]; then
  die "$pkgver does not sort above $base; nothing was changed"
fi

cargo build --release --locked

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
if ! build_package "$ROOT" "${CARGO_TARGET_DIR:-$ROOT/target}/release/omatalk" "$pkgver" "$work/out"; then
  die "could not build the package; nothing was changed"
fi

sudo pacman -U "$PACKAGE_FILE"
printf 'Dev package active: omatalk-bin %s, omatalk %s\n' "$pkgver" "$(/usr/bin/omatalk version)"
