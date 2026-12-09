# 0013. Setting aside from the window, galleries to `.trash`, and a 30-day purge as the one deletion

- Date: 2026-11-30
- Status: Accepted

## Context

Until now Mezzotint never deleted a library file: the download engine set a replaced or similar picture aside
(`<file>.deleted`, its time in the folder's `deleted.json`) and nothing ever removed it. Milestone 13 lets the owner
set pictures and whole galleries aside from the window and get them back from a Trash screen. Things set aside need
to go away in the end, or the trash only grows; and the library format already has a trash of its own
(`.deleted` files, `images/.trash/<ms>-<name>/`), which a library may hold from before.

## Decision

- **The format's own trash, one implementation.** `crates/mezzotint-core/src/trash.rs` sets pictures aside and back
  (rename to and from `<file>.deleted`, the time in `deleted.json`, sealed with a key, one write per gallery) and
  moves a gallery to `images/.trash/<ms>-<name>/` and back (to a free name when `<name>` was taken meanwhile: `-2`
  plain, a new random id with a key). The engine's single-picture set-aside (`store::set_aside`) is the same code
  under the same lock. Every move is a rename inside the images folder after `assert_available`; `.trash` is made
  with `mkdir_in_library`. A restore never replaces a live file: the `.deleted` copy then stays, on its own clock.
- **The purge is the one deletion.** It deletes a `<12 hex>.<ext>.deleted` file whose record is 30 days old or more,
  and a `.trash/<13-digit ms>-<gallery name>` folder whose ms is. Names are matched by shape; a symlink, a file
  where a folder belongs and anything whose name doesn't parse are left. A `.deleted` file with no record gets one
  at the purge's time instead of being deleted, so nothing goes early; a record that won't open is left alone, and
  so is everything it would time. It runs after each open's first sync, on a background thread (Task 5), and stops
  between galleries when asked (a lock or a quit). A due `.trash` folder is first renamed `.trash/.purging-<entry>`
  under the index lock a restore also takes, then deleted, so a restore racing the purge wins whole or finds nothing;
  a `.purging-` folder a quit left is deleted next time. A time at or before 2020-01-01 (`FLOOR_MS`, a clock far in
  the past) means "no time known" and is never due: a set-aside under such a clock is stamped with exactly
  `FLOOR_MS`, and the purge, run with the clock right, stamps such a record (and renames such a `.trash` entry) with
  its own time, so it goes 30 days after that, never at once. A file that won't delete is skipped, not fatal. The
  purge also stops between a gallery's files and drops records whose file is gone (a purge stopped part way).
  It can't stop inside one `.trash` folder's deletion: a lock or quit then keeps the library (and its key) open
  until that folder is gone. A lock within `PURGE_AFTER` of an open skips that open's purge (the next open runs it).
- **A purged picture leaves a tombstone** (added in milestone 20, ADR 0018's Repair): its `deleted.json` entry stays
  as `{ "purged": ms }`, with no file, so Repair never takes a picture the owner let go for one lost on disk. Restore
  and the Trash screen ignore tombstones; they are sealed and converted with the rest of `deleted.json`. The purge
  keeps one only while `gallery.json` records its picture and no live copy is back, so a gallery's tombstones never
  outnumber its recorded pictures. A purge from before tombstones existed left none, and an older build writing a
  gallery's `deleted.json` drops them; Repair takes such pictures for lost, so its notice says how many it fetches.
- **Thumbnails are left.** They are a cache: a restored gallery shows at once, and a gallery purged leaves only
  files the thumbnail cache may drop.
- **The archive keeps a trashed gallery's addresses.** A new download of it skips those pictures unless the Downloads
  box's "Fetch pictures I deleted before" tick says otherwise, as for any picture deleted before.
- **Undo is session-only** (milestone 13 Task 2): in memory, dropped on lock, close and quit. Later than that, the
  Trash screen is the way back, for 30 days. `Edit::Batch` makes several edits one undo (the Trash's Restore all:
  galleries then pictures, undone in reverse, stopping where a part stopped).
- **Nothing moves a gallery a download writes to.** The bars and menus refuse a set-aside of such a gallery, and an
  undo, a redo or Restore all's undo leaves it out (`undo::without_busy`), says so, and keeps the entry when that
  leaves nothing: the engine would otherwise make the folder again and split the gallery.
- **No "Empty trash now".** Undo plus 30 days covers mistakes; it can be added when asked.

## Consequences

- Mezzotint now deletes library files, but only through the purge, only by shape, only after 30 days.
- A library's existing trash (from before Mezzotint, or from the engine) shows on the Trash screen and is purged on
  the same schedule.
- One lock serialises every `deleted.json` change in the library; the edits are short renames and one JSON write.
- A gallery restored into a taken name comes back as `<name>-2` (or a new id with a key) while its download job
  still names `<name>`; a later resume writes into a new `<name>`, splitting it. Rare (the name must be taken while
  it waits in the Trash); a rename of the job can come when asked.
