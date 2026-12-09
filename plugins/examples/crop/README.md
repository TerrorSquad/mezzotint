# Crop

A first-party example Stillroom plugin with two picture actions:

- **Crop to square**: the largest square from the centre of the picture.
- **Trim borders**: cuts away rows and columns of the top-left pixel's colour from each edge (a scanner's white
  margin, a letterbox), allowing a little JPEG noise.

Each adds the result to the picture's own gallery as a new picture (`add-picture`), one undoable edit; the original
stays. A JPEG stays a JPEG, anything else becomes a PNG. A picture with nothing to do (already square, no border)
adds nothing. It reads JPEG, PNG, GIF and WebP.

## Permissions

- `library.read`: which gallery a picture is in, and its kind.
- `pictures.read`: the picture's bytes.
- `library.write`: the new picture.
- `ui.menu`: its two actions in the right-click menu and the palette.

## Build

From the repository root, with the toolchain from `mise.toml` (`mise install`):

```sh
mise run plugin-examples   # tools/plugin-examples.sh: every example into plugins/examples/dist/, with SHA256SUMS
```

The build is reproducible: `examples_fresh` in `crates/stillroom-plugins/tests/examples.rs` rebuilds and compares.
The pure logic has native tests: `cargo test` in this folder.
