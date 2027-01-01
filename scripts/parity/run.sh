#!/usr/bin/env bash
# Contract parity against Motrix itself.
#
#   MOTRIX_DIR=/path/to/motrix scripts/parity/run.sh
#
# The Motrix side runs the original TypeScript (format-bytes, effective-limits,
# tray speed labels/speedometer SVG, protocol catalogues, locale keys) through tsx; the Rotrix side runs the same
# cases through `rotrix-parity`. Any difference fails the run.
set -uo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo="$(cd "$here/../.." && pwd)"
motrix="${MOTRIX_DIR:-$repo/../motrix}"
out="${PARITY_OUT:-/tmp/rotrix-parity}"
tsx="${TSX_BIN:-tsx}"

if [ ! -d "$motrix/src/shared" ]; then
  echo "parity: Motrix checkout not found at $motrix (set MOTRIX_DIR)" >&2
  exit 2
fi
if ! command -v "$tsx" >/dev/null 2>&1; then
  echo "parity: tsx not found (set TSX_BIN), e.g. npm i -g tsx" >&2
  exit 2
fi

mkdir -p "$out"
# Motrix's tray modules import `electron`; the pure helpers the harness diffs
# never call it, so a stand-in module is resolved in its place.
export NODE_OPTIONS="${NODE_OPTIONS:-} --import $here/electron-register.mjs"
MOTRIX_DIR="$motrix" "$tsx" --tsconfig "$motrix/tsconfig.json" "$here/motrix-side.mts" "$out" || exit 3

cargo build -q -p rotrix-parity || exit 3
"$repo/target/debug/rotrix-parity" calc "$out/cases.json" "$out/actual.json" || exit 3
"$repo/target/debug/rotrix-parity" catalog "$out/catalog-actual.json" || exit 3

python3 "$here/compare.py" "$out"
