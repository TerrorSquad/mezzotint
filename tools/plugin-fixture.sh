#!/bin/sh
# Builds the plugin fixtures (plugins/sample, plugins/misbehave and misbehave with its `wasi` feature) into
# components with their manifests, then writes SHA256SUMS beside them. Out folder: $1, else the committed fixtures
# in crates/mezzotint-plugins/tests/fixtures/ (`fixtures_fresh` builds into a temporary one and compares).
# Paths are remapped so the bytes are the same on every machine; the toolchain and wasm-tools come from mise.toml.
set -eu
root="$(cd "$(dirname "$0")/.." && pwd)"
out="${1:-$root/crates/mezzotint-plugins/tests/fixtures}"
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
flags="--remap-path-prefix=$root=/mezzotint --remap-path-prefix=$cargo_home=/cargo --remap-path-prefix=$sysroot=/rustc \
--remap-path-prefix=$sysroot/lib/rustlib/src/rust=/rustc/$commit"

cargo build --quiet -p mezzotint-plugins --bin embed-manifest --manifest-path "$root/Cargo.toml"
embed="$target/debug/embed-manifest"

# name, crate folder, extra cargo arguments
build() {
  name="$1"
  dir="$2"
  shift 2
  CARGO_ENCODED_RUSTFLAGS="$(printf %s "$flags" | tr " " "\037")" CARGO_TARGET_DIR="$target/plugins/$name" cargo build --quiet --release --locked \
    --target wasm32-unknown-unknown --manifest-path "$root/plugins/$dir/Cargo.toml" "$@"
  core="$target/plugins/$name/wasm32-unknown-unknown/release/mezzotint_plugin_$dir.wasm"
  wasm-tools component new "$core" -o "$target/plugins/$name/component.wasm"
  "$embed" "$target/plugins/$name/component.wasm" "$root/plugins/$dir/manifest.toml" "$out/$name.wasm"
}

build sample sample
build misbehave misbehave
build misbehave-wasi misbehave --features wasi

cd "$out"
if command -v sha256sum >/dev/null; then
  sha256sum misbehave-wasi.wasm misbehave.wasm sample.wasm >SHA256SUMS
else
  shasum -a 256 misbehave-wasi.wasm misbehave.wasm sample.wasm >SHA256SUMS
fi
