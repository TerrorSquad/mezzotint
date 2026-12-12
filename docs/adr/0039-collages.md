# 0039. Collages

- Date: 2026-12-12
- Status: Accepted

## Context

The owner wanted to turn a gallery's pictures into new pictures made of their pieces, for wallpapers and for
something new to page through: whole pictures first, faces and things found by words later. The collage maker of
the owner's earlier gallery app was the model ("similar to what it has already"): a recipe, five layouts, a canvas,
a look, a seed, a preview, the pictures saved as a new gallery.

## Decision

- **Phase 1 is whole pictures** (faces, words and taught words follow as their models land, each with its own
  decision). A pure, seeded layout and a tiny-skia renderer in mezzotint-core's `collage/`; tiny-skia 0.12 is the
  version GPUI's resvg already builds (BSD-3-Clause), so no new crate ships.
- **The recipe** (`collage/recipe.rs`): layout (Grid, Mosaic, Scatter, Ring with an optional middle piece, Repeat),
  canvas (Phone 1179x2556, Desktop 3840x2160, Square 2400x2400, Portrait 2400x3200, Custom 640-8000 px a side),
  look (background colour or the first picture blurred, gap, border and its colour, square, rounded or round
  corners, shadow, rotation, size variety), all pictures or the starred ones, random or the gallery's order, a seed,
  1-50 collages of 1-60 pieces. Every number is clamped on the way in; unknown keys are kept. It carries
  `"layout": 1` (`LAYOUT_VERSION`): a change to the maths that would move a piece bumps it, and a recipe from a
  newer version is refused in plain words, so the same recipe makes the same collages within a version.
- **Seeded** (`collage/layout.rs`): ChaCha8 from the seed, each collage of a count its own stream; pictures are
  picked walking on from where the last collage ended (Random a fresh shuffle each time round), so a count uses every
  picture before any comes again and a gallery with fewer pictures than pieces repeats them.
- **Drawn in memory**: each picture is decoded through `thumbs::decode_oriented` (the decode caps), passed through
  a `prepare` hook (the window's face blur), then scaled down to the size it is drawn, one full decode at a time;
  a picture that won't read is skipped and the collage laid out from the rest. JPEG, quality 90. The dialog's
  preview is the first collage drawn by the same code on a smaller canvas. No collage byte touches the disk outside
  the library.
- **One edit**: `Edit::Collage` lands the JPEGs as an import of bytes does (`Edit::Imported`'s path: a new gallery
  under a free name, a random id with a key), writes `collage.json` (`{"source": <folder>, "recipe": …}`, sealed
  with a key) and copies the source's Hidden and Safe marks; its undo moves the gallery to the Trash. With `into`,
  it fills an empty collage gallery instead (a rebuilt one), its undo setting the pictures aside.
- **`collage.json` is gallery data**, like `tags.json`: backups carry it, Start over keeps it, a conversion renames
  its `source` (`convert::FOLDER_REFS`' `images/` rows, applied as each gallery is converted).
- **The rebuild file** (ADR 0031) is version 3: `collages`, each a title, marks, recipe and its source as an index
  into `galleries` (folder names change on a rebuild). A collage gallery has nothing to fetch, so it isn't in
  `galleries`; a rebuild makes it empty, holding its recipe, and **Make again** fills it. Version 2 files still read.
- **Hidden and Safe**: the made gallery copies its source's marks in the same edit (a collage of a hidden gallery is
  hidden at once, even when made during a reveal); later changes to the source's marks don't follow.
- **Face blur** (ADR 0038): a blurred gallery's pictures are drawn as blur shows them, baked into the JPEGs; pictures
  the face pass hasn't looked at yet are left out and counted in the dialog. Phase 1 uses no face data otherwise.

## Consequences

- One write path (a new or empty gallery), one recipe per gallery, one undo shape.
- **Make again** on a gallery with pictures makes a new gallery with a new seed: the same seed would make pictures the
  library holds already, which an import skips.
- Every JPEG of a make is held in memory until the one edit lands them (up to a few hundred MB at 50 collages of
  8000 px); landing them in batches would split the undo.
