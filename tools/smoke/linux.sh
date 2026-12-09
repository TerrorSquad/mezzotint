#!/usr/bin/env bash
# tests/smoke.rs in an Ubuntu 24.04 container (ubuntu-latest's base, with lavapipe as on CI), for a Mac, where the
# headless window can't start off the main thread. `tools/smoke/linux.sh` checks the screens against
# tests/screens/linux/; `tools/smoke/linux.sh update` approves what they draw now (review `git diff --stat` and the
# PNGs). Needs Docker (OrbStack, Docker Desktop). The packages and toolchain are baked into the image
# `stillroom-smoke` (tools/smoke/Dockerfile, layer-cached); builds go to target/linux-<arch>/ (native: arm64 on Apple silicon, never emulated), so reruns only compile
# what changed. `tools/smoke/linux.sh walk <task>...` runs the walkthrough driver (tools/qa/walk.sh) there instead.
set -euo pipefail
cd "$(dirname "$0")/../.."
shots=""
[ "${1:-}" = update ] && shots=update
run='mise trust -q && mise exec -- cargo nextest run -p stillroom-app --test smoke'
# `tools/smoke/linux.sh smoke` runs the window smoke (tools/smoke/xvfb.sh, `mise run smoke` on a Mac) there
if [ "${1:-}" = smoke ]; then
  run='mise trust -q && mise exec -- tools/smoke/xvfb.sh'
fi
if [ "${1:-}" = walk ]; then
  shift
  run="mise trust -q && mise exec -- tools/qa/walk.sh $*"
fi
# The image (tools/smoke/Dockerfile) is built every run, at the host's own architecture: Docker's layer cache makes
# that a no-op unless the Dockerfile or mise.toml's [tools] table changed, and the one tag means no old images pile up.
ctx=target/smoke-image
mkdir -p "$ctx"
awk '/^\[/{p=($0=="[tools]")} p' mise.toml > "$ctx/mise.toml"
image=stillroom-smoke
docker build -q -t "$image" -f tools/smoke/Dockerfile "$ctx" >/dev/null
# The host's gitignored mise.local.toml (mold, host library paths) is the host's alone: the container ignores it.
# sccache in a shared volume: a worktree's first build reuses what any other worktree compiled (CI=1 alone turns it
# off, as on GitHub; STILLROOM_SCCACHE turns it back on here).
docker run --rm -v "$PWD":/src -w /src -v stillroom-cargo:/root/.cargo/registry -v stillroom-sccache:/sccache \
  -e SCCACHE_DIR=/sccache -e SCCACHE_CACHE_SIZE=20G -e STILLROOM_SCCACHE=1 -e CARGO_TARGET_DIR=/src/target/linux-$(uname -m) -e CI=1 -e MISE_IGNORED_CONFIG_PATHS=/src/mise.local.toml -e STILLROOM_SHOTS="$shots" -e SMOKE_LOCK="${SMOKE_LOCK:-}" \
  "$image" bash -euc "$run"
