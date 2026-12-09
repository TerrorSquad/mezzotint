# 0028. Fresh eyes: Start over, guided tours, the Linux menu, Zed themes and field borders

- Date: 2026-12-19
- Status: Proposed (Accepted when M31 merges); amended 2026-12-22 (below): Start over without the key on Key needed

## Amended 2026-12-22

The owner's report: on **Key needed**, "if a key is lost, it's not possible to delete the library from this screen nor
start a new one". Switch library… was handled only with a library open, and Start over needs an open, unlocked
library and its key. A lost key left a dead end. Decision 1 is extended, not replaced:

- **Open another folder…** on Key needed (the same folder picker as Switch library…), and `library.switch` handled
  with no library open (the palette, the macOS menu bar), except after a lock, during a conversion or while Start
  over's steps run. The ☰ menu stays where it is drawn, the sidebar's foot, so it isn't on Key needed.
- **Lost the key?** on Key needed: a disclosure saying in plain words that the encryption has no way back in, where
  the key might still be (the keychain on another computer, a backup's `.env`, a password manager, where it was
  copied when the library was encrypted), and when this library's own keychain entry exists, that it didn't open it.
- **Delete this library…** under it: Start over with the key lost, core's `start_over::plan_key_lost` and the same
  `carry_out` (one remover). Its options are `KEY_LOST`: the galleries and the key's places, so `<data>/stillroom/`
  goes but for the owner's site definitions in `sites/` (plain files of their own work, readable without a key, kept
  as Start over keeps them; there is no key to keep `passphrase.json` or `library-id.json` for);
  this library's keychain entries by the id in the plain `library-id.json` and the presence-checked item. A gallery is
  told without reading it: its `gallery.json` (a file, not a link) starts with `STILLRM1`, or, plain, parses as an
  object; everything else in the galleries folder is listed and left. A sealed `settings.json` refuses it (where the
  galleries are can't be known). Every refusal and safety of decision 1 holds: a link anywhere refuses it whole, a
  conversion or another process's lock refuses it, the cover, the panic key and a lock close the dialog with nothing
  removed, the cut and `finish_interrupted` are the same, and the crawler and monkey never confirm it. It ends on the
  first-start screen.
- **Why it is safe to offer.** Without the key nothing can be read, so deleting reveals nothing. The risk is deleting a
  library whose key would turn up later; hence the typed `delete everything`, the "where it might be" text before the
  button, and **never after a lock**: a library locked a moment ago, or whose key is in the keychain or a `.env` that
  a lock stops Stillroom reading, must not look lost. It is offered only when Key needed shows because nothing opened
  the library at start (a wrong key typed in this session is exactly the lost-key case; the phrase guards it).

The original text below is kept as it was written.

## Context

M31 walks the whole app as a newcomer before M28 builds the first impression on it. Most of its work is fixes
found by that walk; five parts shape the code and need settling first. The largest is **Start over**: the owner
asked for a way to "purge every file Stillroom created", which makes it a third deletion beside ADR 0013's 30-day
purge and ADR 0016's conversion, and the only one that removes Stillroom's own folder, keychain entries and per-user
files. The others are guided tours on Show me's ring, the macOS menu bar's commands on Linux, importing Zed theme
files, and text-field borders at WCAG's 3:1. Plan: `drafting-table/stillroom/plans/2026-12-19-m31-fresh-eyes.md` (decisions 2, 3, 5, 7
and 8); its owner answers (provisional, the plan's defaults) are recorded there.

## Decision

### 1. Start over: the third deletion

- **What it is:** Stillroom forgets this library and itself. Everything it made goes; the owner's pictures stay
  unless they also ask for those; the window returns to Choose folder as on a first start, with this folder
  suggested.
- **Removed (only what Stillroom made, each named in the dialog with its size):**
  - `<data>/stillroom/` whole (the index, `prefs.json`, `jobs/`, `partial/`, `cookies.json`, `favourites/`,
    `subscriptions.json`, `archive/`, `searches.json`, `not-same.json`, `site-health.json`, `library-id.json`,
    `places.json`, `labels.json`, `tag-groups.json`, `seen.json`, `smart-folders.json`, `plugins.json`, `plugins/`,
    `rules.json`, `themes.json`, `views.json`, `models/`, `passphrase.json`, the `lock`), except what is kept below.
  - From the thumbnails folder, only files shaped as Stillroom's thumbnails, then the folder if it is then empty. A
    custom `THUMBS_DIR` may be shared: anything else there is listed and left (the conversion's rule), and there only
    the folders named after this library's galleries (in `images/` or its Trash) are Stillroom's (review 2026-12-02:
    another program's `.webp` pictures in a shared folder would have gone).
  - This library's keychain entries (`stillroom://library-key/<id>` and `…-next/<id>`) and, on macOS, the
    presence-checked item, when the key is forgotten (below). Never the old shared `stillroom://library-key` or
    another library's entry (ADR 0016: nothing done for one library touches another's).
  - In Stillroom's config folder: the remembered `data-dir` file only when it names this library, `desktop.json`,
    and the start-at-login file only when it carries our mark (`X-Stillroom-Installed=true`, `StillroomInstalled`);
    the config folder itself only when it is then empty.
- **Kept, and the dialog says so:** the galleries folder and everything in it (pictures, `gallery.json`, the
  organising files, `.deleted` pictures, `images/.trash/`); `collections.json` and `key-check` (they belong to the
  galleries: an encrypted gallery without its `key-check` can't be told from a damaged one); `settings.json`,
  `profiles.json`, `sessions/` and `cookies.txt` (Stillroom reads them, never makes them); the `.env` and the
  environment variables a key came from; backups wherever they were made; the installed program and its menu entry;
  the owner's site definitions in `<data>/stillroom/sites/` unless **Also remove my site definitions** is ticked
  (the owner's own work, often hand-written).
- **Also remove the galleries** is a second tick, off by default, worded "Delete every picture in this library",
  with a red **Delete everything** button. It removes gallery-shaped folders only (a folder whose `gallery.json`
  parses), `images/.trash/`, `images/.staging/`, `collections.json` and `key-check`; anything else in the galleries
  folder is listed and left, and the folder goes only when it is then empty. A custom `IMAGES_DIR` is treated the
  same way. Shape matching is the purge's own rule, so a stray file of the owner's is never taken.
- **The program and its menu entry stay.** `--uninstall-desktop` or the package manager removes those, and the
  dialog says so in one line. Starting over is about data; removing the way to launch Stillroom (on a Mac possibly
  the running `.app`) surprises, and AppImage, Flatpak and AUR installs aren't Stillroom's to remove.
- **Confirmation:** the dialog lists what goes, what stays and what is refused, says "This can't be undone. Back up
  first?" with a **Back up…** button (Settings › Backup), and enables its button only once the owner types
  `start over` (or `delete everything` with the second tick). `app.start_over` ("Start over…") opens the dialog and
  never acts alone. A typed phrase is the usual guard for an action with no undo.
- **Where it lives:** the end of Settings › About and the palette, only with a library open and unlocked; never on
  Locked, Key needed or Converting. **No CLI command:** the keychain steps are the window's, a destructive command
  in a script is easy to run by accident, and the CLI never runs beside a running Stillroom anyway.
- **Encrypted libraries:**
  - The dialog asks for the passphrase or the key before its button enables (the reveal's prompt). Someone who
    walks up to an unlocked window shouldn't be able to destroy without the secret.
  - With the galleries kept, they stay sealed under the key, so the key's places stay by default: the keychain
    entries, `passphrase.json` and `library-id.json` (the entries are named by its id) are moved into a fresh
    `<data>/stillroom/`, and the next open still unlocks as before. **Forget the key too** is a third tick, off by
    default; ticking it needs the key text itself typed (not the passphrase), because afterwards only the key opens
    those galleries. Start over must never be the way someone loses their pictures to a forgotten key.
  - With the galleries removed, everything goes, the key's places included.
  - **No "encrypt at creation".** Choose folder's **Start a new library** makes a plain library; the `privacy` tour
    and the welcome point to Settings › Security's Encrypt, which converts an empty library in a moment and already
    has its key-places dialog and tests.
- **Order (no journal; one rename is the cut):**
  1. Refused, with the reason, while a conversion journal exists, while another process holds the library's `lock`
     (the CLI), while covered, or while a plugin call runs (`retire_plugins` first otherwise).
  2. The library closes as a lock closes it: engine shutdown, plugins stopped, index closed; the key is zeroized once
     the keychain steps have what they need.
  3. Outside the data folder first: the keychain entries (when chosen), `desktop.json`, start at login. Each step is
     idempotent.
  4. `<data>/stillroom/` is renamed to `<data>/.stillroom-start-over-<ms>/` in one atomic rename; what stays (`sites/`,
     and with the key kept `passphrase.json` and `library-id.json`) is renamed into a new `<data>/stillroom/`; then
     the renamed tree is removed file by file.
  5. Thumbnails by shape; then the galleries, when chosen.
  6. The remembered `data-dir` last; the window shows Choose folder.
  Before step 4's rename nothing in the data folder has changed. A crash after it leaves a
  `.stillroom-start-over-<ms>` folder, which `start_over::finish_interrupted` (called by `OpenLibrary::open`,
  `Library::locate` and the next Start over) removes: folders of exactly that shape only. One rename makes the cut
  atomic, as the purge's `.trash/.purging-<entry>` does; a journal inside the folder being removed would go with it.
- **Never through a link, never outside the folders it names:** `plan` walks with `symlink_metadata`; a symlink
  anywhere it would remove refuses the whole Start over up front, listed ("Stillroom won't remove through a link:
  remove these yourself"), and nothing is removed.
- **Through `fsio`:** removals are `fsio::remove_file` (never follows a link) and `fsio::remove_dir` (an empty
  folder only) under a new `Op::Remove`, so `test-hooks`' `Faults` reach them; a fault leaves a state a rerun
  finishes, with nothing outside the plan removed.
- **Under the cover, a lock and the panic key:** the dialog is never drawn under the cover; the cover, the panic key
  and a lock close it unfinished, nothing removed and the typed phrase cleared. Once step 2 has started, the cover
  waits for the steps to finish (seconds) and then goes up over Choose folder.

### 2. Guided tours

- **A tour is data:** `tours.rs` holds `TOURS`, each `Tour { id, title, steps }`, each step `{ place, anchor, title,
  body, only }`, the body Markdown with `{key:…}` like Help, `only` a system a step is limited to. Navigation and the
  ring are Show me's (`app.show(place, id)`): one highlight mechanism, not two.
- **The look:** a scrim (the theme's `overlay`) over the window except the ring's box, the ring as Show me draws it,
  and a card beside it (title, body, "2 of 6", **Back**, **Next** / **Done**, **Skip tour**), on the side with room
  and inside the window at 1024 px with Larger text. No animation. The scrim takes clicks, so a tour can't change
  the library.
- **Keys:** Right and Enter next, Left back, Esc ends; Tab stays in the card; focus returns where it was. A step
  whose anchor isn't drawn says Show me's "not on screen" and Next still works.
- **Ending** (Done, Skip, Esc, the cover, a lock, the panic key, a narrowing view, closing the window) returns to the
  place the tour began: a tour is a look around, not navigation, and the crawler's "Esc brings back the `Place`"
  holds for it.
- **Never under the cover, a lock or a conversion:** the cover ends a tour in its own update, and tours start only
  with a library open. Memory only: nothing about tours is saved; the welcome's `welcomed` flag already decides
  whether to offer one.
- **Four tours of at most 7 steps:** `first-look` (M28's first-run tour), `download`, `privacy`, `organise`. Started
  from the welcome's **Take the tour**, Help's **Tours** group and **Take the tour** beside a topic's **Show me**,
  and the palette (`app.tours`, "Take a tour…"); `help.start_tour { id }` needs an id, so it is in
  `palette::NOT_LISTED`.

### 3. Menus on Linux

- **A ☰ button, "Menu" (`app.menu`, F10), first in the sidebar's footer, on every system but macOS,** opening a
  `PopupMenu` with one submenu per `actions::MENU_BAR` entry built from `actions::menu`'s rows: the same labels, keys,
  separators, greyed when unavailable, checkmarks from `menus_checked`. The menu is made from `MENU_BAR` only, so
  both systems offer the same commands and a new command reaches both by one row. On macOS the button isn't drawn
  and `app.menu` has no handler. F10 is GNOME's and KDE's key for the primary menu; the footer is already the
  app-level row, so nothing else moves.
- **gpui-kit's `AppMenuBar` is not used:** a row of height on every screen, not GNOME's pattern, and its items would
  bypass `qa::note`.
- Tests run it on a Mac through `QaKnobs::menu_button`.

### 4. Zed themes

- **Settings › Appearance imports Zed theme families beside gpui-kit's files:** `themes::read_file` sniffs the shape
  (a top-level `themes` array of entries with `appearance` and `style`) and `themes::from_zed` maps it onto
  gpui-kit's schema by a fixed table (`mode` from `appearance`; background, surfaces, borders, text, elements, panels,
  scrollbar, status colours, link), at most one theme per mode. The result goes through the same `check`, so ADR
  0021 holds: colours, fonts and names only, refused whole when a colour is bad. Zed's `players`, `syntax`, editor
  and terminal keys are counted as unused, never kept.
- **`#rrggbbaa` is read;** a translucent colour is composited over the theme's background before any contrast lift,
  since gpui-kit draws its tokens on that background.
- **No Zed themes are bundled** (each would need its licence recorded, ADR 0027's asset audit). Export stays
  gpui-kit's schema, the format Stillroom's own import reads whole.

### 5. Field borders at 3:1

- **`input.border` holds 3:1 against every surface a field or outline button sits on, in both themes** (WCAG 1.4.11:
  a field's edge identifies the control); new `CONTRAST_PAIRS` against `background`, `secondary.background`,
  `popover.background` and `muted.background`. The plain `border` token (dividers, list edges) stays faint: it
  carries no meaning.
- **An imported theme's `input.border` under 3:1 is lifted toward the foreground in `look::apply`** until it holds,
  as the accent is (ADR 0021), never refused.

## Consequences

- Stillroom has three deletions, each by shape, never through a link and through `fsio`: the purge, a conversion
  and Start over. Start over is the only one that touches `<data>/stillroom/` as a whole, the keychain or the config
  folder, and the only one that can take galleries, only on a second tick and a second phrase.
- A crash during Start over leaves either an untouched library or a `.stillroom-start-over-<ms>` folder the next
  open finishes; there is no half-started state to resume.
- An encrypted library started over with its galleries kept still opens with its key or passphrase; forgetting the
  key is a deliberate act that needs the key typed.
- Start over has no undo; the dialog points at a backup first, and the crawler and monkey never confirm it.
- Linux gets every menu-bar command; a command added to `MENU_BAR` appears on both systems.
- A tour can't change the library or survive the cover; tours add nothing to disk.
- More theme files import, under the same checker; imported themes may have their field borders lifted.

## Alternatives

- **A journal for Start over:** refused; it would live in the folder being removed. One rename does the job.
- **Removing the desktop entry and icons too:** refused (decision 3.5); `--uninstall-desktop` does that.
- **Forgetting the key whenever the galleries stay:** refused; it would lock the owner out of their own pictures.
- **A CLI `start-over`:** refused (above).
- **Encrypt at creation:** deferred; the Encrypt flow already handles an empty library.
- **gpui-kit's `AppMenuBar`, or the ☰ menu on macOS too:** refused (above); macOS has its menu bar.
- **A second highlight for tours, or saving which tours were seen:** refused; Show me's ring and the `welcomed` flag
  suffice.
- **Bundling Zed themes (One, Gruvbox, Ayu):** refused for now (licences, size).
- **Refusing a theme whose field border is too faint:** refused; lifting is invisible where it isn't needed.
