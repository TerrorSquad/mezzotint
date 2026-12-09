# 0029. Delete now: emptying the Trash without waiting 30 days

- Date: 2026-12-22
- Status: Accepted

## Context

ADR 0013 made the 30-day purge the one deletion Mezzotint makes by itself: what waits in the Trash goes once it is 30
days old. ADR 0016 (a conversion's old copies) and ADR 0028 (Start over) added two more deletions, each after its
own explicit step. The owner asked on 2026-12-22 whether things already in the Trash can be deleted by hand, or
whether waiting 30 days is needed: a gallery set aside on purpose takes disk space for a month for no reason.

## Decision

- **Delete now is the fourth deletion.** On the Trash screen each row has **Delete now…** and the toolbar has
  **Empty the Trash…** (everything the Trash lists, which is only what the current view shows: a hidden gallery's
  entries stay). Both are registry actions (`trash.delete_now`, `trash.empty`) that open a confirmation; nothing is
  removed until its **Delete** is pressed. Ticking rows (added the same day) puts the grids' picking bar up, whose
  **Delete now…** (`trash.delete_picked`) asks about the ticked entries through the same confirmation and
  `delete_now`: no other deletion path.
- **The purge's own path.** `OpenLibrary::delete_now(&TrashPick, now)` and `purge` pick entries differently (chosen
  against due by age) and remove them through the same functions (`sweep_gallery`, `remove_entry`): a set-aside
  picture under the aside lock a restore takes, a gallery entry first renamed `.trash/.purging-<entry>` under the
  index lock a restore takes (so a restore racing it wins whole or finds nothing), then removed one file and one
  empty folder at a time through `fsio::remove_file` / `fsio::remove_dir`, so disk faults reach it. The purge's own
  `remove_dir_all` went the same way.
- **What it removes, and never.** Only shape-matched entries: `<12 hex>.<ext>.deleted` files listed in a gallery and
  `.trash/<13-digit ms>-<gallery name>` folders. A `.deleted` file that is a link, or a `.trash` entry holding a link
  anywhere inside, is refused before anything in it changes (the purge now refuses such an entry too). Never a live
  picture, a gallery folder outside `.trash`, or anything named otherwise. A picture whose record won't open is left.
  Refused (`Converting`) while a conversion's journal exists.
- **The tombstone.** A picture deleted now leaves the purge's tombstone (`{ "purged": ms }` in `deleted.json`) while
  `gallery.json` records it, so Repair never takes it for one lost on disk and fetches it again.
- **The confirmation.** Its title names the count ("Delete 2 galleries and 3 pictures for good?"), its body says
  they leave the disk now instead of after 30 days and that this can't be undone; **Cancel** and **Delete**
  (danger). The keyboard starts on the dialog, not on Delete; Esc and a click outside cancel; it holds the keyboard
  like every dialog. Quick-hide's cover, the panic key and a lock close it with nothing removed. The deletion runs off
  the UI thread (a lock waits for it) and a toast says what went, and what couldn't.
- **No undo.** It is not an `Edit` and records nothing on the undo stack: there is nothing to take back. The
  crawler never clicks its Delete (`NEVER_CLICK`) and the monkey never presses Enter or Space into the dialog, as
  neither ever types Start over's phrase.

## Consequences

- The library format's list of deletions grows to four (the purge, a conversion, Start over, Delete now); the
  purge stays the only one Mezzotint makes by itself.
- An interrupted gallery removal leaves a `.purging-` folder the Trash no longer lists; the next purge (or a
  conversion's `finish_purging`) removes it.
