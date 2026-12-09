# 0014. Stillroom writes the organising files: tags, picture tags, notes, covers, order and titles

- Date: 2026-12-02
- Status: Accepted

## Context

The library format (ADR 0010) already defines a gallery folder's organising files: `tags.json`, `picture-tags.json`,
`note.txt`, `cover.json`, `order.json` and `gallery.json`'s `title`. Until milestone 15 Stillroom only read them.
Milestone 15 lets the owner tag galleries and single pictures, write a note, pick a cover, put pictures in their own
order, rename, and merge and split galleries. Those changes belong in the files the format defines, not in a store
of Stillroom's own, so a library stays one folder that any later Stillroom reads.

## Decision

- **The files and their written shapes**, each pinned by an insta snapshot (plain) and a keyed round trip
  (`crates/stillroom-core/tests/organise.rs`): `tags.json` `["a","b"]`; `picture-tags.json` `{"<file>":["a"]}`, keys
  sorted; `note.txt` UTF-8 text with LF line ends; `cover.json` `{"file":"<file>"}` or `{}`; `order.json`
  `["<file>", …]` naming every picture; `gallery.json` `title` (written in the engine's two-space layout).
- **Edits, one shape per file.** `Edit::Tags`, `PictureTags`, `Note`, `Cover`, `Order` and `Title`
  (`crates/stillroom-core/src/organise.rs`) carry the whole new value; `apply` returns the whole old value as the
  undo. Bulk tagging and a tag rename are built by the caller as these values (a rename as one `Batch`). `Order`'s
  undo is the whole order before (so a partial `order.json` undoes to the same order); `Cover`'s undo of a pin on a
  picture that is gone is no pin, which shows the same.
- **Read-modify-write, unknown keys kept.** Every write reads the file, changes only its own part and writes it back
  through `write_stored` (atomic, sealed with a key) under the index lock, then reads the gallery's rows again. One
  write per gallery file per edit, whatever the batch size. Keys and entries Stillroom doesn't know are kept in
  place (`serde_json` with `preserve_order`), as are `picture-tags.json` entries for files no longer there. A file
  that won't open (sealed, wrong key, damaged), isn't JSON or isn't the shape expected is an error and is never
  replaced with a default.
- **No deletions.** An empty note is an empty `note.txt`, a cleared cover `{}`, a picture with no tags drops only its
  key. Rename writes `gallery.json` `title` only, never a folder rename: folder names are ids (keyed) or slugs that
  jobs, collections and the trash name. A title is trimmed, control characters removed, at most 200 characters; a
  blank one is refused (the dialog asks for one), so a title is never written empty. Rename is refused for a gallery a download is
  writing to (the engine rewrites `gallery.json`); tags, notes, covers and order are not.
- **Tag cleaning.** Unicode lower case, commas, control and format characters (zero-width ones) removed, NFC
  normalised, trimmed, inner whitespace runs as one space, at most 64 characters (on a character boundary), at most 200 per gallery or picture, duplicates dropped
  keeping the first. Lower case keeps `Cats` and `cats` one tag without a display and compare split.
- **Merge and split** (`crates/stillroom-core/src/regroup.rs`) hard-link pictures into the target (a drive without
  links gets a copy of the stored bytes, read back; never sealed again) and only once the target is complete trash
  the source gallery (merge) or set the moved copies aside (split) with milestone 13's trash. Nothing is removed on
  the way, so both undo.
  - **Staging.** Links and copies are made first in `images/.staging/<ms>-<random>/`, holding no lock (a long copy
    never stalls the library), then renamed into place under the index lock. One regroup at a time (a process-wide
    lock); each clears what a stopped one left, and so does opening the library; the `.staging` folder itself is
    removed after every regroup. Backup, Verify and a key conversion skip `.staging` as they skip `.restoring`, and
    a conversion clears it before it begins. It is never followed through a symlink.
  - **Hard links are safe here** only because every writer of a library file replaces it by rename (`write_stored`),
    never in place: a gallery's later write never reaches its twin's picture.
  - **Merge writes** `into`'s `gallery.json` records and sources, stars, hidden flags, picture tags (`Edit::Traces`),
    its tags and note (`from`'s joined after its own; a joined note past 20,000 characters is cut, the whole one stays
    with `from` in the Trash), the whole `order.json` (`into`'s pictures in their order, then `from`'s in `from`'s
    order) and the plain collections holding `from` (they gain `into` just after it). Several picks are one `Batch`
    of merges, in the order picked.
  - **Undo parts.** A merge's undo is `RestoreGalleries(from)`, `Unlink` (the links taken out where `from` holds the
    same picture), `Order`, `Traces` (marks out), `Tags`, `Note`, `Collections`, applied in that order; a split's is
    `Restore` (the leftovers back), `Unlink`, `TrashGalleries(new)`. `Unlink` never sets aside: a picture whose twin
    is gone (a leftover purged from the Trash) stays where it is and stops the undo there, saying so, so the new
    gallery holding it is never trashed. An undo or redo whose parts touch a gallery a download is writing to is
    dropped whole, never in part.
  - **In use.** Merge, split and rename are refused for a gallery in `galleries_in_use()`; tags, notes, covers and
    order are not.
  - **Collections** live at the data root, `<data>/collections.json` (`[{"id","name","galleries"}]`), not in a
    gallery: entries Stillroom doesn't understand (rules, unknown fields) are kept in place.
- **A drag in a searched grid** sends the whole order with the dragged pictures taken out and put back just before
  the shown picture they were dropped on (`OpenLibrary::order_moving`): pictures the search hides keep their places.

## Consequences

- An older Stillroom's edit keeps a newer one's fields; a library edited here reads the same anywhere.
- The index stays a cache of these files: no tag table of Stillroom's own.
- A damaged organising file blocks its edit with an error until it is fixed or restored, rather than being lost.
- A merged picture is one file under two names (the target and the trashed source) until the Trash is emptied: a
  backup or a key conversion stores it twice meanwhile, and the Trash's size counts space that emptying it won't
  free.
