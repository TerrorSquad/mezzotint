# 0009. Subscriptions are ordinary jobs on the owner's standing click; the archive keeps digests in sealed segments

- Date: 2026-11-29
- Status: Accepted

## Context

People stay with tools like Hydrus and gallery-dl for two things Mezzotint lacked: watching a gallery or an artist's
page so new pictures arrive by themselves, and an archive that stops a picture once deleted from coming back on the
next download. Both touch the network and the disk, where Mezzotint's rules are strict: polite downloading,
nothing reads by itself, and nothing new written into the per-gallery files.

## Decision

- **Subscriptions are ordinary jobs and reads.** A watched gallery's check reuses its job (one job per address,
  walked `fresh` from the first page). The walk stops early only after a page with something new was followed by 2
  all-known pages, so a gallery that adds at the top is read just past its new pictures; one that adds at the end,
  or has nothing new, is read to its last page (otherwise the pictures added at the end would never be reached).
  After a walk that was cut off (a failure part way), the next check reads the whole gallery without stopping early,
  so its unread end isn't skipped for good. A watched listing's check reuses the Find read, which doesn't read
  known photos again. Both run in the one `Downloads` engine, on the same per-host
  lanes, gaps, robots.txt rules, Retry-After handling and `galleriesAtOnce` / `galleriesPerSite` limits. There is
  no second network path and no new walker.
- **The owner's standing click.** The rule "nothing reads by itself, a read never queues a download" still holds for
  everything else. A subscription is the owner's explicit, revocable choice, made with a Watch button: only its own
  check reads by itself, and only a listing's check queues the new galleries it finds. A `mezzotint://` arrival can
  never make one. (Amended 2026-12-20: the Find screen's **Download as found** switch is a second standing click, for
  the session only: new galleries a read started there finds are queued as they show.)
- **Watching a folder downloads galleries added after you start watching.** A listing's first clean check (a
  favourites folder's, or a site definition's listing) records every gallery it lists as a baseline (kept as `seen`
  on the subscription), and queues none of them, even the ones the owner left unticked in Find: those were the
  owner's choice. Each later check queues only galleries not seen
  before, not in the library or the download list, and not held back by a skip word, and adds everything it listed
  to `seen`, so a gallery whose download was removed isn't queued again.
- **A night-only check stays at night.** A check cut off by a lock or a quit and found out of the night window at
  the next start is put back (its job stopped, no longer the check) and runs at the window's next opening.
- **The schedule is polite.** The choices are fixed (6, 12, 24, 72 and 168 hours): the floor is 6 hours. Each next
  check is jittered ±10 % (the random number is passed in, so the maths stays pure and tested). A failed check
  doubles the interval per failure in a row, up to 7 days; 5 in a row pause the subscription with the reason shown.
  A bot check never pauses one: it holds every subscription on that site until the owner gets past it, as it holds
  downloads. "Only at night" keeps to the night window already set for automatic retries. Nothing is checked while
  the library is locked or closed; checks that fell due meanwhile start one per minute tick after start.
- **The archive holds digests, not addresses.** The address a picture was actually fetched from becomes its
  `archive_id` (its host, its `picture_identity` and its query sorted, so `a.example/001.jpg` and
  `b.example/001.jpg`, or `?id=1` and `?id=2`, stay apart), then 16 bytes: HMAC-SHA256 under the key's names
  sub-key (`Key::archive_digest`) with a key, the start of SHA-256 without one, so there is one code path. The
  import takes each `gallery.json` entry's `src`. Before a fetch, every variant address of the picture is checked
  (never its thumbnail); a hit on any of them keeps it back, the size probe of a big download included. The
  archive only answers "was this saved?", never "what was saved?": a stolen disk doesn't list every address the
  owner ever saved.
- **Segments plus compaction, not one rewritten file.** Records go into new segment files under
  `<data>/mezzotint/archive/`, each sealed whole (`write_stored_new`) and never changed. Past `COMPACT_AT` segments
  they are merged: the merged segment is written first, then the ones it replaced are removed, so a crash in between
  only leaves records twice. A segment that won't open is an error and the engine doesn't start: an empty default
  would let deleted pictures come back.
- **Import once, then `absorb`.** The library's `gallery.json` files (live galleries and the trash) are read once,
  marked done by `archive/imported` (deleting it forces another import). After that, every gallery a job touches is
  absorbed, which takes in pictures another tool sharing the folder saved since. No re-import button.
- **`Removed` is reused for an archive hit,** not a new status: the vendored retry port reads the job JSON, and an
  unknown status could break it. The job note says how many were kept back and how to fetch them anyway (the
  Downloads box's tick, for one download). The archive comes after `picture_from`: a picture the library still has
  in another gallery is linked as before; only a fetch of something no longer in the library is stopped.

## Consequences

- A check reads every page of a gallery with nothing new, or one that only appends: a 50-page gallery watched
  every 6 hours costs 200 page reads a day, on the ordinary lanes and gaps. One that adds at the top costs its new
  pages plus 2. The interval choices (6 hours to a week) are the knob an owner turns for a long gallery.
- The archive keeps records in memory for up to 5 seconds, and writes them when each job ends: a crash mid-job can
  lose the last few seconds' records, which the next job on that gallery takes in again from its `gallery.json`.
- What couldn't be read at start (a broken `subscriptions.json` entry, a `gallery.json` the import couldn't open) is
  skipped, counted, and said on the Downloads screen (`Downloads::start_notes`).
- The archive grows by 16 bytes per picture identity and never shrinks: there is no "forget this address". The
  tick in the Downloads box is the way past it.
- Subscriptions and the archive are Mezzotint's own files (`subscriptions.json`, `archive/`), sealed with a key.
- Left out, each easy to add later: a sidebar screen for subscriptions, per-subscription filters, importing or
  exporting gallery-dl or Hydrus archives, a full re-import button.
