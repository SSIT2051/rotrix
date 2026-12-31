#!/usr/bin/env bash
# The gate this port is checked with: formatting, lints, tests, contract parity
# against a Motrix checkout, and the recorded HTTP replay.
#
#   MOTRIX_DIR=/path/to/motrix scripts/gate.sh
set -uo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo="$(cd "$here/.." && pwd)"
cd "$repo"

step() { printf '\n== %s ==\n' "$1"; }

step "fmt"
cargo fmt --all -- --check || exit 1

step "clippy"
cargo clippy --workspace --all-targets -- -D warnings || exit 1

step "tests"
cargo test --workspace || exit 1

if [ -n "${MOTRIX_DIR:-}" ]; then
  step "parity against Motrix"
  MOTRIX_DIR="$MOTRIX_DIR" "$here/parity/run.sh" || exit 1
else
  step "parity against Motrix (skipped: set MOTRIX_DIR)"
fi

if command -v rust-anything >/dev/null 2>&1 && [ -d rust/app-cases ]; then
  step "recorded HTTP replay"
  cargo build -q -p rotrix-server || exit 1
  # Recorded directory cases expect this fixture tree to exist.
  mkdir -p /tmp/rotrix-appcases/dirs/alpha /tmp/rotrix-appcases/dirs/beta
  rust-anything app replay . --build "env ROTRIX_HOME=/tmp/rotrix-gate ROTRIX_ACCENT_COLOR=#3584e4 ./target/debug/rotrixd --host 127.0.0.1 --port {port}" || exit 1

  # `gate` is rust-anything's definition of done for a hand-translated port: it
  # builds rust/ (the app entry point), replays the same recorded cases and adds
  # the checks `app replay` does not run (fmt, clippy, unsafe, ported, lockfile).
  step "rust-anything gate"
  cargo build -q -p rotrix-app || exit 1
  rust-anything gate . --build "env ROTRIX_HOME=/tmp/rotrix-gate ROTRIX_ACCENT_COLOR=#3584e4 ROTRIX_PORT={port} target/debug/rotrix-app" || exit 1
else
  step "recorded HTTP replay (skipped: rust-anything not installed)"
fi

printf '\ngate: ok\n'
