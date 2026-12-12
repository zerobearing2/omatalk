# Helpers for scenarios, sourced from tools/vm/scenarios/*. Runs in the guest.
# The driver has already exported the Hyprland session and the GUEST_* env.
set -euo pipefail

PKG_NAME="omatalk-bin"
PLUGIN_LINK="$HOME/.config/omarchy/plugins/zerobearing.omatalk"
PLUGIN_TARGET="/usr/share/omatalk/omarchy-plugin/zerobearing.omatalk"
BIND_LINE='o.bind("F8", "Omatalk", "omatalk speak")'
MODEL_DIR="$HOME/.local/share/omatalk/models"
PACMAN_LOG="/var/log/pacman.log"

# GUEST_REAL_TTY=1 runs the install the way a person at a terminal does: sudo
# asks for the password, pacman asks its own [Y/n], and setup asks about F8, all
# on a pty. Only scenarios that set REAL_TTY_OK=1 before sourcing this file
# support it; the others call sudo directly and need the NOPASSWD sudoers.
GUEST_PASSWORD="omarchy"

real_tty() {
  if [ "${GUEST_REAL_TTY:-0}" = "1" ]; then
    return 0
  fi
  return 1
}

# The prompts in setup.sh and the curl-era installer read ASK_FROM, which is
# stdin when there is no terminal. Here stdin is the SSH stream, so answer yes
# from a file. With a real terminal ASK_FROM stays unset, and they read the tty.
if real_tty; then
  unset ASK_FROM
else
  printf 'y\n' > "$HOME/vm/yes"
  export ASK_FROM="$HOME/vm/yes"
fi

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

if real_tty; then
  if [ "${REAL_TTY_OK:-0}" != "1" ]; then
    fail "GUEST_REAL_TTY=1 is not supported by this scenario; it calls sudo with no terminal"
  fi
fi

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

# Count the times a prompt's text appears in the pty output so far.
count_in_pty_log() {
  local text="$1"
  local matches
  if matches="$(grep -oF -- "$text" "$PTY_LOG")"; then
    wc -l <<< "$matches"
  else
    echo 0
  fi
}

# Type a line to the pty. The command may have exited, which is no error here.
type_to_pty() {
  if printf '%s\n' "$1" >&3; then
    return 0
  fi
  return 0
}

# Run a command on a pty, the way a terminal would, and answer its prompts when
# they appear: the password for sudo's, "y" for each [Y/n]. Input typed ahead of
# a prompt is lost (sudo flushes it), so each answer waits for its prompt. The
# output is in $PTY_LOG, and the return value is the command's exit status.
run_in_pty() {
  local command="$1"
  local fifo
  local pid
  local seen
  local passwords=0
  local confirms=0
  local status

  PTY_LOG="$(mktemp)"
  fifo="$(mktemp -u)"
  mkfifo "$fifo"
  script -qefc "$command" /dev/null < "$fifo" > "$PTY_LOG" 2>&1 &
  pid=$!
  exec 3> "$fifo"

  # A write after the command exited would otherwise kill this shell.
  trap '' PIPE
  while kill -0 "$pid" 2>/dev/null; do
    seen="$(count_in_pty_log "password for")"
    if [ "$seen" -gt "$passwords" ]; then
      passwords="$seen"
      type_to_pty "$GUEST_PASSWORD"
    fi
    seen="$(count_in_pty_log "[Y/n]")"
    if [ "$seen" -gt "$confirms" ]; then
      confirms="$seen"
      type_to_pty y
    fi
    sleep 0.3
  done
  trap - PIPE

  if wait "$pid"; then
    status=0
  else
    status=$?
  fi
  exec 3>&-
  rm -f "$fifo"
  cat "$PTY_LOG"
  return "$status"
}

# Run an install.sh the way a user does, from a variable rather than a pipe,
# so a failed curl never runs half a script. The environment (including
# OMATALK_DOWNLOAD_BASE) passes through. With GUEST_REAL_TTY=1 it runs on a pty
# and the output is also in $PTY_LOG.
run_install_script() {
  local url="$1"
  local script
  script="$(curl -fsSL "$url")"
  if real_tty; then
    run_in_pty "bash -c $(printf %q "$script")"
  else
    bash -c "$script"
  fi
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
