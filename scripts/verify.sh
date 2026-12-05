#!/usr/bin/env bash
# The checks a change must pass before review. Offline; never touches the monitor.
# Usage: scripts/verify.sh [--no-app]   (--no-app skips `nsh check`, e.g. on hosts without nsh)
set -euo pipefail
cd "$(dirname "$0")/.."

if [[ ! -d research/golden ]]; then
  echo "research/ is missing: the offline tests read its captures and golden vectors." >&2
  echo "Restore it first (see research/README.md on the NAS copy)." >&2
  exit 2
fi

cargo test --workspace --no-fail-fast
cargo clippy --workspace --all-targets -- -D warnings
if [[ "${1:-}" != "--no-app" ]]; then
  (cd crates/moncontrol-app && nsh check)
fi
echo "verify: ok"
