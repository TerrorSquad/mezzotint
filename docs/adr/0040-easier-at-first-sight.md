# 0040. Easier at first sight

- Date: 2026-12-13
- Status: Accepted

## Context

A first look at Mezzotint showed a sidebar of every screen at once, failures that read the same whatever their cause,
no way back, and nothing to say how to get pictures in or why a download needed a sign-in. Milestone 46 makes the
first hour easier without adding a new network path, a new stored library file or a new way to write: each change
reads what the engine already knows, or moves a choice the owner already had.

## Decision

- **Failures are named by cause, read from typed data, never from the words.** `NetError::BotCheck { sign_in, .. }`
  (true for a login redirect and for 401/403) reaches the job as `bot_sign_in` (`botSignIn`, `serde(default)`) and
  `JobSummary.sign_in`; `FailReason::SlowDown` is set where a rate limit ends a job or an item and counts as
  `Cause::Refused` in site health. One pure classifier, `Failure::of(&JobSummary)`, gives `SignIn`, `Check`,
  `SlowDown`, `SiteChanged`, `Gone`, `KeptOut`, `Library` or `Other`, each with its row line and button; Needs
  attention gets one line per cause with a **Show** that narrows Recent. A hidden gallery's row still says only
  "Hidden gallery" plus the cause words, with no address button.
- **Sign-in help sits where it fails.** **Set up sign-in…** opens a card over Downloads: sign in in the browser,
  export its cookies as a cookies.txt file, import it here (**Import cookies.txt…**, the one function Settings ›
  Sign-ins also uses). "May have expired" is read once a second from the jar's soonest expiry for the row's site,
  never showing a cookie's name or value.
- **Drop and paste.** Folders dropped on the main area go to the Import screen, planned and waiting for its own
  **Import** click. Picture files dropped alone are read in memory off the UI thread (at most 200 files and 512 MiB)
  and land as one `Edit::Imported`, or as `Edit::AddPictures` on a gallery's screen. Ctrl/Cmd+V on a grid sends
  addresses to the arrivals panel and handles a picture like one dropped file. No temp file, no recorded path;
  refused while covered, locked, converting or in the viewer. GPUI hands over only file paths, so links arrive by
  paste.
- **Back and forward.** Two in-memory trails of at most 50 visits (a screen, and a gallery's current picture),
  recorded by `go()` between navigable screens (not Start, Key needed, Problem, Converting, Play, the site editor).
  `app.go_back` and `app.go_forward` on `alt-left` / `secondary-[` and `alt-right` / `secondary-]` in the root
  context, and the mouse's side buttons outside the viewer. Dropped at lock, close, the panic key and a narrowing
  view. Esc stays "up".
- **Home.** `Screen::Home`: single-row shelves of covers (Continue, New since you last looked, Recently added,
  Starred) and a Surprise me card, each left out when empty, built off the UI thread from the usual listings
  (`Shown` applies) and let go at lock and close. No new stored data.
- **A sidebar that grows, only for new libraries.** `SidebarPrefs.grown: Option<Vec<String>>`: `None` shows every
  row (every library made before this milestone); a library opened with no `prefs.json` and no galleries gets
  `Some([])` and Home as its start screen. Overview, Sites, Trash, Duplicates, Rules and Plugins appear when there is
  something to show (or their screen is visited) and stay once grown; a Show me ring or tour step draws one for its
  span and saves nothing.
- **Try your recovery key.** `prefs.json` `security.recoveryCheck { dueMs, doneMs }`: due 7 days after a finished
  Encrypt or Rotate, and now for an encrypted library with no record. A banner on Galleries and Settings › Security
  open a dialog whose one masked field takes the recovery key or the passphrase; nothing about the library changes,
  and the text lives in `Zeroizing`.
- **What the sample pictures and the directory left.** `demo::ENABLED` is on (the `demo-1` asset matches the pinned
  size and SHA-256), so **Add sample pictures** shows and the guide names it. `directory::ENABLED` stays off until
  `TerrorSquad/mezzotint-plugins-directory` is public and the owner's key is pinned; meanwhile the Plugins screen
  draws no Directory tab (it was a dead end), and tests reach it through `TEST_SOURCE`.

## Consequences

- Failure rows, Needs attention and the sign-in card depend on typed causes, so a new failure kind is a `Failure`
  variant with its own words, not a new string match.
- `botSignIn`, `grown` and `recoveryCheck` are optional with serde defaults: older job files and `prefs.json` read as
  they did, and unknown keys are kept.
- Every drop, paste and trail is memory only and follows the existing cover, lock and panic rules.
- A library made before this milestone keeps its full sidebar and its start screen.
