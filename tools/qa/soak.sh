#!/usr/bin/env bash
# A soak (M29): one long monkey walk, in release, on a copy of the 50k bench library, sampling the process's RSS,
# open file descriptors and threads; it fails when they grow past the bounds in tests/qa/monkey.rs (`Soak`).
#   mise run soak                       60 minutes, seed 1
#   mise run soak -- --minutes 5 --seed 7 --every 200
# The bench library (~/.cache/mezzotint-bench/data, ~650 MB, made on the first run) is never walked itself: the
# monkey changes what it walks, so it walks a copy under ~/.cache/mezzotint-soak/, removed at the end. Linux only
# (/proc); the `monkey` nextest profile kills a run at 4 hours. The walk done is written to
# target/qa/soak-<seed>.walk (`mise run monkey -- --replay` it with MEZZOTINT_MONKEY_DATA set to a copy). Nothing
# else should be building meanwhile: the step times share the CPU.
set -euo pipefail
minutes=60 seed=1 every=1000
while [ $# -gt 0 ]; do
  case "$1" in
    --minutes) minutes="$2"; shift 2 ;;
    --seed) seed="$2"; shift 2 ;;
    --every) every="$2"; shift 2 ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
done
cd "$(dirname "$0")/../.."
bench=${MEZZOTINT_BENCH_DATA:-$HOME/.cache/mezzotint-bench/data}
if [ ! -d "$bench/images" ]; then
  cargo run -q --release -p mezzotint-core --example bench_library -- "$bench"
fi
cargo nextest run -p mezzotint-app --test it --release --no-run
used=$(df --output=pcent "$HOME" | tail -1 | tr -dc 0-9)
if [ "$used" -gt 85 ]; then
  echo "soak: $HOME's disk is ${used}% full; the copy needs ~650 MB more" >&2
  exit 1
fi
soak=$HOME/.cache/mezzotint-soak
rm -rf "$soak"
mkdir -p "$soak"
trap 'rm -rf "$soak"' EXIT
cp -a "$bench" "$soak/data"
mkdir -p target/qa
MEZZOTINT_MONKEY_DATA=$soak/data MEZZOTINT_MONKEY_ONE=$seed MEZZOTINT_MONKEY_SOAK_MINUTES=$minutes \
  MEZZOTINT_MONKEY_SOAK_EVERY=$every MEZZOTINT_MONKEY_OUT=$PWD/target/qa/soak-$seed.walk \
  cargo nextest run -p mezzotint-app --test it --release --no-capture -E 'test(=qa::monkey::monkey_seed)' \
  --profile monkey
