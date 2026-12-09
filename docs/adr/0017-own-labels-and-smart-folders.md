# 0017. Ratings, colour labels, tag groups, seen and smart folders live in Stillroom's own folder

- Date: 2026-12-07
- Status: Accepted

## Context

Milestone 16 lets the owner rate galleries and pictures 1 to 5, give a gallery a colour label, put tags in
coloured groups, see what they haven't opened yet, keep smart folders that fill themselves, and see the library's
numbers. None of this is in the library format's organising files (ADR 0014): it is Stillroom's own data, so it
belongs in `<data>/stillroom/` with the rest of Stillroom's files, sealed with a key like them.

## Decision

- **What lives where.** Four own files in `<data>/stillroom/`, each changed under the own files' one lock,
  read-modify-write, atomic, sealed with a key, keys Stillroom doesn't know kept in place with `preserve_order`; a
  sealed file that won't open is an error, never an empty default. `labels.json`, `tag-groups.json` and
  `smart-folders.json`, whose edits undo, go through `update_own_json_strict`: a file that isn't JSON or isn't in
  shape is an error and is never written over, and a change that changes nothing writes nothing. `seen.json`, which
  is history, goes through the lenient `update_own_json` (a damaged plain one starts again empty):
  - `labels.json` `{"galleries":{"<folder>":{"rating":4,"colour":"red"}},"pictures":{"<file>":{"rating":5}}}`
    (`labels.rs`): a cleared rating or colour drops its key, an entry left empty drops itself (unless it holds
    keys Stillroom doesn't know). Ratings 1 to 5 (0 clears; above 5 is refused as `BadValue`); seven colours.
  - `tag-groups.json` `{"groups":[{"id","name","colour","tags":[…]}]}`: tags cleaned with `clean_tag`, a tag in one
    group only (a later group loses it), at most 50 groups, names up to 40 characters.
  - `seen.json` `{"galleries":[…],"pictures":[…]}`, sorted (`seen.rs`).
  - `smart-folders.json` (`smart.rs`): each smart folder is a query text plus Match all / Match any.
  Each pinned by an insta snapshot (plain) and a keyed round trip (`crates/stillroom-core/tests/labels.rs`).
- **The keys.** A gallery's labels and seen mark are keyed by its folder name, which a rename never changes (ADR
  0014). A picture's rating and seen mark are keyed by its file name, its content id: the same picture carries them
  wherever it is, so a merge or split carries them with no code. Entries for names no longer in the library stay on
  disk (a merged-away gallery keeps its labels on its trashed name, so undo brings them back) and in the index's
  cache tables; every search joins them with the galleries and pictures that exist, so they match nothing. When the
  30-day purge deletes a trashed gallery for good, its name's labels and seen mark go (`trash::forget_purged`), so
  a new gallery that takes the name later starts unlabelled and unseen; not while a gallery of that name is still in
  the library or the Trash, and not after a lock or quit stopped the purge. Picture entries stay: the same content
  id may still be elsewhere. An encryption renames the folder names: `FOLDER_REFS` rows for `seen.json` (`["galleries","*"]`) and
  `labels.json` (`["galleries","*key"]`, folder names as object keys); picture names follow the content ids like
  every own file's. All four have `OWN_FILES` rows, so a conversion seals them.
- **Edits.** `Edit::Ratings`, `ColourLabels` and `TagGroups` (and the smart folders' edit) carry the whole new
  values; `apply` returns the whole old values of what changed as the undo, through `apply_edit` like every other
  change. Names are checked with `gallery_name` / `picture_name` (tag group ids with `collection_id`) before
  anything is written.
- **Seen's write rules.** Recorded when a gallery screen opens and when the viewer shows a picture; held in memory
  (`SeenWriter`) and written in one go at most every 30 s and when the viewer closes, off the UI thread. A lock,
  quick-hide or close drops what is pending unwritten (`drop_pending`): locking writes nothing new. Seen is never in
  a log, a notice, the title or an error.
- **Seen is not an `Edit` and not backed up.** It is history, not the owner's change: a clear that could be undone
  would keep the history in memory, so Clear what I've seen asks first and is final. A backup leaves `seen.json`
  out, beside `passphrase.json`: a backup drive holds the owner's work, not a record of what they looked at.
- **Smart folders have their own file**, not `collections.json`: rule entries there are kept untouched by
  `collections.rs` (their shape isn't Stillroom's), and smart folders use Stillroom-only data
  (ratings, labels, seen). Their queries never name a folder, so the file has no `FOLDER_REFS` row.
- **The query terms.** `rating:` (with `>=`, `<=`, `>`, `<`, `=`), `label:<colour>`, `unseen` and `has:note`, in
  the one query syntax (`query.rs`, `query_sql.rs`); the values are bound, never put into SQL text. A smart folder's
  Match any is a second join (`OR`) used only by smart folders; the search box stays an AND of clauses.
- **The index mirrors the files** (one additive step): label and seen tables, a cache reloaded whole from the own
  files when the library opens and after each label write or Clear; a seen flush, which only adds, puts just its
  new marks in (about 20 ms on 50k pictures, against 50 for a whole reload; `bench_label_write_50k`). The files
  stay the truth; a conversion drops the index whole.

## Consequences

- Labels are Stillroom's: another program reading the library folder sees none of them.
- A plain `labels.json`, `tag-groups.json` or `smart-folders.json` that is damaged (not JSON, or not in shape)
  reads as empty, and every edit of it is refused with an error until the owner repairs or removes it: it is never
  written over. A sealed one can't be damaged unnoticed.
- Left out, each easy to add later: smart folders over pictures, nested tag groups, colour labels on pictures, a
  switch to stop recording seen, statistics charts beyond a bar list.
