#!/usr/bin/env bash
# One fuzz target (fuzz/, M32 decision 10) on nightly: `mise run fuzz -- <target> [seconds]` (default 60).
# Nightly and cargo-fuzz come from rustup and cargo install, never from mise.toml:
#   rustup toolchain install nightly && cargo +nightly install cargo-fuzz --locked
# New inputs collect in fuzz/corpus/<target>/ (ignored by Git); the committed seeds in fuzz/seeds/<target>/ are what
# `fuzz_corpus_replays` runs on stable. A crash lands in fuzz/artifacts/<target>/: minimise it with
# `cargo +nightly fuzz tmin <target> <file>`, copy it into seeds/, and fix the bug.
set -euo pipefail
target=${1:?usage: mise run fuzz -- <target> [seconds]}
seconds=${2:-60}
cd "$(dirname "$0")/../fuzz"
features=()
[[ $target == plugin_manifest ]] && features=(--features plugins)
[[ $target == theme_import ]] && features=(--features app)
mkdir -p "corpus/$target"
# macOS: Apple's linker can't link the tract crates' static constructors under AddressSanitizer ("initializer pointer
# has no target", https://github.com/dtolnay/inventory/issues/90), so runs there go without it; Linux CI keeps ASan
sanitizer=()
[[ $(uname) == Darwin ]] && sanitizer=(-s none)
# sccache can't cache the sanitizer builds' flags usefully; nightly's own rustc runs them
RUSTC_WRAPPER="" exec cargo +nightly fuzz run ${sanitizer[@]+"${sanitizer[@]}"} ${features[@]+"${features[@]}"} "$target" "corpus/$target" "seeds/$target" \
  -- -max_total_time="$seconds"
