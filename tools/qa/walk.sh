#!/usr/bin/env bash
# The walkthrough driver (M32 Task 13, plan decision 3): the real release window under Xvfb with lavapipe, driven
# by tools/qa/walks/<task>.walk through tools/qa/walk.py. Each task writes target/qa/<task>-<UTC stamp>/report.md,
# a PNG per click, key and type, app.log and counts.json; target/qa/summary-<stamp>.md lists them all.
# usage: tools/qa/walk.sh [task ...|all]   (mise run walk -- <task>; no task runs them all)
# The window is built with --features test-support, which is what lets it answer `where <id>` over its socket
# (qa::socket); a dist build never has it. On a Mac it runs in tools/smoke/linux.sh's container. Needs xvfb,
# xdotool, imagemagick, python3 and mesa-vulkan-drivers. Not on every push: by hand and through CI's walk workflow.
set -euo pipefail
cd "$(dirname "$0")/../.."
if [ "$(uname)" != Linux ]; then
  exec tools/smoke/linux.sh walk "$@"
fi
[ $# -gt 0 ] || set -- all
target=${CARGO_TARGET_DIR:-$PWD/target}
case $target in /*) ;; *) target=$PWD/$target ;; esac
cargo build -q -p stillroom-app --release --features test-support --bin stillroom
cargo build -q -p stillroom-fake-site --example serve
mkdir -p target/qa
work=$(mktemp -d)
"$target/debug/examples/serve" >"$work/site.txt" &
site_pid=$!
trap 'kill $site_pid 2>/dev/null || true; rm -rf "$work"' EXIT
for _ in $(seq 100); do [ -s "$work/site.txt" ] && break; sleep 0.1; done
site=$(head -1 "$work/site.txt")
[ -n "$site" ] || { echo "walk: the fake site didn't start" >&2; exit 1; }
lvp=${LVP_ICD:-/usr/share/vulkan/icd.d/lvp_icd.json}
[ -f "$lvp" ] || lvp=$(find /usr/share/vulkan/icd.d -name 'lvp_icd*.json' | head -1)
[ -n "$lvp" ] || { echo "walk: lavapipe not found (install mesa-vulkan-drivers)" >&2; exit 1; }
env -u WAYLAND_DISPLAY -u DISPLAY VK_DRIVER_FILES="$lvp" \
  xvfb-run -a -s '-screen 0 1280x800x24' python3 -I tools/qa/walk.py \
  "$target/release/stillroom" "$PWD" "$site" "$PWD/target/qa" "$@"
