# 0037. One start screen, and the recent libraries beside the data folder

- Date: 2026-12-10
- Status: Accepted

## Context

Mezzotint remembers the data folder used last (`<config>/mezzotint/data-dir`) and opens it at start. When the owner
moved the library and started Mezzotint, it said the folder wasn't there and asked "Is the drive plugged in?", on a
card ("The library didn't open") apart from the first start's ("Your library"). The owner asked for one first screen
in the shape of another desktop app's (an icon, a title, one panel of choices), honest about a moved library, and a
list of recent libraries as editors keep recent projects.

## Decision

- **One start screen** (`Screen::Start`, `start_screen.rs`) for the first start, a library that isn't where it was
  left, and Switch library…: the missing library and why, **Find it…** and **Try again**; **Open a library…**, **Start
  a new library** and **Rebuild from a file…**; the recent libraries once there are two.
- **Moved or unplugged** (`paths::why_missing`): "unplugged" only for a folder under a removable-drive mount
  (`/media/<user>/<disk>`, `/run/media/<user>/<disk>`, `/mnt/<disk>`, `/Volumes/<disk>`) whose mount point is gone;
  anything else may have been moved, renamed or deleted, or be on an unplugged drive, and says so.
- **Find it…** reads only the folder the owner picks: a library there whose `library-id.json` id (its own, or the
  one it was made under before a move, ADR 0019) is the missing one's opens, and its new place is remembered; a
  library with another id says "This is another library." and waits for **Open anyway**; a folder with no library
  says so and nothing changes. A plain library that never needed an id can't be told apart and counts as the same.
  Nothing searches the disk.
- **`recent-libraries.json`** in Mezzotint's per-user folder beside `data-dir` (`recents.rs`):
  `{"marker":"mezzotint","libraries":[{"path","id","encrypted","lastOpened"}]}`, at most 10, newest first, one row
  per path. Plain like `data-dir`: it holds paths and ids, no library content, and it is read before any key is known
  (a sealed file would need a key the screen doesn't have yet). Mode 0600, written whole and atomically. A file that
  won't parse, or has no `marker`, reads as no rows and is only ever replaced whole by a fresh list. Noted on every
  successful open; **Remove from this list** drops a row and never touches the folder; Start over removes this
  library's row (the file with its last row).
- **An encrypted library's path is never drawn** before the owner asks: its row reads "Encrypted library" until
  **Show path** on that row (memory only, gone with the screen), and so does the missing block for it. The path is in
  the plain file, as `data-dir` already was: the rule keeps it off the screen, not off the disk.
- Nothing the screen does writes inside a library.

## Consequences

- Switch library… shows the start screen with the library still open; picking another closes it as a lock does,
  picking it again goes back.
- A second plain file in the per-user folder: Start over's list and CLAUDE.md name it.
- Replaces the "Your library" and "The library didn't open" cards for a missing library; other failures to open
  (another process holds it, a custom galleries folder unplugged) keep the problem card.
