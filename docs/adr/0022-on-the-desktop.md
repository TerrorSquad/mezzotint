# 0022. On the desktop: Pause everything, and the rest of milestone 23

- Date: 2026-12-01
- Status: Accepted

## Context

Milestone 23 puts Mezzotint on the desktop: one switch that pauses everything and is remembered, command-line
actions, a tray icon, running with the window closed, dock progress and the plain tray glyph. Each lets work go on
(or stop) away from the window, so each needs a clear rule for what runs, what waits and what is written. This ADR
covers each in turn: Pause everything, the tray, running in the background and the Dock.

## Decision

### Pause everything

- **One more hold in the download hours' gate** (ADR 0018), not a second waiting path. `Net` keeps a paused flag
  beside the hours; a request whose stop is `Stop::held_to_hours` (a download's, a subscription check's) waits while
  it is on, woken when it changes. The hold is looked at before a request and again after it has its place in the
  site's lane and its gap, so nothing starts after the pause; a request waiting there gives its place back, so the
  owner's own reads of the site aren't stuck behind it. A picture already coming finishes and is saved. One slip is
  accepted: a page request that passed the hold just before the pause can still fetch its site's robots.txt (one
  request per site, never repeated); holding inside that fetch would make the owner's unheld reads queue behind it.
- **Queued and running downloads are held, not stopped.** They keep their place and status; the window says
  "Paused (everything)" on their cards. Resume lets them go on where they were.
- **Find reads stop and are refused.** Turning it on stops every running Find read (what it read is kept, as with
  Stop) and a listing's read (Find its galleries on a page); new ones, Carry on included, are refused with
  `queue::PAUSED` until it is off. The flag is set before the reads are gathered, and a read checks it again as it is
  listed, so none slips between the two.
- **Subscription checks are held without counting a failure.** The minute tick starts no check while paused; a
  check's schedule, failures and last result stay as they were, and a due check runs at the first tick after
  Resume. A listing check whose read the pause stopped records nothing and stays due: the read itself is marked as
  stopped by the pause, so a Resume a moment later doesn't count it as checked, and a read the owner stopped first
  stays the owner's stop. A gallery check already queued
  is a held download like any other.
- **Night retries wait too.** A retry that falls due while paused isn't used up on a held run; it starts at the first
  tick after Resume when that tick is still inside the retry window, else in the next one (a night-only retry
  resumed in the morning waits for the night). Resuming starts nothing that wasn't already due.
- **Saved per library** in `prefs.json` `downloads.pauseAll` (`download/own_prefs.rs`, the engine's part of the file,
  read leniently, field by field, alike by the window and `mezzotint-cli`). The engine reads it as it starts, before
  its first request, so a restart or an unlock never lets a paused library's queue run for a moment. A `prefs.json`
  that won't open (sealed with another key) stops the engine's start, as its other sealed files do, with an error
  that names `prefs.json`: failing closed keeps a saved pause from being lost to a default.
- **Not held:** a site Test, the definition editor's Test and the look-search model download. Each is a click the
  owner makes and watches finish, and none is background work.
- **One call for every caller:** `MezzotintApp::set_pause_everything(on, cx)` saves it and gives it to the running
  engine (`Downloads::set_paused_all`); the sidebar's switch, the palette's `app.pause_everything`, the tray and the
  panic key (milestone 19) all use it.

### The tray and menu-bar icon

- **A pure menu over counts and flags** (`tray.rs`): `TrayState` holds booleans and two counts, so no gallery title,
  address, site or file name can reach the panel. Rows: **Open Mezzotint**, a greyed status line ("Downloading 3 ·
  5 waiting", "2 waiting", "Nothing downloading", "Paused"), **Pause everything** (a check: the menu shows the
  state, so the label stays), **Quick-hide** (with the window open), **Lock** (an open encrypted library), **Quit**.
  Under quick-hide's cover only Open, Lock and Quit; with no library open, locked or not, only Open and Quit, so
  Pause everything (it needs a library) and every count are gone. The title and tooltip are `privacy::TITLE`.
- **Two small backends, each on its own platform:** Linux, `ksni` (a `StatusNotifierItem` and its
  `com.canonical.dbusmenu` menu over the session bus, pure Rust on `zbus`: no GTK, no libappindicator). The ksni
  handle lives on a thread of its own (`mezzotint-tray`), which makes the item and then shows the newest state it is
  sent: the window sends without waiting, so a panel that is slow or hung never holds up a frame (quick-hide's cover
  paints whatever the bus does). macOS, `tray-icon` with default features off (an `NSStatusItem` and its menu through `muda`,
  made and changed on the main thread). Both only send a `tray::Command` down a channel; `app::follow_tray` applies
  it, window or not. A click on the Linux icon is Open; on macOS a click opens the menu.
- **Commands:** Open brings the window to the front, opening it when it was closed (it is the owner's own click; a
  cover that is up stays up, and nothing else raises the window); Pause everything is `set_pause_everything`;
  Quick-hide only ever raises the cover, and only over an open window (the tray can't show the library); Lock is
  auto-lock's `lock`; Quit is the app's own Quit action.
- **When it updates:** once a second from the Downloads badge's numbers (the same snapshot), and at once when the
  cover goes up or down, the library locks, or the pause changes, so no count lingers under the cover. A state whose
  menu and icon are unchanged (new counts under the cover) sends nothing. With the window closed the counts come
  from the engine's own snapshot.
- **Icons:** the panel gets the icon name `mezzotint-tray-symbolic` (or `mezzotint-tray-plain-symbolic`, the plain
  dot in a ring when Plain tray icon is on), which `--install-desktop` writes into hicolor's symbolic apps so the
  panel recolours it, and a pixmap in mid grey for a panel without the installed icon (black would vanish on a dark
  panel). macOS draws the 44 px glyph as a template image.
- **No tray, nothing shown:** a tray is there while a panel's `StatusNotifierWatcher` has the item (`Tray::shown`,
  from ksni's watcher online and offline calls). The item is made ready even with no watcher on the bus, and
  registers when one comes, so a Mezzotint started at login before the panel still gets its icon. Stock GNOME
  without the AppIndicator extension, or a bare X session, has none; then closing the window quits, as before.
- **New dependencies** (`cargo tree -e normal --target all`: 2566 lines before, 2605 after): `ksni` 0.3.8
  (Unlicense, allowed in `deny.toml` for `ksni` alone; the FSF lists the Unlicense as GPL-compatible) with
  `task-local` 0.1.1 (MIT or Apache-2.0), on Linux; `tray-icon` 0.27.0 (MIT or Apache-2.0) with `muda` 0.22.0
  (Apache-2.0 or MIT), `dpi` 0.1.2 (Apache-2.0 and MIT), `keyboard-types` 0.8.3 (MIT or Apache-2.0) and
  `crossbeam-channel` 0.5.17 (MIT or Apache-2.0), on macOS. `zbus` 5 was in the tree already through GPUI.
  Neither tray crate is built on the other platform.

### Running in the background

- **Closing really closes the window.** GPUI can't hide a window on Linux, so the window goes and the app's state
  lives on in the root entity `main` keeps (`MainApp`, with `QuitMode::Explicit`). `MezzotintApp::new` needs no
  window; `attach` gives it one (its observers, its appearance, the key field on the first frame that needs it) and
  `detach` lets go of what the window drew.
- **When closing keeps it running:** `background::keep_running(tray, setting, library_open)`: a panel shows the tray,
  **Keep running in the tray when the window closes** is on (the default), and a library is open. Otherwise closing
  quits, as before: with no tray there would be no way back but a new launch, and with no library (Key needed,
  locked, a conversion) there is nothing to run.
- **What a closed window lets go of:** the grids, the viewer, their thumbnail caches and atlas images, the
  Downloads, Trash, Statistics and Duplicates screens, Settings, Help's and the cheat-sheet's search, the palette,
  menus and dialogs, and the key field. Kept: the open library, the engine, its subscriptions, the look indexer,
  an import or export under way (they need no window), and auto-lock's idle timer. Arrivals waiting in the panel go
  back to the inbox. The window comes back on the screen it closed on, rebuilt; on Galleries in place of the viewer
  or the definition editor (whose unsaved text went with the window).
- **Auto-lock without a window:** the idle timer isn't tied to the window, and with it closed nothing is typed, so
  the idle minutes run out and the library locks; lock at sleep and the tray's Lock work too. A lock is the same
  full close as always (the engine goes, so background downloads stop at a lock); whatever a closed window kept is
  let go by it. After it only a typed key or the presence-checked item opens the library.
- **Coming back:** the tray's Open, a later `mezzotint` launch, any socket message and macOS's Dock click open the
  window around the same state (`app::show_window`). A message with addresses opens it on the arrivals panel, where
  nothing starts without a click. Under quick-hide's cover a message opens nothing (as it brings nothing forward
  with the window open); the tray's Open does.
- **`--background`** (what start at login runs): with a tray, no window; a library that opens without asking
  (plain, or its key from the environment, `.env` or the keychain by startup's rules) opens and its engine starts,
  one that needs a typed key waits for Open. If no panel shows the tray within `PANEL_WAIT` (10 s: at login the
  panel may come up after Mezzotint) the window opens, since there would be no way to it. Beside a running
  Mezzotint it exits quietly: it asks the socket by connecting without a message (`instance::running`), so the
  running window doesn't come forward.
- **`desktop.json`:** `<config>/mezzotint/desktop.json`, beside the remembered `data-dir` file, per user and plain,
  because the tray shows before any library opens. It holds `keepRunning` and `plainTrayIcon` and nothing else: no
  library's name, path, count or anything it contains (the remembered-folder file already says which folder was
  used last; this file adds nothing about it). Read field by field; a bad file or field is its default; written
  atomically.
- **Start at login,** off by default, Settings › Desktop: Linux writes `$XDG_CONFIG_HOME/autostart/mezzotint.desktop`
  (else `~/.config/autostart/`) with `Exec=<program> --background` and `X-Mezzotint-Installed=true`; macOS writes
  `~/Library/LaunchAgents/app.mezzotint.login.plist` (`RunAtLoad`, `ProgramArguments` [program, `--background`],
  a `MezzotintInstalled` key). No login-item API that needs a signed app. Written atomically, the same bytes again
  when on, removed when off, and a file at that path without our mark is never changed or removed (turning it on
  is refused and says why). `--uninstall-desktop` removes it too, when ours.
- **Settings › Desktop** shows Keep running and Plain tray icon only where a panel shows the tray, and Start at login
  only on Linux and macOS.

### Download progress on the Dock

- **One percentage, nothing else** (`dock.rs`): pictures done (saved, duplicate, similar, filtered or failed) over
  the pictures known, summed across running and waiting jobs. No name, count or site reaches the icon. It is cleared
  (no progress) when nothing runs or no job knows its pictures yet, while everything is paused, while the library is
  locked and under quick-hide's cover; the app feeds it from the same once-a-second tick as the tray, which runs
  whether or not there is a tray (a Mac whose status item couldn't be made, a Linux session with no tray host), and
  at once when the cover, a lock or the pause changes. Only quit clears it with `clear`, which waits up to 500 ms for
  the signal to go; everything else sends a plain clear that never waits.
- **Throttled:** `Throttle` sends only a changed whole percent, and no more than once a second; clearing is never
  held back, and the next offer catches up with a held one. Quit clears it and waits briefly for the signal to go.
- **Linux:** the `com.canonical.Unity.LauncherEntry` `Update` signal for `application://mezzotint.desktop`, carrying
  `progress` and `progress-visible` only, emitted from a thread of its own (a slow session bus never holds a frame)
  with `zbus` already in the tree. KDE Plasma, Dash to Dock and Plank read it; stock GNOME ignores it and then nothing
  shows (Help says so). **macOS:** the Dock badge "42%" through `NSDockTile::setBadgeLabel` (`objc2-app-kit` features
  `NSApplication`, `NSDockTile`, `NSResponder`, already in the lock through GPUI), main thread only; compiled and
  checked by hand on a Mac, not on Linux CI.

## Consequences

- A paused engine still counts its queue: the Downloads badge keeps counting, `wait_idle` doesn't return while
  something is held, and a headless run must check `paused_all` before it waits.
- Pause everything and the download hours share one wait, so a later hold (a metered connection, say) is one more
  line in `Net::hold`.
- With the window closed downloads go on unseen. A lock still stops them, and nothing new starts without a click
  (arrivals wait for one); the tray's counts and Pause everything are how to see and stop them.
