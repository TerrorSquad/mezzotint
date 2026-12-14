# 0041. Sort what arrives

- Date: 2026-12-14
- Status: Accepted

## Context

Downloads and subscriptions bring pictures in faster than they can be looked at, and nothing gathered them: they
sat in their galleries among the rest, and deciding about them meant opening each gallery, starring, rating and
moving to the Trash one picture and one undo step at a time. A watched folder that suddenly listed hundreds of
galleries queued them all at once. Milestone 47 takes a picture from download to decided without a new network
path, a new stored library file or a new way to write: every choice still lands as an ordinary `Edit` through
`apply_edit`, and every list still goes through `OpenLibrary`'s listing functions.

## Decision

- **New pictures.** `Screen::NewPictures` lists the pictures matching the fixed query text `unseen added:30d`
  (`new_pictures::QUERY`) through `pictures_matching`: not opened in the viewer yet, with a file time in the last 30
  days, so a library's years of never-opened pictures don't flood it and no baseline is stored. Its sidebar row,
  `nav.new`, sits after Home with a count read off the UI thread (never drawn under the cover or locked, never in the
  tray or dock); in a sidebar that grows it appears once a count lands or its screen is visited. **Mark all as seen**
  writes seen marks through `SeenWriter`, history like any other seen mark, not an `Edit`.
- **Go through one by one** (`pictures.go_through`; the code says `pass`). A viewer mode over the picked or shown
  pictures: keep, move to the Trash, star, rate or tag each one, with nothing written until **Apply**, which lands
  every choice as one `Edit::Batch` (stars, ratings, tags, then the move to the Trash) and one undo step. Single mode
  only, no places written; a lock, close or the panic key let it go and write nothing; nothing is applied while
  covered.
- **The viewer's three options**, in `SlidePrefs` (`viewer.opensAt`, `viewer.keepZoom`, `viewer.moveOn`, serde
  defaults): **Opens at** Fit or Actual size (a viewer opened playing starts at Fit, for Ken Burns and the fade);
  **Zoom when you move on** Back to fit or Keep (a hand zoom keeps its scale and the picture point under the
  centre, as a fraction, then clamped as `zoom::pan` clamps: `zoom::carried`; Single mode, not while playing);
  **After a star or rating** Stay or Show the next picture (the star or rating is sent first, then `step(1)`, which
  follows **At the last picture**; Single mode, not while playing). Moving to the Trash already showed the next one.
  Stopping the smoothing above 100 % can't be done: GPUI's only atlas sampler is linear, with no per-image filter.
- **Keeping one duplicate carries the other's marks.** **Keep left** / **Keep right** bring the other picture's tags
  (the union), a higher rating (when the files differ: ratings are by file name) and its star, with the move of the
  other to the Trash, as one `Edit::Batch` and one undo step labelled by what came over. Each side shows "Bigger",
  "More tags", "Rated higher" and "Starred" chips in words. **Keep all the bigger ones…** doesn't carry.
- **Compare what you picked.** `pictures.compare` with 2-6 still pictures picked opens an always-dark survey that
  tiles them, zooms and pans them in step (`compare.rs`'s maths) and takes pictures out of the comparison, never the
  library; **Move the N others to the Trash** is one `Edit::SetAside`. Its decodes go through the one decode path
  and face blur, within a `preload::Budget`, and go at Done, a lock, a close, the cover and a narrowing view.
- **A watched listing queues at most `watch::PER_CHECK` (20) galleries a check.** This amends ADR 0009: a listing's
  check queues at most `watch::PER_CHECK` galleries; the rest wait in `held` (`Subscription.held`, `serde(default)`,
  addresses never drawn, only their count), and later checks take from `held` first. **Fetch the rest** on the
  Watching row queues every held gallery on the owner's click. A gallery watch keeps **Ask first** as its cap.
  `held` has no cap of its own, on purpose: it holds only addresses already listed, and whatever it holds is queued
  through the ordinary lanes, gaps and limits, 20 a check or all at once on **Fetch the rest**. `held` isn't carried
  in the rebuild file: after a rebuild the listing's first check is a baseline again, so galleries held then are
  not queued (the owner can download them from Find).
- **Watching says what happens.** One summary line under Watching: how many are watched, found something this week,
  paused, waiting on a site's check and have more waiting, each part only when it isn't zero.

## Consequences

- `opensAt`, `keepZoom`, `moveOn` and `held` are optional with serde defaults: a library made before this milestone
  opens as it did, and unknown keys are kept. Its sidebar gains **New pictures**, as every row shows there.
- A pass, a survey and the New pictures count are memory only and follow the cover, lock and panic rules.
- A listing check queues fewer galleries, never more, and nothing requests by itself that didn't before.
