# Photoshop files

A first-party example Stillroom plugin with one decoder (M25):

- **Photoshop (PSD)**: shows a `.psd` file (or any file starting `8BPS`, version 1) by the flattened picture
  Photoshop saves inside it ("Maximize compatibility", on by default). Layers aren't composited; a file saved
  without the flattened picture shows as one that can't be shown. PSB (large documents) is declined.

The file is stored as it came; the plugin only turns its bytes into pixels when Stillroom shows it or makes its
thumbnail. It reads through the [`psd`](https://crates.io/crates/psd) crate (MIT OR Apache-2.0, pure Rust).

## Permissions

- `decode`: the bytes of the one picture being shown, in memory. Nothing else: no library, no files, no network.

## Build

From the repository root, with the toolchain from `mise.toml` (`mise install`):

```sh
mise run plugin-examples   # tools/plugin-examples.sh: every example into plugins/examples/dist/, with SHA256SUMS
```

The build is reproducible: `examples_fresh` in `crates/stillroom-plugins/tests/examples.rs` rebuilds and compares.
The pure logic has native tests: `cargo test` in this folder.
