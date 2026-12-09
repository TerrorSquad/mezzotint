#!/usr/bin/env bash
# The monkey (M32 Task 7) by hand: long seeded walks on the test window, or one walk replayed.
#   mise run monkey                          50 seeds x 2000 steps
#   mise run monkey -- --seeds 20 --steps 500 --seed 7
#   mise run monkey -- --replay target/qa/monkey-7.walk
# A failing walk is shrunk to target/qa/monkey-<seed>.walk.
set -euo pipefail
seeds=50 steps=2000 seed="" replay=""
while [ $# -gt 0 ]; do
  case "$1" in
    --seeds) seeds="$2"; shift 2 ;;
    --steps) steps="$2"; shift 2 ;;
    --seed) seed="$2"; shift 2 ;;
    --replay) replay="$(cd "$(dirname "$2")" && pwd)/$(basename "$2")"; shift 2 ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
done
cd "$(dirname "$0")/../.."
if [ -n "$replay" ]; then
  export MEZZOTINT_MONKEY_REPLAY="$replay"
  test='qa::monkey::monkey_replay'
else
  export MEZZOTINT_MONKEY_SEEDS="$seeds" MEZZOTINT_MONKEY_STEPS="$steps"
  [ -n "$seed" ] && export MEZZOTINT_MONKEY_SEED="$seed"
  test='qa::monkey::monkey_ci_seeds'
fi
exec cargo nextest run -p mezzotint-app --test it --no-capture -E "test(=$test)" --profile monkey
