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
# installed-package list out of .BUILDINFO.
build_package() {
  local root="$1"
  local binary="$2"
  local pkgver="$3"
  local dest="$4"
  local epoch="${5:-$(date +%s)}"
  local stage
  local built

  stage="$(mktemp -d)"
  cp "$root"/packaging/omatalk-bin/* "$stage/"
  cp "$binary" "$stage/omatalk"
  cp "$root/systemd/omatalk.service" "$root/LICENSE" "$stage/"
  stage_plugin "$root" "$stage/plugin" "$pkgver"
  tar -cf "$stage/omarchy-plugin.tar" -C "$stage/plugin" "$PLUGIN_ID"

  mkdir -p "$dest"
  if ! env -C "$stage" \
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
