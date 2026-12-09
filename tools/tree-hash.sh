#!/bin/sh
# Prints the git tree of the working folder (tracked and untracked, not ignored), as it would be committed.
# `mise run check` stamps it when green; the pre-push hook skips the tests when HEAD's tree is the stamped one.
set -e
idx=$(mktemp)
rm -f "$idx"
GIT_INDEX_FILE=$idx git add -A
GIT_INDEX_FILE=$idx git write-tree
rm -f "$idx"
