#!/usr/bin/env bash
# tests/smoke.rs in an Ubuntu 24.04 container (ubuntu-latest's base, with lavapipe as on CI), for a Mac, where the
# headless window can't start off the main thread. `tools/smoke/linux.sh` checks the screens against
# tests/screens/linux/; `tools/smoke/linux.sh update` approves what they draw now (review `git diff --stat` and the
# PNGs). Needs Docker (OrbStack, Docker Desktop). The packages and toolchain are baked into the image
# `mezzotint-smoke` (tools/smoke/Dockerfile, layer-cached); builds go to target/linux-<arch>/ (native: arm64 on Apple silicon, never emulated), so reruns only compile
# what changed. `tools/smoke/linux.sh walk <task>...` runs the walkthrough driver (tools/qa/walk.sh) there instead.
set -euo pipefail
cd "$(dirname "$0")/../.."
shots=""
[ "${1:-}" = update ] && shots=update
run='mise trust -q && mise exec -- cargo nextest run -p mezzotint-app --test smoke'
# `tools/smoke/linux.sh smoke` runs the window smoke (tools/smoke/xvfb.sh, `mise run smoke` on a Mac) there
if [ "${1:-}" = smoke ]; then
  run='mise trust -q && mise exec -- tools/smoke/xvfb.sh'
fi
# `tools/smoke/linux.sh shots` runs the showcase screenshots (tools/shots.sh, `mise run shots`) there
if [ "${1:-}" = shots ]; then
  run='mise trust -q && mise exec -- tools/shots.sh'
fi
# `tools/smoke/linux.sh bench` runs the budgets (tools/bench.sh, `mise run bench`) there: on a Mac the windowed
# benches can't start off the main thread. The library is made once in target/bench-library/ (gitignored).
if [ "${1:-}" = bench ]; then
  run='mise trust -q && mise exec -- tools/bench.sh target/bench-library'
fi
# `tools/smoke/linux.sh clippy` lints the workspace there: the Linux-only code (the tray, the dock, the screen-lock
# watch, all on zbus) never compiles on a Mac
if [ "${1:-}" = clippy ]; then
  run='mise trust -q && mise exec -- cargo clippy --workspace --all-targets --all-features -- -D warnings'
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
image=mezzotint-smoke
docker build -q -t "$image" -f tools/smoke/Dockerfile "$ctx" >/dev/null
# The host's gitignored mise.local.toml (mold, host library paths) is the host's alone: the container ignores it.
# sccache in a shared volume: a worktree's first build reuses what any other worktree compiled (CI=1 alone turns it
# off, as on GitHub; MEZZOTINT_SCCACHE turns it back on here).
docker run --rm -v "$PWD":/src -w /src -v mezzotint-cargo:/root/.cargo/registry -v mezzotint-sccache:/sccache \
  -e SCCACHE_DIR=/sccache -e SCCACHE_CACHE_SIZE=20G -e MEZZOTINT_SCCACHE=1 -e CARGO_TARGET_DIR=/src/target/linux-$(uname -m) -e CI=1 -e MISE_IGNORED_CONFIG_PATHS=/src/mise.local.toml -e MEZZOTINT_SHOTS="$shots" -e SMOKE_LOCK="${SMOKE_LOCK:-}" \
  "$image" bash -euc "$run"
