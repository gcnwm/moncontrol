#!/usr/bin/env bash
# Runs the app flows (crates/moncontrol-app/tests/app.rs), each exactly once.
# Usage: scripts/app-flows.sh        APP_FLOW_SHARDS=<n> sets the number of processes (default 16)
#
# The flows share process-wide fakes, so in one process they run one at a time. They mostly wait
# for the interface to settle and use little CPU, so several processes run them at once, even on a
# small CI machine. Needs no research/ and never touches the monitor.
set -euo pipefail
cd "$(dirname "$0")/.."

shards="${APP_FLOW_SHARDS:-16}"
if ! [[ "$shards" =~ ^[1-9][0-9]*$ ]]; then
  echo "APP_FLOW_SHARDS must be a positive number, not '$shards'" >&2
  exit 2
fi

logs="$(mktemp -d)"
trap 'rm -rf "$logs"' EXIT
trap 'kill $(jobs -p) 2>/dev/null; exit 130' INT TERM

# `--workspace`, as everywhere else, so nothing is built twice with other features.
cargo test -q --workspace --test app -- --list | tr -d '\r' | sed -n 's/: test$//p' > "$logs/flows"
flows="$(wc -l < "$logs/flows" | tr -d ' ')"
if [[ "$flows" -eq 0 ]]; then
  echo "no tests found in tests/app.rs" >&2
  exit 1
fi

pids=()
for ((k = 0; k < shards && k < flows; k++)); do
  shard=()
  while IFS= read -r test; do shard+=("$test"); done < <(awk -v n="$shards" -v k="$k" 'NR % n == k' "$logs/flows")
  cargo test --workspace --test app -- --exact "${shard[@]}" > "$logs/$k.log" 2>&1 &
  pids+=("$!")
done

failed=0
for k in "${!pids[@]}"; do
  if ! wait "${pids[$k]}"; then
    failed=1
    cat "$logs/$k.log"
  fi
done
[[ "$failed" -eq 0 ]] || exit 1

# A renamed or filtered-out flow would otherwise be skipped without an error.
ran="$(cat "$logs"/*.log | awk '/^test result:/ { n += $4 } END { print n + 0 }')"
if [[ "$ran" -ne "$flows" ]]; then
  echo "tests/app.rs has $flows tests but $ran ran" >&2
  exit 1
fi
echo "test result: ok. $ran passed in $shards processes"
