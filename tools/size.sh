#!/usr/bin/env bash
# The size budget (M29): the release window as dist builds it (profile `dist`: fat LTO, one codegen unit, stripped),
# plugins and the look model's runtime included, at most BUDGET bytes. Measured 104 MB on x86_64 Linux (2026-12-21).
# Usage: tools/size.sh   (a full fat-LTO build: about 10 minutes)
set -euo pipefail
cd "$(dirname "$0")/.."
budget=$((115 * 1000 * 1000))
cargo build -q -p mezzotint-app --profile dist
# one program: `mezzotint-cli` is this one run under that name
# wc, not stat: GNU's -c and BSD's -f differ, and this runs on a Mac too
size=$(wc -c < target/dist/mezzotint | tr -d ' ')
echo "size: mezzotint $((size / 1000 / 1000)) MB"
[ "$size" -le "$budget" ] || { echo "size: mezzotint is $((size / 1000 / 1000)) MB, over the $((budget / 1000 / 1000)) MB budget" >&2; exit 1; }
