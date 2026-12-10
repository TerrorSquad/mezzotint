# 0035. A history of addresses, sealed, kept until the owner clears it

- Date: 2026-12-10
- Status: Accepted

## Context

The owner asked for a history: every address worked with (galleries, favourites folders, organizers, listings,
subscriptions), recorded as it happens and kept after a gallery is deleted or a download removed, so an address can
be found and downloaded again. ADR 0009 kept the download archive to digests, never addresses, so a stolen disk
doesn't list every address ever saved. A history of addresses is the opposite choice, made on purpose.

## Decision

- **Its own file**, `<data>/mezzotint/history.json` (`{"v":1,"entries":[…]}`), sealed with a key, mode 0600, written
  whole and atomically through `fsio`. Not a table in the index: a conversion drops the index and the index is rebuilt
  from the galleries, and the history must outlive both. Not append segments like the archive: an entry changes as its
  outcome settles and moves to the top when worked again, and a whole JSON file is what a conversion seals again and
  renames gallery folders in (an `OWN_FILES` row and a `FOLDER_REFS` row, `entries.*.gallery`).
- **An entry**: the address, its kind (gallery, favourites folder, organizer, listing, subscription), when it was
  last worked with, how it went (queued, downloaded N pictures, found N galleries, failed and why, stopped, removed,
  watching) and the gallery folder it became. One entry per kind and address; at most 100,000, the oldest go.
- **One recording path**: the download engine holds it in memory and changes it only through `Inner::note`, called
  where a download is added (by the owner or a subscription's check; not a Repair), a Find or listing read starts, a
  subscription is made, and where each ends or is removed. It is written a moment after a change (one write for a
  paste of many addresses) and at shutdown. An arrival acted on is recorded as what it became (a download or a Find
  read): arrivals themselves stay in memory only.
- **What it never holds**: a cookie, a header, a picture's bytes, a request's answer. Nothing in it derives `Debug`,
  and nothing logs it.
- **It amends ADR 0009 for this record only**: the archive still keeps digests. The history is a separate record the
  owner can see and clear (all of it, or one site's), and Clear writes the file at once.
- **Out of sight**: the window reads it through `history::rows`, which asks the one filter (`out_of_sight`,
  `in_sight`): an entry whose gallery is out of sight is a row with no address ("Hidden gallery"); in Safe mode an
  entry naming no gallery hides too. Nothing shows under the cover or while locked (the engine is gone then).
- **Backed up** like the owner's other own files; **not in the rebuild file**: the rebuild file is what a library is
  downloaded again from, and the galleries' sources already say that; the history would only make it bigger. Start
  over removes it with `<data>/mezzotint/`.

## Consequences

Someone with the drive and the key, or a plain library's drive, can read every address the owner worked with until
the owner clears the history. A damaged history file stops the engine's start, as a damaged job or cookie file does,
rather than be written over with an empty one.
