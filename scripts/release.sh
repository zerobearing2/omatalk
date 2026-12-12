#!/usr/bin/env bash
# Publish a release from master or a release-X.Y.x branch: a tag plus its
# GitHub Release, never a push to any branch.
#
#   VERSION=x.y.z scripts/release.sh rc      publishes vX.Y.Z-rc.N as a prerelease
#   VERSION=x.y.z scripts/release.sh stable  publishes vX.Y.Z, as latest only
#                                            when it is higher than the current latest
#
# On release-X.Y.x, VERSION must be X.Y.z. The version change and the release
# commit exist only in a temporary worktree. The commit is tagged, and only the
# tag is pushed. An RC is optional before a stable release. The release
# uploads the tarball, the omatalk-bin package built from the same binary, a
# .sha256 for each, and install.sh, stamped with the version and the package's
# SHA-256 and committed in the release commit.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
REPO="zerobearing2/omatalk"
TARBALL="omatalk-x86_64.tar.gz"
PACKAGE="omatalk-bin-x86_64.pkg.tar.zst"
# Until omatalk-bin is in OPR, no release takes releases/latest: taking it
# deploys the site and sends every curl user's `omatalk upgrade` to the shim,
# which needs the package. Delete this once OPR publishes, then promote with
# `gh release edit vX.Y.Z --latest && gh workflow run pages.yml`.
HOLD_LATEST="${OMATALK_HOLD_LATEST:-1}"

cd "$ROOT"
source scripts/lib.sh

die() {
  echo "$1" >&2
  exit 1
}

# True when x.y.z $1 is higher than x.y.z $2, compared number by number.
version_gt() {
  local a b i
  IFS=. read -r -a a <<< "$1"
  IFS=. read -r -a b <<< "$2"
  for i in 0 1 2; do
    if [ $((10#${a[$i]})) -gt $((10#${b[$i]})) ]; then
      return 0
    fi
    if [ $((10#${a[$i]})) -lt $((10#${b[$i]})) ]; then
      return 1
    fi
  done
  return 1
}

mode="${1:-}"
version="${VERSION:-}"

# Preflight: nothing changes until all of it passes.
if [ "$mode" != rc ] && [ "$mode" != stable ]; then
  die "usage: VERSION=x.y.z scripts/release.sh rc|stable"
fi

if [ -z "$version" ]; then
  die "VERSION is required, as x.y.z"
fi

if [[ ! "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
  die "VERSION must be exactly x.y.z, got: $version"
fi

branch="$(git rev-parse --abbrev-ref HEAD)"
if [[ "$branch" =~ ^release-([0-9]+)\.([0-9]+)\.x$ ]]; then
  branch_line="$((10#${BASH_REMATCH[1]})).$((10#${BASH_REMATCH[2]}))"
  IFS=. read -r -a version_parts <<< "$version"
  version_line="$((10#${version_parts[0]})).$((10#${version_parts[1]}))"
  if [ "$version_line" != "$branch_line" ]; then
    die "$branch releases $branch_line.z only, not $version"
  fi
elif [ "$branch" != master ]; then
  die "need branch master or release-X.Y.x, on $branch"
fi

if [ -n "$(git status --porcelain)" ]; then
  die "working tree is not clean; commit or stash first"
fi

if ! git fetch --quiet origin "$branch" --tags; then
  die "git fetch origin $branch --tags failed"
fi

head="$(git rev-parse HEAD)"
origin_head="$(git rev-parse "refs/remotes/origin/$branch")"
if [ "$head" != "$origin_head" ]; then
  die "$branch is not origin/$branch; pull or push first"
fi

base_tag="v$version"

if [ -n "$(git ls-remote --tags origin "refs/tags/$base_tag")" ]; then
  die "$base_tag already exists on origin"
fi

rc_refs="$(git ls-remote --tags origin "refs/tags/$base_tag-rc.*")"
highest_rc=0
while read -r _ ref; do
  if [ -z "$ref" ]; then
    continue
  fi
  n="${ref##*-rc.}"
  if [[ ! "$n" =~ ^[0-9]+$ ]]; then
    continue
  fi
  if [ "$ref" != "refs/tags/$base_tag-rc.$n" ]; then
    continue
  fi
  if [ $((10#$n)) -gt "$highest_rc" ]; then
    highest_rc=$((10#$n))
  fi
done <<EOF
$rc_refs
EOF

# Release commits never land on a branch, so GitHub cannot find the last
# release by walking back from the new tag. Name it: the highest stable tag
# below this version, which on a release line skips newer lines.
notes_start=""
stable_refs="$(git ls-remote --tags --refs origin 'refs/tags/v*')"
while read -r _ ref; do
  candidate="${ref#refs/tags/v}"
  if [[ ! "$candidate" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
    continue
  fi
  if ! version_gt "$version" "$candidate"; then
    continue
  fi
  if [ -z "$notes_start" ]; then
    notes_start="v$candidate"
  elif version_gt "$candidate" "${notes_start#v}"; then
    notes_start="v$candidate"
  fi
done <<EOF
$stable_refs
EOF
notes_args=()
if [ -n "$notes_start" ]; then
  notes_args=(--notes-start-tag "$notes_start")
fi

if [ "$mode" = rc ]; then
  release_version="$version-rc.$((highest_rc + 1))"
else
  release_version="$version"
fi

tag="v$release_version"
if git rev-parse --quiet --verify "refs/tags/$tag" > /dev/null; then
  die "local tag $tag already exists; git tag -d $tag"
fi

work_parent="$(mktemp -d)"
work="$work_parent/tree"
tag_created=0
tag_pushed=0

cleanup() {
  set +e
  cd "$ROOT"
  if [ "$tag_created" -eq 1 ] && [ "$tag_pushed" -eq 0 ]; then
    git tag -d "$tag" > /dev/null
  fi
  if [ -d "$work" ]; then
    git worktree remove --force "$work"
  fi
  git worktree prune
  rm -rf "$work_parent"
}
trap cleanup EXIT

# The rustc flags that keep the builder's directories out of the binary: each
# one is rewritten to a fixed path, the most specific last. An empty prefix
# would rewrite every path, so it is skipped.
remap_flags() {
  local flags="${RUSTFLAGS:-}"
  local pair
  local prefix
  for pair in "$HOME=/build/home" "${CARGO_HOME:-}=/build/cargo" \
    "${RUSTUP_HOME:-}=/build/rustup" "$work_parent=/build/release"; do
    prefix="${pair%%=*}"
    if [ -n "$prefix" ]; then
      flags="$flags --remap-path-prefix=$pair"
    fi
  done
  printf '%s\n' "$flags"
}

# Sets LATEST to the tag releases/latest names, or "" when no release exists
# (HTTP 404). Any other gh failure returns 1 with its first line in LATEST_ERROR.
read_latest() {
  local errors="$work_parent/gh.err"
  if LATEST="$(gh api "repos/$REPO/releases/latest" --jq .tag_name 2> "$errors")"; then
    return 0
  fi
  LATEST_ERROR="$(head -n 1 "$errors")"
  if grep -q 'HTTP 404' "$errors"; then
    LATEST=""
    return 0
  fi
  return 1
}

if ! read_latest; then
  die "could not read releases/latest ($LATEST_ERROR); nothing was pushed"
fi
latest_before="$LATEST"
if [ -n "$latest_before" ]; then
  if [[ ! "$latest_before" =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
    die "releases/latest is '$latest_before', not a vX.Y.Z tag; nothing was pushed"
  fi
fi

# Only a stable release higher than the current latest may take it. No
# release at all counts as lower than any version.
takes_latest=0
if [ "$mode" = stable ]; then
  if [ "$HOLD_LATEST" = 1 ]; then
    takes_latest=0
  elif [ -z "$latest_before" ]; then
    takes_latest=1
  elif version_gt "$version" "${latest_before#v}"; then
    takes_latest=1
  fi
fi

export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"

git worktree add --detach --quiet "$work" "$head"
cd "$work"

# Only inside [package]: the range ends at the next table header.
sed -i "/^\[package\]$/,/^\[/ s/^version = \".*\"$/version = \"$release_version\"/" Cargo.toml
if [ "$(cargo_version Cargo.toml)" != "$release_version" ]; then
  die "could not set the [package] version to $release_version"
fi
cargo update --workspace --offline --quiet

cargo test --locked
make lint

# The release binary builds in an empty target dir, so nothing compiled
# elsewhere, under other paths, is linked in. CARGO_ENCODED_RUSTFLAGS beats
# RUSTFLAGS, so a builder's own value would drop the remaps.
release_target="$work_parent/target"
env -u CARGO_ENCODED_RUSTFLAGS CARGO_TARGET_DIR="$release_target" \
  RUSTFLAGS="$(remap_flags)" scripts/build.sh

# The package's pkgver has no hyphen: 0.10.0-rc.1 is 0.10.0rc1, which sorts
# below 0.10.0. The package's plugin manifest carries that form, X.Y.ZrcN, and
# the tarball's carries X.Y.Z-rc.N.
pkgver="${release_version/-rc./rc}"
commit_epoch="$(git log -1 --format=%ct "$head")"
if ! build_package "$work" "$release_target/release/omatalk" "$pkgver" \
  "$work_parent/package" "$commit_epoch"; then
  die "could not build the package; nothing was pushed"
fi
mv "$PACKAGE_FILE" "$PACKAGE"
sha256sum "$PACKAGE" > "$PACKAGE.sha256"

for asset in "$TARBALL" "$TARBALL.sha256" "$PACKAGE" "$PACKAGE.sha256"; do
  if [ ! -f "$asset" ]; then
    die "missing $asset after build"
  fi
done

# The tag's install.sh is the uploaded one: it names this version and pins the
# package built above.
read -r package_sha256 _ < "$PACKAGE.sha256"
if ! stamp_installer install.sh "$release_version" "$package_sha256"; then
  die "could not stamp install.sh; nothing was pushed"
fi

git add Cargo.toml Cargo.lock install.sh
git commit --quiet -m "Release $tag"
git tag "$tag"
tag_created=1

if ! git push --quiet origin "refs/tags/$tag"; then
  die "could not push $tag; nothing was published"
fi
tag_pushed=1

if [ "$mode" = rc ]; then
  channel=(--prerelease --latest=false)
elif [ "$takes_latest" -eq 1 ]; then
  channel=(--latest)
else
  channel=(--latest=false)
  if [ "$HOLD_LATEST" = 1 ]; then
    echo "Releases are held until omatalk-bin is in OPR; $tag does not take releases/latest."
  else
    echo "$tag is not higher than latest $latest_before; it does not take releases/latest."
  fi
fi

if ! gh release create "$tag" --repo "$REPO" --verify-tag --title "$tag" \
  --generate-notes "${notes_args[@]}" "${channel[@]}" \
  "$TARBALL" "$TARBALL.sha256" "$PACKAGE" "$PACKAGE.sha256" install.sh; then
  echo "$tag is pushed but its GitHub Release was not created." >&2
  echo "Retry the gh release create, or delete the tag: git push origin :refs/tags/$tag" >&2
  exit 1
fi

if ! read_latest; then
  die "could not read releases/latest after publishing $tag ($LATEST_ERROR)"
fi
latest_after="$LATEST"

if [ "$takes_latest" -eq 1 ]; then
  if [ "$latest_after" != "$tag" ]; then
    die "$tag is published, but releases/latest is '$latest_after', not $tag"
  fi
else
  if [ "$latest_after" != "$latest_before" ]; then
    die "$tag is published, but releases/latest moved from '$latest_before' to '$latest_after'"
  fi
fi

echo "Released $tag"
if [ "$mode" = rc ]; then
  echo "Test it with a local omatalk-bin recipe; see Release in AGENTS.md."
fi
