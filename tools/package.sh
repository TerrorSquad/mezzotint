#!/usr/bin/env bash
# `mise run package`: every Linux package built and checked locally, in containers (the M26 plan's table of what is
# verified where). `mise run package -- appimage` runs one.
set -euo pipefail
cd "$(dirname "$0")/.."
all=(appimage aur)
# dist's Linux archive when target/distrib/ has one, else the same layout from the AppImage's Ubuntu 22.04 binaries
archive() {
  local name=stillroom-app-x86_64-unknown-linux-gnu dir=target/aur-archive
  if [ -f "target/distrib/$name.tar.xz" ]; then printf '%s' "target/distrib/$name.tar.xz"; return; fi
  [ -x target/linux-2204/release/stillroom-cli ] || tools/appimage.sh >&2
  rm -rf "$dir" && mkdir -p "$dir/$name"
  cp target/linux-2204/release/{stillroom,stillroom-cli} LICENSE README.md THIRD-PARTY-NOTICES.md "$dir/$name/"
  tar -C "$dir" -cJf "$dir/$name.tar.xz" "$name"
  printf '%s' "$dir/$name.tar.xz"
}
one() {
  case $1 in
    appimage) tools/appimage.sh && tools/smoke/appimage.sh ;;
    aur) a=$(archive) && tools/aur.sh check "$a" ;;
    *) echo "package: unknown '$1' (${all[*]})" >&2; exit 2 ;;
  esac
}
for p in "${@:-${all[@]}}"; do one "$p"; done
