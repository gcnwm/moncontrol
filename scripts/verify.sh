#!/usr/bin/env bash
# The checks a change must pass before review. Offline; never touches the monitor.
# Usage: scripts/verify.sh [--no-app]   (--no-app skips `nsh check`, e.g. on hosts without nsh)
#
# Builds the tests once, then runs the checks at the same time. Every test runs exactly once;
# scripts/app-flows.sh splits the app flows (tests/app.rs) over several processes.
set -euo pipefail
cd "$(dirname "$0")/.."

if [[ ! -d research/golden ]]; then
  echo "research/ is missing: the offline tests read its captures and golden vectors." >&2
  echo "Without it, run the checks CONTRIBUTING.md lists under \"Without research/\"." >&2
  exit 2
fi

logs="$(mktemp -d)"
trap 'rm -rf "$logs"' EXIT
trap 'kill $(jobs -p) 2>/dev/null; exit 130' INT TERM

cargo fmt --all -- --check
cargo test --workspace --no-run

# Every integration test except app.rs, by target name, so a new file is picked up by itself.
others=()
for file in crates/*/tests/*.rs; do
  name="$(basename "$file" .rs)"
  [[ "$name" == app ]] || others+=(--test "$name")
done

names=()
pids=()
start() {
  local name="$1"
  shift
  "$@" > "$logs/$name.log" 2>&1 &
  names+=("$name")
  pids+=("$!")
}

start app-flows scripts/app-flows.sh
start tests cargo test --workspace --no-fail-fast --lib --bins --examples "${others[@]}"
start doctests cargo test --workspace --no-fail-fast --doc
start clippy cargo clippy --workspace --all-targets -- -D warnings
if [[ "${1:-}" != "--no-app" ]]; then
  start nsh-check bash -c 'cd crates/moncontrol-app && nsh check'
fi

failed=0
for i in "${!pids[@]}"; do
  if wait "${pids[$i]}"; then
    echo "ok      ${names[$i]}"
  else
    failed=1
    echo "FAILED  ${names[$i]}"
    cat "$logs/${names[$i]}.log"
  fi
done

[[ "$failed" -eq 0 ]] || exit 1
echo "verify: ok ($(cat "$logs"/*.log | awk '/^test result:/ { n += $4 } END { print n + 0 }') tests)"
