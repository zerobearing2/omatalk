#!/usr/bin/env bash
# Install the omatalk-bin package of this release, then run `omatalk setup`.
# Rerunning it upgrades to this release, or says the install is up to date.
#
#   curl -fsSL https://omatalk.zerobearing.com/install.sh | bash
#
# scripts/release.sh stamps the two pins below into the copy it uploads. The
# copy on master is unreleased and refuses to run. Everything but the pins and
# function definitions is inside main, so a truncated download runs nothing.
#
# Env: OMATALK_DOWNLOAD_BASE  a folder URL holding the package (default: this
#                             release's GitHub assets); plain http is allowed
#                             only here
#      ASK_FROM               where pacman's prompt reads its answers (default
#                             /dev/tty; without one, pacman runs --noconfirm)
set -euo pipefail

VERSION="0.13.0-rc.1"
PKG_SHA256="b7e5605356992a79c87865591fbf1810fbdf2ed440d5a480ad8e656f128f5607"

REPO="zerobearing2/omatalk"
PACKAGE="omatalk-bin-x86_64.pkg.tar.zst"
PKG_NAME="omatalk-bin"
PKGREL="1"
OMATALK_BIN="${OMATALK_BIN:-/usr/bin/omatalk}"
WORK=""

msg() {
  printf '\033[1;32m==>\033[0m %s\n' "$1"
}

cleanup() {
  if [ -n "$WORK" ]; then
    rm -rf "$WORK"
  fi
}

report_failed_install() {
  msg "pacman could not install $PKG_NAME. If it reported missing or outdated dependencies, run omarchy update, then rerun this command"
}

main() {
  local pkgver
  local target
  local installed
  local order
  local base
  local protos
  local url
  local file
  local got
  local answers

  if ! command -v omarchy >/dev/null 2>&1; then
    msg "Omatalk requires Omarchy. Install Omarchy, then rerun."
    exit 1
  fi

  if [[ ! "$VERSION" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-rc\.[0-9]+)?$ ]]; then
    msg "This install.sh is unreleased (version $VERSION); nothing was changed"
    exit 1
  fi

  # 0.12.3-rc.1 is the tag; its package version is 0.12.3rc1, which sorts below
  # 0.12.3.
  pkgver="${VERSION/-rc./rc}"
  target="$pkgver-$PKGREL"

  if installed="$(pacman -Q "$PKG_NAME" 2>/dev/null)"; then
    installed="${installed#* }"
    # An OPR pkgrel bump (0.12.3-2) is the same release as 0.12.3-1, so only
    # the pkgver is compared.
    order="$(vercmp "${installed%-*}" "$pkgver")"
    if [ "$order" -eq 0 ]; then
      msg "$PKG_NAME $installed is up to date"
      exec "$OMATALK_BIN" setup
    fi
    if [ "$order" -gt 0 ]; then
      msg "$PKG_NAME $installed is newer than $target; not downgrading. Nothing was changed"
      exit 1
    fi
  fi

  if [ -n "${OMATALK_DOWNLOAD_BASE:-}" ]; then
    base="${OMATALK_DOWNLOAD_BASE%/}"
    protos="=http,https"
  else
    base="https://github.com/$REPO/releases/download/v$VERSION"
    protos="=https"
  fi
  url="$base/$PACKAGE"

  WORK="$(mktemp -d)"
  trap cleanup EXIT
  file="$WORK/$PACKAGE"

  msg "Downloading $url"
  if ! curl --fail --silent --show-error --location \
    --proto "$protos" --proto-redir "$protos" --tlsv1.2 --max-redirs 5 \
    --connect-timeout 30 --max-time 3600 \
    -o "$file" "$url"; then
    msg "Could not download $PACKAGE; nothing was changed"
    exit 1
  fi

  # The pin is checked by comparing digests: sha256sum -c would trust a
  # checksum file that came with the download.
  if ! got="$(sha256sum "$file")"; then
    msg "Could not hash $PACKAGE; nothing was changed"
    exit 1
  fi
  got="${got%% *}"
  if [ "$got" != "$PKG_SHA256" ]; then
    msg "$PACKAGE has SHA-256 $got, not the pinned $PKG_SHA256; nothing was changed"
    exit 1
  fi

  msg "Installing $PKG_NAME $target (SHA-256 $got)"
  answers="${ASK_FROM:-/dev/tty}"
  if { : < "$answers"; } 2>/dev/null; then
    if ! sudo pacman -U "$file" < "$answers"; then
      report_failed_install
      exit 1
    fi
  else
    if ! sudo pacman -U --noconfirm "$file"; then
      report_failed_install
      exit 1
    fi
  fi

  cleanup
  trap - EXIT
  exec "$OMATALK_BIN" setup
}

main "$@"
