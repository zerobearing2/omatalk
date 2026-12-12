#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

for f in manifest.json BarWidget.qml Panel.qml LICENSE; do
  if [[ ! -f $f ]]; then
    echo "missing $f" >&2
    exit 1
  fi
done

link=$(find . -type l -print -quit)
if [[ -n $link ]]; then
  echo "symlinks are not allowed in the plugin tree: $link" >&2
  exit 1
fi

id=$(jq -r '.id' manifest.json)
if [[ $id != zerobearing.omatalk ]]; then
  echo "manifest id must stay zerobearing.omatalk" >&2
  exit 1
fi

# scripts/build.sh stamps the release version into the packaged copy.
ver=$(jq -r '.version' manifest.json)
if [[ $ver != 0.0.0-dev ]]; then
  echo "manifest version in the tree must stay 0.0.0-dev, got: $ver" >&2
  exit 1
fi

if command -v omarchy >/dev/null 2>&1; then
  omarchy plugin validate "$ROOT"
else
  echo "skip: omarchy plugin validate (omarchy not on PATH)"
fi

runner=""
for candidate in /usr/lib/qt6/bin/qmltestrunner "$(command -v qmltestrunner || true)"; do
  if [[ -n $candidate && -x $candidate ]]; then
    runner=$candidate
    break
  fi
done

if [[ -z $runner ]]; then
  if [[ -n ${CI:-} ]]; then
    echo "qmltestrunner is required in CI" >&2
    exit 1
  fi
  echo "skip: qmltestrunner not installed"
  exit 0
fi

log=$(mktemp)
trap 'rm -f "$log"' EXIT

status=0
if ! QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software \
  "$runner" -input "$ROOT/tests/qml" -import "$ROOT/tests/qml/imports" -o -,txt \
  >"$log" 2>&1; then
  status=1
fi
cat "$log"

if [[ $status -ne 0 ]]; then
  exit 1
fi

# A QML warning means a binding or lookup failed, even when every test passes.
if grep -q '^QWARN' "$log"; then
  echo "QML tests passed but printed warnings; fix them:" >&2
  grep '^QWARN' "$log" >&2
  exit 1
fi
