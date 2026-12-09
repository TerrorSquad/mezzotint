#!/usr/bin/env bash
# Regenerates the third-party licence list Settings › About shows (about.toml, about.hbs) from Cargo.lock.
# `third_party_lists_every_crate` fails when it is stale. Needs cargo-about (pinned in mise.toml).
set -euo pipefail
cd "$(dirname "$0")/.."
out=crates/mezzotint-app/assets/third-party.txt
cargo about generate --manifest-path crates/mezzotint-app/Cargo.toml --features cli --locked \
  --fail about.hbs --output-file "$out.tmp"
mv "$out.tmp" "$out"
echo "wrote $out"
