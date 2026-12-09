# Comic archive import

A first-party example Mezzotint importer: every `.cbz` or `.zip` archive in the picked source becomes one gallery,
titled by the archive's name and tagged `comic`, its pictures in reading order: names compare with numbers as
numbers, so `page2` comes before `page10`. Other entries (`ComicInfo.xml`, `__MACOSX/`, hidden files) are left
out.

Against zip bombs: at most 10 000 entries and 2 000 pictures an archive, 64 MiB a picture and 192 MiB in all,
unpacked. The declared sizes are checked first, and each entry is read only to one byte past its cap, so one that
lies about its size is refused too.

It uses the `zip` crate (MIT) at 4.6.1: later versions pull `getrandom` with `wasm-bindgen` on wasm32, an import
the host refuses.

## Permissions

- `library.write`: the new galleries, and reading the picked source through the import interface.

## Build

From the repository root, with the toolchain from `mise.toml` (`mise install`):

```sh
mise run plugin-examples   # tools/plugin-examples.sh: every example into plugins/examples/dist/, with SHA256SUMS
```

The build is reproducible: `examples_fresh` in `crates/mezzotint-plugins/tests/examples.rs` rebuilds and compares.
The pure logic has native tests: `cargo test` in this folder.
