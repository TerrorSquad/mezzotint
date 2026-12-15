#!/usr/bin/env bash
# Packs the browser extension (M48) for each browser: extension/'s shared files and that browser's manifest as
# manifest.json into target/extension/<browser>/, then a zip of it, target/extension/mezzotint-<browser>-<version>.zip,
# the file the owner uploads to the store (extension/README.md). The zips are never committed.
set -euo pipefail
cd "$(dirname "$0")/.."
version=$(python3 -c 'import json; print(json.load(open("extension/manifest.firefox.json"))["version"])')
out=target/extension
rm -rf "$out"
for browser in firefox chrome; do
  dir=$out/$browser
  mkdir -p "$dir/icons"
  cp "extension/manifest.$browser.json" "$dir/manifest.json"
  cp extension/background.js extension/gallery.js "$dir/"
  cp extension/icons/*.png "$dir/icons/"
  (cd "$dir" && python3 -m zipfile -c "../mezzotint-$browser-$version.zip" manifest.json background.js gallery.js icons)
  echo "$out/mezzotint-$browser-$version.zip"
done
