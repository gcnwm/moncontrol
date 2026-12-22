#!/usr/bin/env bash
# The checks a change must pass before review. Offline; never touches the monitor.
# Usage: scripts/verify.sh [--no-app]   (--no-app skips `nsh check`, e.g. on hosts without nsh)
#
# Builds the tests once, then runs the checks at the same time. The app flows (tests/app.rs)
# share process-wide fakes, so they run one at a time in a process; they are split over
# VERIFY_SHARDS processes (default 4). Every test still runs exactly once.
set -euo pipefail
cd "$(dirname "$0")/.."

if [[ ! -d research/golden ]]; then
  echo "research/ is missing: the offline tests read its captures and golden vectors." >&2
  echo "Restore it first (see research/README.md on the NAS copy)." >&2
  exit 2
fi

shards="${VERIFY_SHARDS:-4}"
if ! [[ "$shards" =~ ^[1-9][0-9]*$ ]]; then
  echo "VERIFY_SHARDS must be a positive number, not '$shards'" >&2
  exit 2
fi

logs="$(mktemp -d)"
trap 'rm -rf "$logs"' EXIT
trap 'kill $(jobs -p) 2>/dev/null; exit 130' INT TERM

cargo test --workspace --no-run

# Every integration test except app.rs, by target name, so a new file is picked up by itself.
others=()
for file in crates/*/tests/*.rs; do
  name="$(basename "$file" .rs)"
  [[ "$name" == app ]] || others+=(--test "$name")
done

cargo test -q --workspace --test app -- --list | tr -d '\r' | sed -n 's/: test$//p' > "$logs/flows"
flows="$(wc -l < "$logs/flows" | tr -d ' ')"
if [[ "$flows" -eq 0 ]]; then
  echo "no tests found in tests/app.rs" >&2
  exit 1
fi

names=()
pids=()
start() {
  local name="$1"
  shift
  "$@" > "$logs/$name.log" 2>&1 &
  names+=("$name")
  pids+=("$!")
}

for ((k = 0; k < shards && k < flows; k++)); do
  shard=()
  while IFS= read -r test; do shard+=("$test"); done < <(awk -v n="$shards" -v k="$k" 'NR % n == k' "$logs/flows")
  start "app-$k" cargo test --workspace --test app -- --exact "${shard[@]}"
done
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

# A renamed or filtered-out flow would otherwise be skipped without an error.
passed() { cat "$@" | awk '/^test result:/ { n += $4 } END { print n + 0 }'; }
ran="$(passed "$logs"/app-*.log)"
if [[ "$failed" -eq 0 && "$ran" -ne "$flows" ]]; then
  echo "tests/app.rs has $flows tests but $ran ran" >&2
  failed=1
fi
[[ "$failed" -eq 0 ]] || exit 1
echo "verify: ok ($(passed "$logs"/*.log) tests)"
