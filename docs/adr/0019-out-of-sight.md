# 0019. Hidden galleries and safe mode: two marks in labels.json and one filter in the index

- Date: 2026-12-08
- Status: Accepted

## Context

Milestone 19 lets the owner hide galleries so they appear nowhere until revealed, and switch to a safe mode that
shows only galleries marked safe (someone looking over their shoulder). "Nowhere" has to hold on every path the
window lists from: grids, searches, smart folders, Starred, slideshows, look searches, Duplicates, Statistics, tag
suggestions, site counts and the Trash. A check per screen would be missed on the next screen added, so the rule
has to live below the screens. The download engine, though, must keep seeing every gallery: a download into a
hidden gallery, and the dedupe against what it holds, work as before.

## Decision

- **Two marks, in M16's file.** A gallery's `hide` and `safe` are keys of its entry in `labels.json` (ADR 0017),
  `true` or absent (cleared drops the key, an entry left empty drops itself), keyed by folder name like its rating:
  `{"galleries":{"alpha":{"rating":4,"hide":true},"beta":{"safe":true}}}`. No file of their own, so no new
  `OWN_FILES` or `FOLDER_REFS` row; sealed with a key like the rest of the file. They are not the format's
  per-picture `hidden.json`, which keeps its meaning. Changed only through `Edit::Hide` and `Edit::Safe`
  (`(gallery, on)` pairs; the undo is the old values of what changed, last first), through `apply_edit`.
- **The cache.** Index step 8 adds `hide` and `safe` columns to `gallery_labels`, filled with the rest of the label
  cache when the library opens and after each label write.
- **`Shown`, per open library, memory only** (`shown.rs`): `reveal` (hidden galleries shown, for this session) and
  `safe_only` (only galleries marked safe and not hidden, whatever `reveal` says). The window sets it; every open
  starts at the usual view, so a reveal never outlives a lock or close.
- **One filter.** `index::sight` is the one SQL condition on `g.name` for the three views (usual: not hidden;
  revealed: everything; safe: safe and not hidden), fixed text with no value in it, each label list read once per
  query. Every listing the window reads applies it: the query evaluator's `WHERE` (`galleries_where`,
  `pictures_where`: grids, searches, smart folders, collections), `galleries`, `pictures` (a gallery out of sight is
  `NotFound`, as one that isn't there), `starred`, `play`, `sites`, `all_tags`, `tagged_pictures`, `statistics`
  (every count), the look searches and duplicate pairs (through the one map of visible pictures), and the Trash
  listing (by each entry's folder name, `in_sight`). Rows the engine owns (Downloads, Watching) can't be filtered in
  SQL: `out_of_sight` and `in_sight` tell the window which to label "Hidden gallery".
- **The engine's lookups never filter**: `every_gallery` (the engine's "is this address in the library"),
  `picture_from`, `gallery_with_source`, the index's `pictures`, `all_pictures` and `hashes`, the looks indexer, and
  the edits, which act on the names they are given.
- **Every listing picks a side.** `every_listing_classified` reads every core source that adds to `OpenLibrary`,
  `Index` or a backup's reading (and the one-shot gallery readers) and fails on a `pub` or `pub(crate)` function
  returning gallery or picture names that isn't classified: `FILTERED` (a row of `every_path_hides`, which runs it
  under every `Shown`), `ENGINE_ONLY`, `LOOKUP` (by-name maps the window asks about a name it already shows),
  `WINDOW_FILTERS` (the Restore list, Verify's list, collections: the window filters them itself) or `NOT_NAMES`.
- **Hiding fails closed.** The marks are read strictly (a `labels.json` that isn't JSON, isn't in shape or won't
  open is an error, never "no marks"). When they can't be read into the index, its label cache keeps every `hide`
  and drops every `safe`, and the marks are *unknown*: every listing is empty but under a reveal, until they read
  again, and the window says why. `sight_generation` moves with every `set_shown` and every read of the marks, so a
  listing that began before is dropped rather than drawn.
- **A gallery restored from the Trash under another name** (its own was taken meanwhile) keeps its hide and safe
  marks, written for the new name before the folder moves there. The name it left keeps `hide` (a mark on the
  wrong gallery only hides) and loses `safe` (a safe mark only lets a gallery show).
- **Per-picture reads** (`thumbnail`, `picture_bytes`, `picture_path`) don't filter: they list nothing, the engine
  and the editors use them, and a check there would put the index lock in every thumbnail load. The window asks
  only for pictures of what it lists, and drops what it holds when the view narrows.
- **The library id's folder digest is salted and stays off backups.** `library-id.json`'s `folder` was the
  unsalted SHA-256 of the data folder's real path, and every backup carried a copy: a lost drive confirmed a guessed
  path (a home folder, a usual place) with one hash. It is now `SHA-256("stillroom/library-folder\0" ‖ id ‖ "\0" ‖
  real path)`, first 16 bytes in hex, so no table of common paths fits every library. Salting alone isn't enough,
  since the salt sits beside the digest, so the backup's copy carries `id` and `was` only; the manifest records the
  copy's own digest. A file holding the old digest of this very folder is this folder's: it is rewritten in place
  (plain, atomic) with the salted digest and **the same id**, so the keychain entries and every backup's manifest
  that name the id still find this library; anything else is a copy or a move, as before. A backup made earlier
  keeps its old copy until its next run replaces it (backups never delete). A library rebuilt by hand from a backup
  reads as a copy (a new id, the old one in `was`), which it is, and finds its key through `was`.

- **The clipboard only loses what Stillroom put there.** Copy picture writes a PNG made in memory (never a file) and
  keeps the SHA-256 of its bytes. From an encrypted library it is cleared after a minute (on the executor's clock),
  at a lock and at quit; the panic key clears it in any library. Each clear first reads the clipboard back and
  clears only when an image with that digest is still there: X11, Wayland and macOS all read an image back through
  GPUI, so no change counter or "nothing copied since" stand-in is needed. A copy that lands under the cover or
  after its library was let go is dropped.
- **Platform calls only through safe bindings.** Hide from screen sharing sets every window's sharing type (None, or
  ReadOnly) with objc2-app-kit's safe `NSApplication::windows` and `NSWindow::setSharingType`, on the main thread;
  Linux has no way for an app to ask, so the switch isn't drawn there. Lock when the screen locks listens on D-Bus
  (zbus, already in the tree): the screen saver's `ActiveChanged(true)` and logind's `Lock` for this session.
  macOS has no safe binding for its lock notification, so the setting isn't offered there. A desktop that announces
  nothing (swaylock or hyprlock started by an idle daemon) is not heard.
- **A panic or screen lock is owed by the open that lands.** One that comes while an open (or its engine's start)
  runs is recorded for that open's generation, and an open that a running task starts afterwards (Save in
  keychain's, a conversion's end) carries the record over; only the owner's own Unlock, Try again, Save in keychain
  or folder pick clears it.

## Consequences

- Hidden is a view, not a lock: the files are where they were and the engine reads them as before. With a
  passphrase the window asks for it before a reveal (milestone 19's window task); the library's encryption is what
  protects the pictures.
- The command line lists the usual view (hidden galleries left out).
- Collections keep their hidden members in `collections.json` (an edit of a collection must not drop them); the
  grid that shows a collection filters them, and so must anything that counts them.
- Left out, each easy to add later: hiding single pictures, a timed reveal, a panic key that works while another
  app has the keyboard, clearing the clipboard in a plain library after a minute.
- GPUI 0.1.19 offers a copied image on Wayland under text types only, so other programs there paste nothing yet;
  Help says so. X11 and macOS paste it.
