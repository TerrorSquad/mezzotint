#!/bin/sh
# The test step of `mise run check`: skipped when this exact tree already passed (target/.check-stamp holds its
# tree hash, tools/tree-hash.sh); `--force` reruns them anyway. Stamps the tree when green.
cd "$(git rev-parse --show-toplevel)"
set -e
tree=$(tools/tree-hash.sh)
if [ "$1" != "--force" ] && [ "$(cat target/.check-stamp 2>/dev/null)" = "$tree" ]; then
  echo "check: this tree already passed the tests, skipped (mise run check -- --force reruns them)"
  exit 0
fi
cargo nextest run --workspace --no-tests=pass
mkdir -p target
echo "$tree" > target/.check-stamp
