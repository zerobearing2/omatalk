# Helpers for scenarios, sourced from tools/vm/scenarios/*. Runs in the guest.
# The driver has already exported the Hyprland session and the GUEST_* env.
set -euo pipefail

PKG_NAME="omatalk-bin"
PLUGIN_LINK="$HOME/.config/omarchy/plugins/zerobearing.omatalk"
PLUGIN_TARGET="/usr/share/omatalk/omarchy-plugin/zerobearing.omatalk"
BIND_LINE='o.bind("F8", "Omatalk", "omatalk speak")'
MODEL_DIR="$HOME/.local/share/omatalk/models"
PACMAN_LOG="/var/log/pacman.log"

# The prompts in setup.sh and the curl-era installer read ASK_FROM, which is
# stdin when there is no terminal. Here stdin is the SSH stream, so answer yes
# from a file.
printf 'y\n' > "$HOME/vm/yes"
export ASK_FROM="$HOME/vm/yes"

step() {
  printf '\n[%ss] === %s\n' "$SECONDS" "$1"
}

pass() {
  printf '[%ss] PASS %s\n' "$SECONDS" "$1"
}

fail() {
  printf '[%ss] FAIL %s\n' "$SECONDS" "$1" >&2
  exit 1
}

# The scenario's setting must be present before anything is installed.
require_env() {
  local name
  for name in "$@"; do
    if [ -z "${!name:-}" ]; then
      fail "$name is not set; see the header of this scenario"
    fi
  done
}

# Copy the host's model cache into the place setup.sh looks, so the scenario
# does not fetch 350 MB. setup.sh still checks both files against its pins.
seed_models() {
  mkdir -p "$MODEL_DIR"
  cp /mnt/omatalk-models/kokoro-v1.0.onnx /mnt/omatalk-models/voices-v1.0.bin "$MODEL_DIR/"
}

installed_version() {
  pacman -Q "$PKG_NAME" 2>/dev/null
}

# True when the package is installed.
is_installed() {
  if pacman -Q "$PKG_NAME" >/dev/null 2>&1; then
    return 0
  fi
  return 1
}

pacman_log_lines() {
  wc -l < "$PACMAN_LOG"
}

daemon_pid() {
  systemctl --user show -p MainPID --value omatalk.service
}

# Run an install.sh the way a user does, from a variable rather than a pipe,
# so a failed curl never runs half a script. The environment (including
# OMATALK_DOWNLOAD_BASE) passes through.
run_install_script() {
  local url="$1"
  local script
  script="$(curl -fsSL "$url")"
  bash -c "$script"
}

# $1 is the pkgver, such as 0.12.3rc1.
assert_installed() {
  local want="$1"
  local got
  local pid
  local exe
  local link
  local wav

  if ! got="$(installed_version)"; then
    fail "$PKG_NAME is not installed"
  fi
  if [ "$got" != "$PKG_NAME $want-1" ]; then
    fail "pacman -Q says '$got', want '$PKG_NAME $want-1'"
  fi
  pass "pacman -Q: $got"

  pid="$(daemon_pid)"
  if [ "$pid" = "0" ]; then
    fail "omatalk.service has no main process"
  fi
  if ! exe="$(readlink "/proc/$pid/exe")"; then
    fail "cannot read the Daemon's executable"
  fi
  if [ "$exe" != "/usr/bin/omatalk" ]; then
    fail "the Daemon runs '$exe', want /usr/bin/omatalk with no (deleted)"
  fi
  pass "the Daemon (pid $pid) runs $exe"

  if ! omatalk status; then
    fail "omatalk status failed"
  fi
  pass "omatalk status"

  if ! link="$(readlink "$PLUGIN_LINK")"; then
    fail "$PLUGIN_LINK is not a link"
  fi
  if [ "$link" != "$PLUGIN_TARGET" ]; then
    fail "plugin link is '$link', want $PLUGIN_TARGET"
  fi
  pass "plugin link -> $PLUGIN_TARGET"

  if ! grep -qF "$BIND_LINE" "$HOME/.config/hypr/bindings.lua"; then
    fail "the F8 line is not in bindings.lua"
  fi
  pass "F8 bound in bindings.lua"

  wav="$(mktemp --suffix=.wav)"
  rm -f "$wav"
  if ! omatalk render --out "$wav" "Omatalk install check."; then
    fail "omatalk render failed"
  fi
  if [ ! -s "$wav" ]; then
    fail "omatalk render wrote no audio"
  fi
  pass "omatalk render wrote $(stat -c %s "$wav") bytes"
  rm -f "$wav"
}
