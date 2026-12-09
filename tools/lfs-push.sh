#!/bin/sh
# Pre-push: upload the Git LFS objects (the approved screenshots) the pushed branch needs. forge owns the pre-push
# hook, so git-lfs's own never runs; without this a commit's PNGs stay on this machine and every other checkout gets
# pointer files the server answers 404 for (30 of them on 2026-12-07).
set -eu
command -v git-lfs >/dev/null 2>&1 || { echo "pre-push: git-lfs is missing (mise install)"; exit 1; }
exec git lfs push "${FORGE_PUSH_REMOTE:-origin}" HEAD
