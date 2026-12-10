# 0020. More ways to view: animated pictures on our own frame loop

- Date: 2026-12-08
- Status: Accepted (milestone 21)

## Amended 2026-12-10

- **No fast slideshows.** The speeds under 250 ms are gone (`slideshow::SPEEDS` starts at 250), and with them
  `FAST_BELOW`, the thumbnails-only race and the first-frames-only rule below: every show waits for the full size and
  plays an animation while it is shown. A `prefs.json` interval saved below 250 reads as 250.
- **No See-through bars.** `Bars::SeeThrough`, its lighter scrim (`look::SCRIM_SEE_THROUGH`) and dimmed strip
  (`viewer::SEE_THROUGH`) are removed: the bars fade when idle or stay. A saved `seeThrough` reads as Fade.

## Context

Milestone 21 makes the viewer play animated pictures (GIF, animated WebP, APNG), turn and mirror a picture on
screen, read a gallery as a strip or a two-page spread, remember where you were, pan slowly in a slideshow, pick a
gallery for you and answer gestures. The viewer's rules stay binding: everything it shows moves on the executor's
clock (tests move it with `advance_clock`), and everything decoded counts in its budget (`preload.rs`: `MAX_DECODED`
pictures, `MAX_PIXELS` pixels).

GPUI's `img()` animates a `RenderImage` of many frames by itself. It times the frames with `Instant::now()` and
holds every frame decoded: a 300-frame 512 px GIF is 300 MB, and nothing a test can drive.

## Decision

- **Our own frame loop (`animation.rs`).** The viewer never hands `img()` more than one frame. A decoder thread
  per playing animation composes frames with `image`'s `AnimationDecoder` (`GifDecoder`, `WebPDecoder`,
  `ApngDecoder`; GIF and APNG run under `image`'s default allocation limit, the WebP decoder ignores it), fits each to `MAX_TEXTURE` and makes it its own
  one-frame `RenderImage`. The viewer swaps them with one executor `timer(delay)` per frame. Delays under 20 ms
  (GIF's 0 and 10 ms) play at 100 ms, as browsers do. An animation loops for ever (the GIF loop count is not read).
- **Which pictures animate.** `animated(bytes)` reads only block and chunk headers (GIF image descriptors, the APNG
  `acTL`, WebP's `VP8X` flag and `ANMF` chunks): more than one frame is an animation. The full-size decode looks,
  off the UI thread; only the picture on screen animates. Neighbours preload their still (the first frame), grids
  and the filmstrip show thumbnails (first frames, as `thumbs.rs` makes them). A fast slideshow (below `FAST_BELOW`)
  shows first frames only; a slower one plays the animation while it is shown and keeps its interval.
- **Which canvases play.** `animated` also reads the canvas the headers declare (a GIF's logical screen, an APNG's
  `IHDR`, a WebP's `VP8X`) and refuses one over 4096 on a side or over `MAX_PIXELS / 12` pixels: that picture is a
  still. Every frame the decoders return is a whole canvas and WebP has no allocation limit, so a few-KB file could
  otherwise ask for gigabytes per frame. `Frames::start` checks again and starts no thread for such a canvas.
- **The ring and its bound.** `ring_len` = (`MAX_PIXELS / 4` over one frame's pixels, less one for the still), clamped to 2..=16: frames
  held at once, the thread's frame in hand included (the hand-over channel has no room of its own, so the thread
  holds one frame at most and waits on the hand-over; it never sleeps). Behind the frame shown the ring keeps about
  half, ahead the rest. The frames count in the viewer's `Budget` under the picture's own key (`Budget::recount`),
  so an animation and its still take at most a quarter of the budget (the canvas cap keeps the floor of 2 inside it) and
  the pictures around it still fit. Frames moved past
  leave the atlas through the viewer's `let_go`; leaving the picture drops the ring and ends the thread.
- **Stepping.** `K` pauses or plays, `,` and `.` step a frame (a step pauses first) and wrap at either end; a small
  "12 / 40" shows in the top bar while paused. A step back past the ring decodes from the first frame again and
  skips ahead (a known ceiling: one path for short and long animations, no keyframe seeking). There is one decoder
  thread per animation: a seek is told to it (and frames from before it are dropped), never answered with another
  thread, so holding `,` doesn't pile threads up. The actions exist only
  while the picture on screen animates (absent from the palette, greyed in the picture menu).
- **What stops it.** Only a pause, quick-hide's cover (which pauses, as it pauses a slideshow: coming back doesn't
  resume), the viewer closing and the window going inactive. With the system's reduce-motion setting
  (`App::reduce_motion`) every animation starts paused.
- **Turn and mirror (`zoom::Orient`).** `R`, Shift+`R` and `X` turn or mirror the picture on screen, in the view only:
  memory per picture until the viewer closes, never written (`rotation_never_writes`). The turned copy is decoded off
  the UI thread (after the shrink, so there is less to turn) and replaces the upright one in the `Budget` when it
  arrives; the upright one shows meanwhile. A decoded picture remembers the `Orient` it was made with, and one that
  doesn't match the picture's now is decoded again. An animation starts again with its frames turned in the decoder
  thread. The next picture opens upright; coming back it is still turned.
- **Gestures (`gestures.rs`).** A precise, horizontal-dominant scroll gesture past 80 px changes the picture once
  per gesture, unless the picture was zoomed or dragged by hand (Fill and 1:1 swipe too) or Settings turns Swipe
  off. A gesture starts on `Started` or after 200 ms without events on the executor's clock, since Wayland sends
  every trackpad event as `Moved` and macOS sends momentum as `Moved` after `Ended`; once a gesture answered or
  ended, its momentum answers nothing; a pinch zooms about its centre; the
  mouse's side buttons step; Settings' Viewer section picks what the wheel (zoom, or next and previous with Ctrl
  zooming) and a double-click (actual size, or full screen) do. Where the platform delivers no pinch or precise
  scroll, nothing happens.

- **Count of frames.** The decoder thread says how many frames there are once it has made a whole pass unbroken by
  a seek; until then the counter shows the file's own count (or more, if frames say so). A seek landing on frame 0
  is not a pass.
- **A GIF frame past its screen.** The canvas cap reads a GIF's logical screen, but the decoder allocates each
  frame at its own size; a GIF with a frame reaching past its screen is shown as a still.
- **Reading modes (`reading.rs`, `strip_view.rs`).** `V` cycles Single, Spread and Strip; the View menu names them
  and holds the spread's Right to left and Cover alone (`prefs.json` `spread`). The mode is remembered only as
  part of a gallery's place (below).
  Spread and Strip draw at fit only and show stills: no zoom, pan, pinch, turning keys or animation there, and a
  slideshow switches back to Single. Spreads and the strip follow the viewer's order (the sequence), as ← → and
  the filmstrip do.
  - *Spread*: two pages fitted each into half the stage, meeting in the middle; a page alone is centred. ← →
    move a spread (swapped right to left); the mouse's side buttons keep their meaning. Picture actions act on the
    page under the pointer (the right-click's page while its menu is open), else the first page in reading order.
  - *Strip*: laid out from the listed sizes only (`strip_offsets`: an unknown size is square), so laying out 5000
    pictures decodes nothing (`strip_never_decodes_to_lay_out`, `bench_strip_5000`). Only the pictures on screen are
    drawn. Those on screen and two either side decode off the UI thread at most at the strip's width in device
    pixels (`Kind::Strip`), into the viewer's `Budget`, nearest the current picture first; the rest are let go.
    The current picture is the one a third of the way down the screen, or the last at the very end.
  - The strip is its own small virtual list over `strip_offsets` rather than GPUI's `list()`: a `ListState`
    takes no per-item heights (only a uniform hint), learns heights by laying items out, and its `scroll_by` walks
    the measured heights only, so jumps (Page Down, End, the filmstrip) over unmeasured pictures land wrong. The
    offsets already say where every picture is; drawing the visible ones is a binary search.
  - The strip decodes nothing until it is laid out (its width is the decode width), and each strip decode records
    the width it was made for: one made for a strip more than 10 % narrower than now is decoded again (full
    screen). Offsets and scroll are `f64`: a 50k-picture strip runs past 80 M px, where `f32` steps are 8 px.
  - A spread remembers the side under the pointer, not the page, so after an arrow key the actions act on the new
    spread's page on that side.
- **Remember where I was (`places.rs`).** `<data>/mezzotint/places.json`
  `{"galleries":{"<folder>":{"file":"<content id>","mode":"strip"}}}`: the picture a gallery's own viewer last
  showed and its mode. It is viewing history, kept as seen is (ADR 0017): set in memory as each picture shows,
  written with seen (every 30 s and when the viewer closes, off the UI thread), dropped on quick-hide, let go whole
  on lock and close, never backed up, sealed with a key, cleared by Clear what I've seen and forgotten with a
  gallery the purge deletes. At most `MAX_PLACES` (10 000); the least recently written go first. Opening a
  gallery's grid scrolls to its place's picture with the keyboard on it (Enter opens it); Continue where I was
  (`gallery.continue`) opens the viewer there in its mode. A mix, Starred, a search or a look's results leave no
  place. An Encrypt renames the folder keys (`FOLDER_REFS`) and the file values (the picture renames).
- **Surprise me (`surprise.rs`).** A weighted pick without replacement, unseen galleries 4 : seen 1, this session's
  last 20 picks only after every other gallery (memory only, let go on lock and close); the random number is passed
  in. The candidates are `galleries()` with at least one picture. Surprise me opens one gallery's grid, Surprise
  mix plays ten shuffled (the owner's order setting is left as it was). Neither has a default key.
- **Ken Burns (`slideshow::ken_burns`).** A third transition, after the crossfade in `t`'s cycle (`"kenburns"` in
  `prefs.json`; an unknown word still reads as Fade). It keeps the crossfade between slides and, while the show
  plays, scales the picture from fit to 1.12 times fit (out, on odd seeds) and moves it toward one of four corners
  over the whole interval; the seed is the picture's index, so each picture moves its own way, the same way each
  time. The picture is only ever grown about its middle and then moved by at most the overhang, so it always
  covers what it covered at fit (`never_uncovers`). The progress is the show clock's (`Clock::fraction`) and
  moves on the executor's clock, redrawing only while it applies. A pause (Space, the cover, a non-looping show's
  end) holds the picture where it is; playing again carries on from there to the end over the fresh interval, so
  nothing snaps (`ken_burns_moves_on_clock`). At a slide change the leaving picture fades out where its last frame
  put it, not at fit (`ken_burns_leaving_keeps_its_place`). It applies at Fit when the person
  hasn't zoomed, in a single view, and not in a fast show or with the system's reduce-motion setting: those
  crossfade. An animated picture plays under it (the frame drawn is the one shown).
- **Help.** The topics `animated-pictures`, `rotate-and-flip`, `gestures`, `strip-and-spread`, `where-i-was` and
  `surprise-me` say all of the above in plain words; the viewer's own labels they name are checked on an open
  viewer (`viewer_labels_on_screen`). The viewer has no Help place, so those topics have no Show me.

## Consequences

- Memory stays flat however long an animation is (`long_animation_bounded`, `bench_play_rss`), and the frame timer
  is testable on the fake clock (`plays_on_executor_clock`).
- Stepping back a long way through a long animation costs a decode from the start; frames never leave memory any
  other way than through the ring.
- No new dependency: `image` already decodes every frame with the features the workspace enables.
- A lock ends the decoder thread only when its current frame finishes, so it may hold the decrypted picture bytes
  (an `Arc<[u8]>`, not zeroized) for that long. It holds no key and no library handle; the still decodes have the
  same exposure.
