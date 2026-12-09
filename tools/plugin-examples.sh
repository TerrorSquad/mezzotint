#!/bin/sh
# Builds the first-party example plugins (plugins/examples/*) into components with their manifests, then writes
# SHA256SUMS beside them. Out folder: $1, else the committed plugins/examples/dist/. Built like the fixtures
# (tools/plugin-fixture.sh): paths remapped so the bytes are the same on every machine, the toolchain and wasm-tools
# from mise.toml.
set -eu
root="$(cd "$(dirname "$0")/.." && pwd)"
out="${1:-$root/plugins/examples/dist}"
mkdir -p "$out"
out="$(cd "$out" && pwd)"
target="${CARGO_TARGET_DIR:-$root/target}"
cargo_home="${CARGO_HOME:-$HOME/.cargo}"
sysroot="$(rustc --print sysroot)"
# std's own paths are /rustc/<commit>/library/..., unless the rust-src component is installed, when rustc points them
# at the sysroot's copy instead: the last flag (the last match wins) maps that copy back, so both give the same bytes
commit="$(rustc -vV | sed -n 's/^commit-hash: //p')"
# CARGO_ENCODED_RUSTFLAGS, not RUSTFLAGS: it wins over a RUSTFLAGS from mise.local.toml (mise's shim sets that
# again for the inner cargo), whose native linker flags rust-lld refuses
flags="--remap-path-prefix=$root=/stillroom --remap-path-prefix=$cargo_home=/cargo --remap-path-prefix=$sysroot=/rustc \
--remap-path-prefix=$sysroot/lib/rustlib/src/rust=/rustc/$commit"

cargo build --quiet -p mezzotint-plugins --bin embed-manifest --manifest-path "$root/Cargo.toml"
embed="$target/debug/embed-manifest"

examples="cbz-import contact-sheet crop psd"
for name in $examples; do
  dir="$root/plugins/examples/$name"
  CARGO_ENCODED_RUSTFLAGS="$(printf %s "$flags" | tr " " "\037")" CARGO_TARGET_DIR="$target/plugins/examples/$name" cargo build --quiet --release --locked \
    --target wasm32-unknown-unknown --manifest-path "$dir/Cargo.toml"
  core="$target/plugins/examples/$name/wasm32-unknown-unknown/release/stillroom_plugin_$(echo "$name" | tr - _).wasm"
  wasm-tools component new "$core" -o "$target/plugins/examples/$name/component.wasm"
  "$embed" "$target/plugins/examples/$name/component.wasm" "$dir/manifest.toml" "$out/$name.wasm"
done

cd "$out"
# shellcheck disable=SC2086 # the names are plain words
if command -v sha256sum >/dev/null; then
  sha256sum $(printf '%s.wasm ' $examples) >SHA256SUMS
else
  shasum -a 256 $(printf '%s.wasm ' $examples) >SHA256SUMS
fi
