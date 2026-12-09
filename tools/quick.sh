#!/bin/sh
# fmt + clippy + nextest for the crates touched since HEAD, or for the `-p <crate>` arguments given.
# The tests run are the changed crates' and every crate depending on them (nextest's rdeps), as a change to
# mezzotint-core can break mezzotint-app's tests. `mise run check` stays the gate before a commit.
cd "$(git rev-parse --show-toplevel)"
pkgs="$*"
filter=""
if [ -z "$pkgs" ]; then
  for c in $( (git diff --name-only HEAD; git ls-files -o --exclude-standard) | sed -n 's|^crates/\([^/]*\)/.*|\1|p' | sort -u); do
    pkgs="$pkgs -p $c"
    filter="${filter:+$filter | }rdeps($c)"
  done
fi
[ -n "$pkgs" ] || pkgs="--workspace"
set -e
cargo fmt
# shellcheck disable=SC2086
cargo clippy $pkgs --all-targets -- -D warnings
if [ -n "$filter" ]; then
  cargo nextest run --workspace --no-tests=pass --profile prepush -E "$filter"
else
  # shellcheck disable=SC2086
  cargo nextest run $pkgs --no-tests=pass --profile prepush
fi
