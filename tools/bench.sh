#!/usr/bin/env bash
# The performance budgets (M29): the 50k benches in a release build, one at a time, on a synthetic library
# (examples/bench_library: deterministic, nobody's pictures). Each bench asserts its own budget: frames (median
# < 16 ms, worst < 50 ms), start-up (warm < 500 ms, cold < 3 s, 400 MB), memory (1200 MB after scrolling, flat
# during a slideshow), search while typing, and slow paths on a copy of it (set aside all of Starred, More like
# this, Surprise me: the UI thread never held 50 ms, the result drawn within its budget).
# Usage: tools/bench.sh [library]   (default ~/.cache/mezzotint-bench/data, made on the first run, ~600 MB)
# MEZZOTINT_BENCH_DATA, when set, names the library instead. Nothing else should be building meanwhile: the
# timings share the CPU.
set -euo pipefail
cd "$(dirname "$0")/.."
data=${1:-${MEZZOTINT_BENCH_DATA:-$HOME/.cache/mezzotint-bench/data}}
if [ ! -d "$data/images" ]; then
  cargo run -q --release -p mezzotint-core --example bench_library -- "$data"
fi
# the tests run in their crate's folder: a relative path would name nothing there
data=$(cd "$data" && pwd)
cargo nextest run -p mezzotint-app --test bench --release --no-run
# bench_looks_rss needs the CLIP model (MEZZOTINT_BENCH_MODEL) and runs only when it is set
filter='all()'
[ -n "${MEZZOTINT_BENCH_MODEL:-}" ] || filter='not test(bench_looks_rss)'
MEZZOTINT_BENCH_DATA=$data cargo nextest run -p mezzotint-app --test bench --release --run-ignored only --test-threads 1 \
  --no-capture -E "$filter"
