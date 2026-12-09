# 0024. Know your pictures: metadata, suggested tags, the compare view, JPEG XL

- Date: 2026-12-15
- Status: Accepted

## Context

Milestone 30 has the viewer's details panel say what a picture says about itself (camera, lens, exposure, the date
taken, the prompt and seed an image generator wrote), offers tags the CLIP model sees in a picture, adds a compare
view to Duplicates and opens JPEG XL. A picture's metadata is the owner's private business (a place, a prompt), so
how it is read and where it may go matters more than what is shown. Plan: `drafting-table/stillroom/plans/2026-12-15-m30-know-your-pictures.md`.

## Decision

### 1. EXIF and generation data: `kamadak-exif` and the `png` crate

- EXIF through `kamadak-exif` 0.6.2 (crate `exif`, BSD-2-Clause, pure Rust, one small dependency `mutate_once`):
  `Reader::read_from_container` over the bytes already in memory reads JPEG, TIFF, PNG `eXIf` and WebP `EXIF`.
  Not `nom-exif` (larger, video parsing we don't want, no SPDX licence on its record), not `little_exif` (it writes),
  not `image`'s raw block (no parser).
- PNG text chunks through the `png` 0.18 crate already in the tree (header and ancillary chunks up to the first
  `IDAT`, no pixel decode).
- Generation data: A1111 / Forge / SD.Next `parameters` (PNG) or EXIF `UserComment` (JPEG, WebP); ComfyUI's `prompt`
  graph (positive and negative found by following the sampler's links; `workflow` only noted, never parsed); NovelAI's
  `Description` and `Comment`; InvokeAI's `invokeai_metadata`. Formats read from those projects' public docs; no code
  or test data taken (fixtures are written by hand by `tools/make-meta-fixtures.sh`).
- Bounds: bytes over `MAX_PICTURE_BYTES` aren't read; at most 64 text chunks; one chunk's text at most 256 KiB (a
  `zTXt` / `iTXt` that inflates past it is not kept: only a "[cut]" mark, since the `png` crate stops inflating at the
  cap rather than handing back the first part); a ComfyUI graph at most 2 000 nodes; JSON at most 64 deep, counted
  before parsing; at most 8 other text chunks shown, 2 000 characters each. One pure `meta_read::read(&[u8])` that never
  fails, with a proptest over mutated fixtures.

### 2. Privacy: in memory, never written, never indexed

- Metadata is read from the picture's plain bytes in memory, only for the picture the details panel shows, and
  dropped with it. No column, table, file or log line holds a value; `PictureMeta`'s `Debug` prints field names only.
  This holds for plain and encrypted libraries alike. No search field reads metadata (`query::FIELDS` unchanged); a
  later search by camera would need its own ADR.
- GPS is kept apart (`PictureMeta::location`), shown only on a click as text, never a link or a map, never searchable.
- Downloads and imports already take EXIF out, so a JPEG with no camera data says so (`stripped_hint`). PNG text
  chunks are kept as downloads keep them today (owner answer 1).
- In the window (`picture_facts.rs`, the viewer's `facts`): the read starts when the details panel opens or the
  picture under it changes, on a background thread through `OpenLibrary::picture_bytes`; the facts are replaced on
  each picture (so a shown location hides again), dropped when the panel closes, and quick-hide's cover (and so the
  panic key) closes the panel with them; a lock lets the whole viewer go. **Show location** is the registry action
  `viewer.show_location` (no key), a plain `bool` on the facts, never a pref. Prompts, seeds and the place are
  selectable code spans (never links); no Copy button, so no second clipboard writer.

### 3. The histogram and the aspect ratio

- The histogram is counted from the full-size texture the viewer already holds (GPUI's BGRA frame, channels swapped
  back), on a background thread: no second decode. 64 bars per channel on a square-root scale, the colour channels
  as translucent fills over the luminance silhouette, in `look.rs`'s `HIST_*` colours (the panel is always dark).
  An animation's is its first frame's, labelled so; shadows or highlights clipped over 1 % are named.
- The aspect ratio comes from the listed size (`histogram::aspect`), named within 1 % of a common ratio, with the
  shape word the search filter's thresholds give.
- The panel scrolls: a long prompt no longer pushes rows out of the window.

### 4. Suggested tags: CLIP zero-shot, the library's own words first

- Engine in `looks/suggest.rs`; the window's part follows with M30's later tasks. A picture's vector comes only from
  the `looks` table (`OpenLibrary::look_vector`): nothing is embedded on demand, the picture tower stays the
  indexer's.
- Vocabulary: the library's own tags through `all_tags` (filtered by `Shown`, so a tag used only in hidden galleries
  is never offered), most used first, at most 2 000; then `looks/words.txt`, 482 plain SFW words (scenes, objects,
  colours, styles, light, moods), each once without case, the library's spelling winning.
- Words are embedded as `a photo of {word}`, 32 at a time, waiting before each batch while the indexer runs a round
  (`looks::Progress::busy`, set by `index_looks`) or whatever else the caller's `busy` says; a stop hands back
  nothing. `extend` embeds only new tags. The vectors live in memory only (`WordVectors`), never written.
- The pick: cosine of the quantized vectors, at least `SUGGEST_FLOOR` 0.22 and within `SUGGEST_BAND` 0.04 of the
  best, at most `SUGGEST_MAX` 6, tags the picture has left out, the library's own word first on a tie. A selection
  uses `mean`, the normalized sum. The constants are the plan's; `real_model_top_words` (ignored: model and demo
  library) prints the top words to check them against, not run yet.

- In the window (`suggest_view.rs`): only while Search by look is on with the model present. The `Suggester` (the
  word vectors, the words dismissed per picture) lives on the look search's handle, so turning the switch off, a
  lock, a close and quit let it go; a narrowing view forgets the vectors (a tag only hidden galleries use may be
  among them), and vectors made under another view are made again. The words tower is loaded on the first word
  that needs embedding, on a background task of its own (never the indexer's threads), waiting while the indexer is
  in a round or a slideshow plays; later offers embed only tags new since. The tag editor over pictures and the
  details panel draw a **Suggested** row: in the details panel a `+` is one `Edit::PictureTags` through `apply_edit`
  (undoable, with its toast), in the editor a pending chip written on Done; `×` dismisses a word for that picture
  for the session. A selection's row comes from `mean` of at most 500 vectors; galleries get none (owner answer 3).
  The registry rows `tags.accept_suggestion` and `tags.dismiss_suggestion` stay out of the palette.

### 5. The compare view on Duplicates

- **Compare** (`duplicates.compare`, key `C`) opens the pair over the Duplicates screen's body; **Back** / Esc returns
  to the same pair, and Keep left, Keep right, Keep both and Not the same stay available inside it (the same ids and
  handlers, so a keep is the same `Edit::SetAside`).
- **Side by side** (default) or **Overlay** (`compare.mode`, `O`). Overlay is **Split** (the left picture left of a
  vertical line you drag, clamped to 2-98 %) or **Fade** (the right picture over the left at an opacity, `[` / `]`
  step 10 %). The right picture is scaled to the left's size, and the difference is said.
- One shared zoom and pan (normalized picture coordinates) drives both sides: a wheel or a drag in either pane moves
  both. Holding Space flips to the other picture whole while held (a blink compare). The pure maths is
  `compare.rs`; the view `compare_view.rs` has no clock at all.
- Always dark, like the viewer (`look.rs` constants, the split line `SPLIT_LINE`); hover is style-only;
  `reduce_motion()` makes zoom and mode switches jump; blur covers each side until hovered when the grid's blur is
  on.
- Both pictures decode full size off the UI thread through `decode_oriented`, counted in the viewer's decoded-picture
  budget, and are released on Back, a lock and quick-hide's cover. Compare is a view: it writes nothing beyond the
  existing Keep and Not the same edits.

### 6. JPEG XL: `jxl-oxide`, behind our own caps

- Decoded by `jxl-oxide` 0.12 (MIT OR Apache-2.0, pure Rust), default features off (no rayon: callers are
  background threads already). Only `jxl.rs` names it (`only_jxl_rs_names_jxl_oxide`).
- Sniffed by signature (`FF 0A`, or the container's `JXL ` box), before `image::guess_format`, in `picture_mime`,
  `thumbs::decode_oriented`, `gallery::dims_of` and the near-copy hash, so the viewer, thumbnails, the indexer,
  Copy picture and Duplicates all get it through the one decode path.
- Caps: bytes over `MAX_PICTURE_BYTES` aren't parsed; a container's `jxlc` / `jxlp` boxes are joined here so the
  decoder never sees a `brob` box (it would inflate it with no cap); the `SizeHeader` is read by hand from the
  codestream and refused over `MAX_PIXELS` / `MAX_ALLOC` before the decoder gets a byte, then checked again with the
  decoder's full header (channels × f32) before a frame is fed; jxl-oxide's own allocation tracker holds the
  decode to `MAX_ALLOC`. `MAX_PIXELS` and `MAX_ALLOC` now live in `limits.rs`, shared with `download::prepare`.
- First frame only (an animation is a still, owner answer 5), rendered to 8-bit sRGB through jxl-oxide's colour
  management, turned upright by the header's orientation. CMYK is refused.
- Downloads: `image/jxl` (or plain bytes from a `.jxl` address) is checked to decode and stored as `.jxl` as it came:
  never converted to WebP (JXL is already smaller; converting loses quality) and its `Exif` box left in place
  (owner answer 1). An import, which promises EXIF taken out, leaves out a JPEG XL whose container holds an `Exif`
  box or a compressed (`brob`) one, counted with the pictures whose EXIF couldn't be taken out; a bare codestream
  carries none and comes in.
- AVIF: `picture_mime` no longer answers `image/avif` (nothing here decodes it); HEIC and AVIF stay out (owner
  answer 6).
- Search: `type:jxl`, through the existing `type:` field (the file's extension).
- Size, measured: a release `stillroom-cli` grows from 33.74 MB to 35.71 MB stripped (+1.97 MB, 43.00 to 45.31 MB
  unstripped), over the plan's 1.0-1.5 MB estimate. Measured by building the binary before and after (no
  `cargo bloat` here); the window carries the same decoder, so its cost is the same order.

## Consequences

- Two small pure-Rust dependencies, both on `deny.toml`'s allow list.
