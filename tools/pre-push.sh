#!/bin/sh
# Pre-push: run the tests unless `mise run check` already passed on exactly this tree (target/.check-stamp).
# Skips the tests in the `slow` group (nextest profile `prepush`); `check` runs them.
cd "$(git rev-parse --show-toplevel)"
if [ "$(cat target/.check-stamp 2>/dev/null)" = "$(git rev-parse 'HEAD^{tree}')" ]; then
  echo "pre-push: this tree already passed 'mise run check', tests skipped"
  exit 0
fi
exec cargo nextest run --workspace --no-tests=pass --profile prepush
