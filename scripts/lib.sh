# The [package] version in a Cargo.toml, never a dependency's.
cargo_version() {
  local manifest="$1"
  local version
  version="$(awk '
    /^\[/ {
      in_package = ($0 == "[package]")
    }
    in_package && /^version = "/ {
      sub(/^version = "/, "")
      sub(/".*$/, "")
      print
      exit
    }
  ' "$manifest")"
  if [ -z "$version" ]; then
    echo "could not read the [package] version from $manifest" >&2
    return 1
  fi
  printf '%s\n' "$version"
}

installer_pin() {
  local script="$1"
  local name="$2"
  local line
  while IFS= read -r line; do
    case "$line" in
      "$name=\""*)
        line="${line#"$name=\""}"
        printf '%s\n' "${line%\"}"
        return 0
        ;;
    esac
  done < "$script"
  echo "$script has no $name= pin" >&2
  return 1
}

# Stamp a release's version and its package's SHA-256 into the VERSION= and
# PKG_SHA256= lines of an install.sh, then check that both took. Both values
# are checked first, so they need no escaping in sed.
#   stamp_installer <install.sh> <version> <sha256>
stamp_installer() {
  local script="$1"
  local version="$2"
  local sha256="$3"

  if [[ ! "$sha256" =~ ^[0-9a-f]{64}$ ]]; then
    echo "not a SHA-256 to stamp: '$sha256'" >&2
    return 1
  fi
  if [[ ! "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-rc\.[0-9]+)?$ ]]; then
    echo "not a release version to stamp: '$version'" >&2
    return 1
  fi

  sed -i \
    -e "s/^VERSION=\".*\"\$/VERSION=\"$version\"/" \
    -e "s/^PKG_SHA256=\".*\"\$/PKG_SHA256=\"$sha256\"/" \
    "$script"
  if [ "$(installer_pin "$script" VERSION)" != "$version" ]; then
    echo "could not stamp VERSION into $script" >&2
    return 1
  fi
  if [ "$(installer_pin "$script" PKG_SHA256)" != "$sha256" ]; then
    echo "could not stamp PKG_SHA256 into $script" >&2
    return 1
  fi
  if ! bash -n "$script"; then
    echo "$script does not parse after stamping" >&2
    return 1
  fi
}

PLUGIN_ID="zerobearing.omatalk"
PLUGIN_FILES=(manifest.json BarWidget.qml Panel.qml LICENSE)

stage_plugin() {
  local root="$1"
  local dest="$2"
  local version="$3"
  local source="$root/plugin/$PLUGIN_ID"
  local target="$dest/$PLUGIN_ID"
  local version_line='^( *"version": ")[^"]*(",?)$'
  local file
  local line
  local stamped=0

  mkdir -p "$target"
  for file in "${PLUGIN_FILES[@]}"; do
    if [ ! -f "$source/$file" ]; then
      echo "missing plugin file $source/$file" >&2
      return 1
    fi
    cp "$source/$file" "$target/$file"
  done

  : > "$target/manifest.json"
  while IFS= read -r line; do
    if [[ "$line" =~ $version_line ]]; then
      line="${BASH_REMATCH[1]}$version${BASH_REMATCH[2]}"
      stamped=1
    fi
    printf '%s\n' "$line" >> "$target/manifest.json"
  done < "$source/manifest.json"
  if [ "$stamped" -ne 1 ]; then
    echo "no version line in $source/manifest.json" >&2
    return 1
  fi
}

# Stage the recipe's inputs and run makepkg: the one build of omatalk-bin, for
# scripts/dev-install.sh and scripts/release.sh. Leaves the package in the
# directory $dest, and its path in PACKAGE_FILE.
#   build_package <root> <binary> <pkgver> <dest> [source-date-epoch]
# The package carries no trace of the builder. makepkg runs on the repo's own
# config, whose PACKAGER and stand-in pacman keep the builder's name and its
# installed-package list out of .BUILDINFO. makepkg restores these variables
# from the environment over any config, so the build drops them and sets
# PKGDEST itself.
# The staging directory is $dest.stage, inside the caller's own temp tree, so
# the caller's cleanup removes it even when an interrupt skips this function's.
# Callers test this function in an `if`, which turns errexit off inside it, so
# every step is guarded by hand.
build_package() {
  local root="$1"
  local binary="$2"
  local pkgver="$3"
  local dest="$4"
  local epoch="${5:-$(date +%s)}"
  local stage="$dest.stage"
  local built

  if [ ! -f "$binary" ]; then
    echo "missing binary $binary" >&2
    return 1
  fi

  rm -rf "$stage"
  if ! mkdir -p "$stage" "$dest"; then
    echo "could not create $stage" >&2
    return 1
  fi
  if ! cp "$root"/packaging/omatalk-bin/* "$stage/"; then
    rm -rf "$stage"
    echo "could not stage the recipe from $root/packaging/omatalk-bin" >&2
    return 1
  fi
  if ! cp "$binary" "$stage/omatalk"; then
    rm -rf "$stage"
    echo "could not stage the binary $binary" >&2
    return 1
  fi
  if ! cp "$root/systemd/omatalk.service" "$root/LICENSE" "$stage/"; then
    rm -rf "$stage"
    echo "could not stage the unit and LICENSE from $root" >&2
    return 1
  fi
  if ! stage_plugin "$root" "$stage/plugin" "$pkgver"; then
    rm -rf "$stage"
    echo "could not stage the plugin" >&2
    return 1
  fi
  if ! tar -cf "$stage/omarchy-plugin.tar" -C "$stage/plugin" "$PLUGIN_ID"; then
    rm -rf "$stage"
    echo "could not pack the plugin" >&2
    return 1
  fi

  if ! env -C "$stage" \
    -u PACKAGER -u PKGEXT -u SRCEXT -u CARCH -u BUILDDIR -u SRCDEST \
    -u SRCPKGDEST -u LOGDEST -u GPGKEY \
    SOURCE_DATE_EPOCH="$epoch" \
    OMATALK_PKGVER="$pkgver" \
    PKGDEST="$dest" \
    makepkg --noprogressbar --config "$root/packaging/build/makepkg.conf"; then
    rm -rf "$stage"
    echo "makepkg failed" >&2
    return 1
  fi
  rm -rf "$stage"

  PACKAGE_FILE=""
  for built in "$dest"/omatalk-bin-*.pkg.tar.zst; do
    PACKAGE_FILE="$built"
  done
  if [ ! -f "$PACKAGE_FILE" ]; then
    echo "makepkg built no package in $dest" >&2
    return 1
  fi
}
