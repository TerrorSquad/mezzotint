# Contact sheet

A first-party example Mezzotint exporter: each chosen gallery becomes contact sheets, A4 pages at 150 dpi of
small pictures, four across, each with its number underneath and the gallery's title at the top. Pages are named
`<gallery number>-<title>-p<page>.png`; at most 200 pages a gallery. A picture that won't decode leaves its cell
empty and keeps its number.

PNG only: no small pure-Rust PDF writer was worth the size. Pictures are labelled by number, since a plugin never
sees a picture's file name.

## Permissions

- `library.read`: the gallery's title and its pictures.
- `pictures.read`: the pictures' bytes.
- `files.export`: the pages, written into the folder picked in the Export dialog. No other file access.

## Build

From the repository root, with the toolchain from `mise.toml` (`mise install`):

```sh
mise run plugin-examples   # tools/plugin-examples.sh: every example into plugins/examples/dist/, with SHA256SUMS
```

The build is reproducible: `examples_fresh` in `crates/mezzotint-plugins/tests/examples.rs` rebuilds and compares.
The pure logic has native tests: `cargo test` in this folder.
