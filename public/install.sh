#!/usr/bin/env bash
# Thin, stable dispatcher: fetches the install.sh that shipped with the
# latest release and execs it. This file should rarely need to change;
# the real installer lives at the repo root and evolves with the project,
# one release at a time.
#
# Both halves are safe against a truncated download. The dispatcher's own
# body is inside main, so a cut-off copy of this file runs nothing. The
# fetched script is held in a variable and run only when curl finished, so a
# cut-off release asset runs nothing either.
set -euo pipefail

REPO="zerobearing2/omatalk"

main() {
  local url="https://github.com/$REPO/releases/latest/download/install.sh"
  local script

  if ! script="$(curl --proto =https --proto-redir =https --tlsv1.2 -fsSL "$url")"; then
    echo "Could not fetch $url; nothing was changed" >&2
    exit 1
  fi
  if [ -z "$script" ]; then
    echo "$url is empty; nothing was changed" >&2
    exit 1
  fi

  # bash -c "$script" rather than curl | bash: leaves stdin free for the
  # fetched script's own interactive prompts instead of consuming it as source.
  exec bash -c "$script"
}

main "$@"
