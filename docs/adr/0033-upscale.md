# 0033. Upscale: Real-ESRGAN in tract, a bigger copy beside the original

- Date: 2026-12-10
- Status: Accepted

## Context

The third of Loupe's AI features (plan `drafting-table/mezzotint/plans/2026-12-09-m36-ai-from-loupe.md`, step 3):
**Upscale** makes a small picture 2 or 4 times as big with a super-resolution model. Like Blur faces (ADR 0032) it
can't be a plugin: the sandbox's 30 s a call is far below a big picture's run.

## Decision

- **The model: Real-ESRGAN General x4v3**, as Qualcomm AI Hub exports it to ONNX
  (`real_esrgan_general_x4v3-onnx-float.zip`, release v0.66.0, 4,540,895 bytes). Real-ESRGAN is BSD-3-Clause
  (xinntao/Real-ESRGAN's `LICENSE`), and AI Hub's model manifest for this export says `MODEL_LICENSE_BSD_3_CLAUSE`;
  BSD-3 is compatible with Mezzotint's GPL-3.0-or-later. The address on AI Hub's public bucket
  (`https://qaihub-public-assets.s3.us-west-2.amazonaws.com/qai-hub-models/models/real_esrgan_general_x4v3/releases/v0.66.0/…`),
  its size and its SHA-256 `fc094329b24a00c936ebc1cc4c51bc59633e7dc36f4a553344342171cbd3c7cf` are pinned in
  `looks/upscale.rs`. The host is added for this one address; no other file is fetched from it.
- **The zip stays a zip.** It is fetched whole (`Downloads::fetch_model`, the same `Net` and one-at-a-time slot as
  CLIP's and the face model's) into `<data>/stillroom/models/real-esrgan/`, and read whole at every load, its size
  and digest checked first (a damaged one is removed, as every pinned model file). Its two files, the graph
  (`.onnx`) and its weights (`.data`), are taken out in memory, never unpacked to disk: only those two names are
  read, each a regular file of plain names (no `..`, no dot-file, no symlink) of at most 16 MiB, read to exactly its
  stated size with its CRC checked, as `demo::unpack` holds its entries. tract reads the external weights through a
  resolver that serves only that one name from memory. The zip's entries are deflated, so the `zip` crate's deflate
  (on the backend png already decodes with: naming `zlib-rs` there would switch it for png, tiff and usvg too) is turned on; the sample pictures still refuse any
  compressed entry.
- **The download only on a click.** Settings › Search by look's **Upscale** section has its own button, with the
  size, the model's name and its licence beside it. Never at start, never by itself, never by the action: without
  the model **Upscale…** says where to get it and does nothing. It needn't have Search by look turned on.
- **Running it.** tract (the pinned 0.23.11) on tiles of 128 × 128 (the model's fixed input, RGB 0–1), each reaching
  16 px past its 96 px core on every side, the picture's edge pixels repeated outward where a tile passes it; only
  each tile's core is kept, so every seam falls where both neighbours had context. × 4 is the model's own; × 2 shrinks
  each tile's answer (Lanczos) before its core is kept. The model's picture is then mixed with a Lanczos enlargement
  of the original, three quarters the model's (Loupe's default, "balanced": the model alone paints photos smooth),
  and the enlargement's transparency is the copy's. Tiles run on all but one of the computer's threads, at most 4,
  off the UI thread; about 0.6 s a tile on one thread in a release build. A stop is read before each tile.
- **Bounded.** A copy is offered and made only when its pixels are within `MAX_PIXELS` and its two copy-sized
  buffers within `MAX_ALLOC` (M30's caps); a bigger one is refused in plain words before any tile runs, and the
  dialog offers × 4 only where it fits. A copy whose file would be past `MAX_PICTURE_BYTES` isn't added.
- **What it writes: a new picture, never over the original.** As Blur faces: one `Edit::AddPictures` with `after`
  the original (an import's path: content-id name, temporary file then hard link, sealed with a key), encoded as the
  original's kind where Mezzotint writes it (JPEG at quality 92, WebP), else PNG. Undo sets it aside.
- **What it never does.** Nothing runs under quick-hide's cover, while locked or converting; one running when the
  cover goes up, the library locks or closes, or **Stop** is pressed is stopped before its next tile and writes
  nothing. The picture's pixels live only for the call.

## Consequences

- One more pinned model file and one more own folder under `stillroom/models/`; like the others it isn't sealed (it
  is public), so its presence shows the button was pressed.
- A big picture takes minutes: the dialog says about how long before it starts, and the banner shows the tiles done.
- The model invents plausible detail; Help says the copy is a guess at the detail, not the original's.
