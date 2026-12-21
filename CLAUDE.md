# CLAUDE.md

Guidance for Claude Code working in Mezzotint: a standalone native desktop app (Rust, GPUI) for browsing, viewing
and downloading image galleries, with an optionally encrypted library on disk. Mezzotint owns its library format
(ADR 0010, "The library format" below): from the release after 2026-12-10 on (ADR 0034 broke compatibility once, on
purpose, with no migration), a change that would stop an existing library opening needs a migration and a test that
opens the old shape.

## Commands

- `mise run check`: `cargo fmt --check`, `taplo fmt --check` (`.taplo.toml`), `typos` (`_typos.toml`), clippy (`-D warnings`), cargo-machete, cargo-deny, nextest (all tests). Run before every commit;
  when green it stamps the worktree's tree hash in `target/.check-stamp` (`tools/tree-hash.sh`), and a later
  `check` on the same tree runs the lints but skips the tests (`tools/check-tests.sh`); `mise run check -- --force`
  reruns them.
- `mise run quick` (`tools/quick.sh`): fmt + clippy of the crates changed since HEAD and nextest of them and every crate depending on them (`rdeps`), or `mise run quick -- -p mezzotint-core`. For iterating; it leaves out the slow set (below).
- Integration tests are one binary per crate, `tests/it.rs` (`autotests = false`, `[[test]]` rows in the crate's
  `Cargo.toml`): each `tests/*.rs` used to link the whole graph (GPUI, wasmtime, SQLCipher, tract) on its own, so a
  one-line change relinked dozens of huge binaries. A new test file is a `mod` in `tests/it.rs`, reaching the shared
  helpers as `crate::common` / `crate::families_common`, never a new binary; its insta snapshots are named
  `it__<module>__<name>`. Own binaries on purpose: `smoke` and `bench` (app; run by name), `families_real_pace` (the
  pace scale is process-wide), `query_bench` (core; run by name) and `dhash_memory` (sites; a counting global
  allocator). nextest kills a test hung past 5 minutes and starts the slowest ones first (`.config/nextest.toml`).
- Hooks: pre-commit runs `cargo fmt` only. Pre-push uploads the branch's Git LFS objects (the approved screenshots;
  `tools/lfs-push.sh`: forge's hook stands in for git-lfs's own, and git-lfs is pinned in `mise.toml`) and
  (`tools/pre-push.sh`) skips the tests when HEAD's tree is the one
  `check` stamped; otherwise it runs nextest with the `prepush` profile (`.config/nextest.toml`), which leaves out the
  slow set (> 20 s alone: `strip_memory_bounded`, `download_e2e::*`, the reachability walks
  `qa::reach::nothing_buried_*` at 4-6 minutes each alone, killed at 20; `check` and CI run it).
- Long loops are one test per case so nextest runs them side by side: `convert::crash_matrix_<owner>::<kind>_<crash>`
  (app; `crash_matrix_is_whole` holds the list), `convert::{resume_at_every_step_encrypt,resume_at_every_step_rotate,
  old_removed_only_after_commit}::steps_<n>` (core, every 8th step each). Test-hooks seams keep them cheap: a
  passphrase set in tests may wrap at 64 KiB (`passphrase::CHEAP_NEW_WRAPS`; `new_wraps_use_the_real_cost` holds
  the real 64 MiB, t 3, p 4) and import's cap may be lowered (`import::TEST_MAX_FILES`; `import_cap_is_100k`);
  `pace_knob_test_only` proves a shipped build has neither.
- sccache (`mise.toml`: `RUSTC_WRAPPER`) caches compiled dependencies across build folders, so a worktree or a
  `cargo clean` doesn't recompile GPUI; `sccache --show-stats` shows its hits. Parallel agents: one worktree and one
  build folder each (a shared `CARGO_TARGET_DIR` mixes their builds), at most three at once, `cargo check` and the
  affected tests while iterating.
- Faster links (optional, machine-local): add `-C link-arg=-fuse-ld=mold` to `RUSTFLAGS` in the gitignored `mise.local.toml`
  (needs mold installed; CI and dist don't read it). Gain is small (line-tables-only debug info keeps links short).
  Stale `target/` grows huge after renames: `cargo clean` now and then (148 GB -> 12 GB on 2026-11-29).
- QA tools (`mise run monkey`, `walk`, `fuzz`, the usage diary): "QA (M32)" below.
- `mise run test`: nextest only. `mise run dev`: `mezzotint-cli` (`ls`, `show`, `search`, `tags`, `tag`, `export`,
  `download`, `--json`, `--key-stdin`: `docs/cli.md`). `mise run app`: the window (release build).
- Per task (an agent working one task of a milestone): fmt, clippy, typos, taplo, the task's own tests and the
  modules it touches (`cargo nextest run -p <crate> --test it -E 'test(/module::/)'`), plus the app's `site::`
  (`--lib`), `help::` and `qa::copy::` when the guide or labels change. Not per task: `mise run quick` / the full app suite, the QA suite (crawl, monkey,
  model, reach, budgets, a11y) and `tools/smoke/linux.sh` (screens, walks): those run once, at the very end of the
  milestone, by the lead: `mise run check -- --force`, then the screens, then the fixes. A task's report lists the
  screens it expects to change. Agents run one at a time in the main checkout on the milestone branch (no worktrees)
  unless the owner asks for parallel work. Fix rounds carry Critical/Important findings and anything touching
  security or data loss; Minor ones go to the final review.
- `mise run smoke` (`tools/smoke/xvfb.sh`; on a Mac, in `tools/smoke/linux.sh smoke`'s container): the real release window under Xvfb with lavapipe, `x-*.png` (galleries, a
  gallery, the sidebar folded (`x-folded.png`), its Make collages dialog (`x-collage.png`), the viewer and its next arrow (`x-arrows.png`), its spread and strip (`x-spread.png`, `x-strip.png`), quick-hide, then a slideshow playing and
  covered and a Ken Burns one moving (`x-kenburns.png`), two tiles picked, set aside and in the Trash,
  the palette, a colour search (`x-colour.png`) and the Duplicates screen (`x-duplicates.png`), then a download from the fake site on the Downloads screen, watched from its row: `x-watching.png`,
  then a Piwigo album through its family, `x-family-done.png`, and the Sites Test of it, `x-sites-test.png`, then
  `?` on Galleries, `x-keys.png`, then Settings at Security, `x-security.png`, and the Import screen,
  `x-import.png`, then a search opening the filter bar, `x-filter.png`, saved to the sidebar as a smart folder, `x-saved.png`, a
  picture rated and a smart folder made, `x-smart.png`, Library overview, `x-overview.png`, then a gallery
  hidden from its menu and revealed, `x-hid.png` and `x-revealed.png`, Safe mode, `x-safe.png`, and the panic key,
  `x-panic.png`, only the cover, then Downloads paused by it, `x-paused.png`, resumed from the palette, and Settings at
  Desktop, `x-desktop.png`, and About, `x-about.png`, Start over's dialog cancelled, `x-start-over.png`, and a
  tour's first card, `x-tour.png`, then a block of text pasted into the Downloads box landing in the arrivals panel,
  `x-paste.png`, and the definition editor Testing an album definition on the fake site, `x-site-editor.png`, an
  imported theme chosen on Settings, `x-theme.png`, a gallery in Justified rows, `x-justified.png`, and the Toolbars,
  Sidebar and Start screen sections, `x-customise.png`, then the Rules screen, `x-rules.png`, and an installed
  plugin's host grant on Plugins, `x-plugin-hosts.png`; it needs `xclip`) in
  `target/smoke/`, in the Light theme, then the window again in Dark (`x-*-dark.png`):
  about two minutes. `SMOKE_LOCK=1 mise run smoke` adds a keyed library opened by its passphrase on Key needed
  (`x-passphrase.png`), then locking itself after 5 real idle minutes (`x-locked.png`) and opened with the typed key
  (`x-unlocked.png`); run it before a release (no hook shortens the
  lock in the release build). Its clicks are coordinates in a 1280x800 window
  (sidebar 203 px, toolbar 48 px): move them when the layout moves. `tests/smoke.rs` (in the suite) renders every
  screen offscreen there too, each twice (`<name>.png` light, `<name>-dark.png`), and fails when one differs from its
  approved copy in `tests/screens/<os>/` (a `<name>.diff.png` beside it, changes in red). It compares only where
  `CI` is set (GitHub and the `mise run screens` container: lavapipe, DejaVu Sans); run natively, a desktop's own GPU
  and fonts draw other pixels, so the screens are drawn and checked but not compared. A shot is taken only once settled (at least 8
  frames, then until a frame starts no thumbnail load, capped at 200), with `thumbs::QaKnobs` set: 2 loaders, and a grid
  shows its thumbnails together, so GPUI's unpadded atlas packs them in grid order whatever the cores
  (`shots_are_stable`). On a Mac, where it can't
  run, `mise run screens` runs it in a Linux container; `mise run screens -- update` approves the new look: review the
  PNGs in the diff.
  `docs/screenshots/` and `site/img/` come from `mise run shots` (`tools/shots.sh`; on a Mac `tools/smoke/linux.sh
  shots`): the same window on the demo
  library (`tools/demo-library.sh`, public-domain Met artworks listed in `tools/demo-library/manifest.json`), light
  and dark, 1x and @2x; its clicks are coordinates in a 1280x875 window. Look at every shot after a run.
  The budgets (M29, plan `drafting-table/mezzotint/plans/2026-12-21-m29-lean-and-fast.md`): `mise run bench` (`tools/bench.sh`) runs the
  50k benches in release on a synthetic library (`examples/bench_library`, made once in `~/.cache/mezzotint-bench`;
  `MEZZOTINT_BENCH_DATA` names another), each asserting its budget: frames (median < 16 ms, worst < 50 ms), start-up
  (`bench_start`: warm < 0.5 s, cold < 3 s, 400 MB), memory (1.2 GB after scrolling, `bench_play_rss` flat), and
  actions on a copy of it (`library_copy`, timed by `until`: the UI thread never held 50 ms, then the result drawn):
  set aside all of Starred < 2 s, More like this < 1.5 s (0.5 s with vectors; the first, hashing every picture,
  shows **Searching…**), Surprise me < 1 s. Nothing else may build meanwhile. `mise run size` (`tools/size.sh`): the dist build (fat LTO, one codegen unit, stripped;
  panics still unwind) at most 115 MB. Both run in CI on demand (`perf.yml`).
- One program ships: started as `mezzotint-cli` (a symlink in the Mac bundle and the AppImage,
  `packaging/linux/mezzotint-cli` in dist's archive), `mezzotint` is the command line (`mezzotint_core::cli`) and
  opens nothing (it returns before the window, its plugin ports and rules: still no plugin runs from the CLI); core's own `mezzotint-cli` binary stays for development and its tests (`the_program_is_the_command_line_by_that_name`).
- `mise run install-smoke` (`tools/smoke/install.sh`): `--install-desktop` in a temporary HOME and XDG folders under
  Xvfb, the installed program's window, a `mezzotint://` link through `xdg-open` and the desktop entry (one window, one
  ticked row, no request: `install_smoke_arrival_confirms`), Download, then `--uninstall-desktop`; `x-arrivals.png`,
  `x-arrived-done.png`. CI (started by hand before a release, `workflow_dispatch`) runs it on Linux; on macOS it checks the `--install-app` bundle (`plutil`, `codesign`,
  the scheme), and the Apple Event path is checked by hand on a Mac.
- Libraries on disk in the current format: `crates/mezzotint-core/tests/fixtures/` holds a small library (plain and keyed, with
  each file's time in `library-*.mtimes`), sealed files and a key-check; tests open them through
  `common::fixture_library` / `common::fixture`. The sealed ones (the keyed library from the plain one, `key-check-k1`,
  `sealed-*.bin` and fuzz's `sealed_open` seeds) are written by core's ignored `fixtures_write::write_sealed_fixtures`
  (`cargo nextest run -p mezzotint-core --test it --run-ignored only -E 'test(write_sealed_fixtures)'`): run it after
  a format identifier changes, and review the snapshots. Fixed outputs are insta snapshots in `tests/snapshots/`
  (`INSTA_UPDATE=always` rewrites them; review the diff). The bookmarklet tests run its script with `node`
  (skipped without it, required on CI).

## Layout

- `crates/mezzotint-core`: headless library (keys, sealed files, galleries, pictures, stars, thumbnails, index) and the
  `mezzotint-cli` binary. No GUI dependency.
- Search (M14): `crates/mezzotint-core/src/query.rs` (the `Query`: parser, canonical text, `FIELDS`; pure),
  `query_sql.rs` (a `Query` compiled to a `WHERE` with bound parameters; `galleries_matching` / `pictures_matching`);
  `crates/mezzotint-app/src/filter_bar.rs` (the filter bar's
  chips and Save's name field: Save makes a smart folder at the search's place). Rules:
  - One evaluator: grids filter only through `galleries_matching` / `pictures_matching` (an oracle lives in tests
    only). The query's text is the one source of truth: the filter bar edits it through `Query::set` and writes
    `to_string()` back into the box; smart folders store the text.
  - Every value from a query is a bound parameter: SQL text comes only from fixed fragments per term kind
    (`sql_has_no_user_text`). At most `MAX_QUERY` characters and `MAX_CLAUSES` clauses.
  - The guide's syntax table (`docs/guide/searching.md`) lists every `query::FIELDS` row
    (`guide_lists_every_field`): a new field is a `FIELDS` row and a line there.
  - Queries run off the UI thread after `SEARCH_PAUSE`, newest generation wins (`listing::run_search`); smart
    folders are read only with a library open, never drawn under the cover.
  - A picture `Source` searches only when `Source::scope()` says where; a new source (a ranked list) falls to
    `None` there and in `save_place()`: no search box, no Filter, no Save.
- Toolbars are full at 1024 px with Larger text (`galleries_toolbar_fits_at_larger_text`,
  `long_title_keeps_toolbar_actions_on_screen`, `toolbar_fits_full` with the widest sidebar). Galleries keeps the
  search, Filter, Save, the sort and More fixed and Select by default (`customise::defaults(Galleries)`); a new or
  rarely used Galleries action goes in its More menu (the … button, `actions::GALLERIES_MORE`, a registry id per row),
  never as another fixed toolbar button, and a button the owner may choose is a `customise::candidates` row whose
  `max_buttons` is measured by `toolbar_fits_full`. A gallery's bar (`Place::Pictures`) has no room for choices
  (`max_buttons` 0): its sort stays 10 rem wide, View sits beside it, and Export… is `gallery.export` in its More
  menu. The sidebar is drawn no wider than leaves `MAIN_MIN_REM` (45.75 rem, measured) to the main area.
- `crates/mezzotint-core/src/download/`: the download engine. `Downloads` (`queue.rs`) owns a small tokio runtime and a
  sync API (`add`, `act`, `snapshot`, `wait_idle`, `shutdown`); the app never touches tokio. `settings.rs`/`pace.rs`
  (the engine's fixed settings, per-site pace, the night window: pure, clock and random passed in), `cookies.rs` (the jar),
  `net.rs` (the only file naming reqwest: lanes, robots, Retry-After, the private-network guard), `walk.rs` (the page
  walk), `fetch.rs` (one picture), `prepare.rs`/`store.rs`/`meta.rs` (what lands on disk), `similar.rs`
  (skipSimilar), `job.rs`/`merge.rs` (jobs), `log.rs` (the Log's steps: one `Step` per point, recorded through
  `Stop::log`, never a header, cookie, body or anything a plugin returns; a job's last 500 in its file, the session's
  last 5000 in memory, gone at lock, close and quit; `report` swaps every address for a placeholder). `archive.rs` (the download archive: digests of every picture address
  saved, sealed segment files in `<data>/mezzotint/archive/`, the one-time import from `gallery.json`, compaction),
  `watch.rs` (subscriptions: `<data>/mezzotint/subscriptions.json`, the pure scheduling maths, what a check does).
  `tests/download_e2e.rs` runs the whole engine on the fake site; `tests/watch_e2e.rs` the subscriptions.
- `crates/mezzotint-core/src/download/favourites/`: Find its galleries (a favourites folder or organizer), inside the
  same `Downloads` engine (`find`, `find_view`, `find_stop`, `folders`, `forget_folder`, `restore_folder`, and
  `folder_view`: a folder read before, from its file, labelled like `refresh_known`, no request; the engine keeps
  `KEEP` = 60 finished reads). `state.rs` (the per-folder file in `<data>/mezzotint/favourites/`, `FolderState`, and
  the view), `read.rs` (the walk and photo reads). `tests/find_e2e.rs` finds and downloads on the fake site, plain
  and keyed.
- The Find screen (M45, `Screen::Find`): app `find_session.rs` (`FindSession`, pure: the folders, rows, chips,
  ticks and this session's words) and `find_screen.rs` (the view, held by `DownloadsView` so its 500 ms polls, one
  per running read, carry on off screen; let go with the engine at lock and close). Rules: nothing requests by
  itself (opening the screen, a Read before folder, a filter or a word); **New** is `known == None` and `skipped ==
  None`; only a read started this session ticks, and a tick by hand never changes for a filter or a word; 20
  folders a press (`find_many::MAX_FOLDERS`), 60 a session (`find_session::MAX_SESSION`); a gallery in a hidden
  gallery reads "Hidden gallery" (no title, address or Copy) and counts as had; Download queues the ticked
  galleries, shown or not, and leaves running reads running; folder, gallery and Read before rows (and the folder's
  … menu) carry the address menu (`addresses::menu`, none on a hidden row); a Read before row's × (here or on
  Downloads) is `FindScreen::forget_row`, its Undo the app's toast (`FindEvent::Forgotten`).
- `crates/mezzotint-core/src/download/sites/`: site definitions (ADR 0011, docs/sites.md). `def.rs` (the TOML format,
  `deny_unknown_fields`, `validate`, the credential and same-site rules, `redact`), `jpath.rs` (the JSON path subset),
  `mod.rs` (the registry: built-ins, the owner's `<data>/mezzotint/sites/*.toml`;
  on/off in `prefs.json` `siteDefinitions`, a site's assigned or detected definition in `sites.<site>.definition`,
  each probed family's answer in `sites.<site>.families`;
  `resolve`), `walk.rs` (the one interpreter: list pages, `[post]`, `[listing]`, probes, the Test) and `builtin/*.toml`
  (the families, embedded). `docs/sites/examples/` holds the SFW examples; `tests/sites_docs.rs` loads them and checks
  the docs page against the format and the validator.
- `crates/mezzotint-fake-site`: test-only fake gallery site (hand-written HTTP/1.1), used by mezzotint-core and mezzotint-app tests; `--example serve` prints its address for the window smoke.
  `Site::fault(prefix, Fault, times)` (`faults.rs`) drops, stalls, trickles, resets mid-body, answers a 5xx with
  Retry-After or sends garbage for matching requests; core's `tests/faults.rs` runs the engine and the library under
  them and under `fsio`'s disk faults: a clear error, nothing lost, no half-written file.
  `start_as(host, Family)` answers as one family's software does for guests: WordPress, Lychee, Piwigo and a listing page in `galleries.rs` (`tests/families_galleries.rs`). Family tests run every request gap at a tenth (`net::PACE_PER_MILLE`, `tests/families_common`): it exists only with mezzotint-core's `test-pace` feature, which only dev-dependencies turn on (`pace_knob_test_only`); `tests/families_real_pace.rs`, its own binary since the scale is process-wide, keeps the real pace.
- `crates/mezzotint-app`: the `mezzotint` window (GPUI via `gpui-kit`, ADR 0003): `startup.rs` (data folder and key,
  pure), `app.rs` (root view, screens, sidebar), `screens.rs`, `prefs.rs` (`<data>/mezzotint/prefs.json`),
  `slideshow.rs` (speeds, orders, the clock and fade maths, pure) and `preload.rs` (the decoded-picture budget, pure).
  `send.rs` (the window's use of core's `send.rs`: `mezzotint://send?urls=`, command-line addresses and
  `parse_text`, caps and the ignored count, pure; it lives in mezzotint-core so the CLI hands off with it),
  `arrivals.rs` (the in-memory inbox and its confirm panel on Downloads), `instance.rs` (one window per user: the
  socket's listening half; the client half, `mezzotint-core/src/instance.rs`, is shared with the CLI), `bookmarklet.rs` (the "Send to Mezzotint" script) and `install.rs` (`--install-desktop`,
  `--uninstall-desktop`, `--install-app`, from files embedded in the binary; the icon in `assets/`: `icon.svg`
  master, `icon-small.svg` for 16-32 px, `icon-symbolic.svg`, `tray.svg`; `cargo run -p mezzotint-app --example
  make_icon` renders the PNGs and `Mezzotint.icns`, and `icons_fresh` fails when they are stale).
  A slideshow is the viewer playing (`viewer.rs`), not a second screen. `watching.rs` (the Downloads screen's
  Watching section), `lock.rs` (auto-lock's rules, pure: when it applies, the idle maths, `unlock_sources`, the one
  policy for where a key may come from) and `unlock.rs` (the presence-checked keychain item, macOS only; ADR 0008).
- On the desktop (M23, ADR 0022): core `download/own_prefs.rs` (the engine's part of `prefs.json`, `downloads`: the
  limits, `pauseAll` and the rest of Settings › Downloads, laid over the engine's built-in `DownloadSettings` by
  `DownloadPrefs::over`, clamped so none asks a site faster than the built-in gaps or more than four pictures at
  once; the window and the CLI read it alike) and `instance.rs` / `send.rs` (the CLI's hand-off);
  `bin/mezzotint-cli.rs` and `docs/cli.md` (`tests/cli_docs.rs` checks the page against the commands). App: `tray.rs`
  (a pure menu over `TrayState`, counts and flags only, and two backends: `ksni` on its own thread on Linux,
  `tray-icon` on macOS), `background.rs` (`keep_running`, `desktop.json`, start at login), `dock.rs` (the overall
  progress, its throttle, the two outlets) and Settings › Desktop in `settings.rs`. Rules:
  - Pause everything is `MezzotintApp::set_pause_everything` and nothing else (the sidebar switch, the palette's
    `app.pause_everything`, the tray, the panic key): it saves `downloads.pauseAll` and calls
    `Downloads::set_paused_all`. Every new background path asks the same hold (`Net::hold`), never its own flag.
  - The tray and the dock carry counts and a percentage only: no gallery title, address, site or file name, nothing
    that notifies or pops up. Under quick-hide's cover and while locked: no counts, no progress. The tray's state
    type has no string field a name could go in (`tray_menu_has_no_names`); `launcher_entry_signal` holds the dock's
    two properties. Both update at most once a second, and a lock or the cover reaches them at once.
  - The window may be closed with Mezzotint running (`MezzotintApp::new` needs no window; `attach` / `detach`):
    anything a view holds goes in `detach` (`detach_lets_go` checks). Lock, auto-lock and quit work with no window.
  - The CLI never runs a second engine beside a running Mezzotint and never acts on an arrival alone; a key comes
    from the environment (`MEZZOTINT_KEY`, `MEZZOTINT_ENV_FILE`), a `.env` or stdin (`--key-stdin`, `Zeroizing`),
    never from an argument, and never reaches an error or output (`cli_key_*` tests). It shows the window's usual
    view: hidden galleries left out, no reveal, Safe mode not applied (`cli_hidden_left_out`).
  - Closing the window ends a reveal and its prompt and takes an encrypted library's copied picture
    (`detach_drops_the_reveal`); the screen-lock reader and the panic key work with no window or a reopened one,
    and the panic turns Pause everything on before it locks.
- Help (M12, ADR 0036): the guide is Markdown in `docs/guide/` (`index.md` and a page per area), built with What's
  new (from `CHANGELOG.md`) into `site/` by `tools/site.py` (`mise run site`; `--check` in `check` fails on a stale
  page). The app: `site.rs` (`open`, the one opener: `PREFIX`, `GUIDE` checked against `docs/guide/`, on a click
  only, never under the cover or locked; `guide_links_exist`, `guide_labels_exist`, `site_prefix_pinned`),
  `actions.rs` (the action registry: the static `ACTIONS` table of `ActionDef`s, the GPUI key bindings made from it,
  quick-hide's `hide_bindings`, `cheat_rows`), `cheat_sheet.rs` (the theme-coloured keyboard cheat-sheet),
  `screens::updated_card` (after an update, "Updated to <version>" once: `prefs.json` `lastVersion`) and `showme.rs`
  (`anchor`: the named controls a screen registers as it paints; `Place`; the Show me ring over one, for tours,
  Search settings and banners). `tests/help.rs` holds what stays.
  - Every user action is a registry entry (settings switches aren't actions). Its id (`app.toggle_blur`) is a stable
    contract: renaming one needs a `prefs.json` migration. An icon button for an action is `chrome::action_button`
    (or `action_toggle`), never a literal tooltip.
  - Every user-visible change updates its guide page in Markdown; the changelog is What's new. A label on screen is
    `**bold**` in the guide (bold means a label there, nothing else) and must be drawn somewhere
    (`guide_labels_exist`); a `?` or Learn more names a page in `site::GUIDE` (`guide_links_exist`).
  - Text in the app never writes a key out: a tour step names the action, `{key:viewer.star}`, filled with the keys
    bound now (`actions::fill_keys`; plain text such as the welcome uses `keys_for`). The guide writes the default
    keys.
  - Key overrides (ADR 0021, `keys_settings.rs`) are per library, in `prefs.json` `keys` against action ids
    (`actions::rebind` on open, the defaults on lock and close). An action with no context may not take a key text
    fields use (`is_field_key`); quick-hide's, panic's and reveal's entries are never overridden (`actions::FIXED`).
    The app's own keys are one list, `actions::APP_KEYS` (quick-hide's, panic, reveal): never an override's, and
    Settings › Keys' capture lets them through to their action; a new app-level key joins that list, never a second
    check.
- The look (ADR 0006, `drafting-table/mezzotint/design/2026-11-29-visual-pass.md`): `look.rs` (the appearance settings `Look`, a GPUI
  global; their pure maths `Metrics`, accents, the mode from the system appearance; `apply`), `assets/theme.json`
  ("Mezzotint Light" and "Mezzotint Dark" in gpui-kit's theme schema), `assets.rs` (`AppAssets`: gpui-kit's icons plus the
  extras the app names), `chrome.rs` (the shared toolbar, icon button, empty state, boxed list and row, section
  title, banner, centred card) and `settings.rs` (the Settings screen over `MezzotintApp.prefs`, saved under
  `appearance` in `prefs.json`). Milestone 22 (ADR 0021): `themes.rs` (imported themes: `check`, `store`, the Theme row),
  `keys_settings.rs` (Settings > Keys; `actions::rebind`), `customise.rs` (toolbars, sidebar, start screen: pure
  tables and their Settings sections), `grid_layout.rs` (`Layout`, `rows`, `Flow`: the pure geometry of every
  picture grid) and core `views.rs` (a gallery's own sort, size and layout).
  - An imported theme carries only colours, fonts and names (`themes::check` drops the rest and counts it): no
    radius, shadow or unknown key reaches `look::apply`, and a file is refused, never half used, when a colour is
    bad (gradients included). The owner's accent (preset or `accentCustom`), text size and Font go over any theme;
    the viewer, stage and slideshow popover ignore the theme (`look.rs` constants), the stage only gets the lifted
    accent. Titles use the interface's Font.
  - Built-in themes (M33): `themes::BUILTIN`, three files in `assets/themes/` (Catppuccin, Gruvbox, One Dark Pro) embedded
    with `include_str!`, checked once like an import (a failing one is left out and named, never a panic), ids
    `builtin:<name>`, listed after Mezzotint's own in the Theme select. Not in `themes.json`, not counted in
    `MAX_THEMES`, not removable, and an import can't take their names. Written from the projects' palettes (MIT):
    `assets/themes/NOTICE` holds each source, licence and adapted colour and is shown in About after the crates
    (`about::THEME_NOTICE`; `builtin_theme_notices`: every `.json` there has a block); every `CONTRAST_PAIRS` pair
    holds in `builtin_contrast`.
  - Colours come from the theme (`cx.theme()`) or `look.rs`'s named viewer constants: no hex literals in view code.
    Sizes come from `Metrics` or rems.
  - Hover is style-only: `.hover` / `.group_hover` refinements, never per-tile state or `cx.notify()` (blur's reveal
    is the only per-tile hover state). No `with_animation` on grid tiles.
  - The viewer and slideshow are always dark, whatever the theme (the `look.rs` constants); so are the details panel
    and the slideshow popover.
  - Picture grids lay out through `grid_layout::rows` and are read through `Flow` only (pointer, drag box, drop
    slot, reveal): never a second geometry. Justified rows are packed off the UI thread and a packing for an older
    list never lands (`pack_accepted`); the rows drawn stay while it runs. A gallery's own view is `views.json`
    (strict update: a file that isn't JSON is refused, never replaced), forgotten at the 30-day purge.
  - The sidebar folds away whole only through `app.toggle_sidebar` (`secondary-b`, remembered in `prefs.json`
    `sidebar.folded`); the viewer still hides it whatever that says, and its own `B` (`viewer.sidebar`, memory only)
    brings it back for one viewing (`MezzotintApp::sidebar_shown`). Folded, `chrome::ToolbarLead` puts the unfold
    button (and the ☰ on Linux) first in every toolbar: no screen draws its own. A Show me ring or a tour step whose
    anchor is in `app::SIDEBAR_ANCHORS` unfolds it for its span and saves nothing; an anchor added to the sidebar
    joins that list (`sidebar_anchors_listed`).
  - Register `AppAssets` wherever a window opens (`main.rs`, `tests/smoke.rs`, `tests/bench.rs`): without it every
    icon is blank. `app_assets_load_every_named_icon` fails when a named icon has no SVG. Library
  work runs on `cx.background_spawn`, never on the UI thread. Tests: `tests/common` writes a fixture library.
- More ways to view (ADR 0020): `animation.rs` (animated GIF, WebP and APNG: header sniffing, one decoder thread per
  playing animation, the bounded frame ring, pure delay and ring maths), `gestures.rs` (swipe, pinch, wheel and
  double-click maths and `GesturePrefs`, pure), `reading.rs` (the viewer's modes, spread pairing and the strip's
  `strip_offsets`, pure) and `strip_view.rs` (the strip's drawn list), `zoom::Orient` (turn and mirror); core
  `places.rs` (`ViewMode`, `PlaceWriter`, `<data>/mezzotint/places.json`) and `surprise.rs` (the weighted pick,
  pure). Rules:
  - The viewer's motion runs on the executor's clock: an animation's frame timer, a swipe's pause and Ken Burns
    (`slideshow::ken_burns` over `Clock::fraction`) never read `Instant::now`. Every animation, pan and zoom
    obeys `reduce_motion()`: animations start paused, Ken Burns falls back to the crossfade.
  - The viewer's ← → (and the side arrows) wrap from the last picture to the first (a spread by spreads) only with
    `viewer.wrap` (`SlidePrefs::wrap`, off by default); Home, End and the strip never wrap, and a playing show follows
    Loop (`loop_on`), not `wrap`.
  - The filmstrip and top bar follow `viewer.bars` (`SlidePrefs::bars`, Fade by default, or Stay): Fade adds the
    window to `auto_hides()` with the same `IDLE_AFTER`, both bars together. Any other saved word reads as Fade. Under `reduce_motion()` the bars come and go by cut (`bars_animate`).
  - An animation holds at most `ring_len` frames, counted in the viewer's `Budget`; one decoder thread per
    animation, never one per seek. A canvas over the cap is a still.
  - The viewer's side arrows (`viewer-prev` / `viewer-next`, `Viewer::side_arrows`) show by the stage's `group_hover`
    only (style, no pointer state), are drawn with the bars and only where `can_step` says the step moves (never
    while a show plays or in the strip), hit only their 40 px button (`occlude`), and dispatch `Prev` / `Next`
    like the keys; not Tab stops (`NOT_TAB_STOPS`).
  - Turn and mirror are memory only (`rotation_never_writes`); spreads and the strip draw stills at fit only, and
    a slideshow switches back to Single. The strip lays out from listed sizes and decodes nothing to do it.
  - A place is viewing history like seen: written with it, dropped on quick-hide, let go on lock and close, never
    in a backup, cleared by Clear what I've seen; Surprise me / mix pick only through `galleries()` (M19's hidden
    filter must cover it).
- Keys, backups, import and export (ADR 0016): core `passphrase.rs` (the wrap), `convert/` (encrypt and rotate:
  `mod.rs`, `journal.rs`, `gallery.rs`, `own.rs`), `verify.rs`, `backup.rs` (backup, check, restore), `import.rs`,
  `export.rs`; app `security_settings.rs` (Settings › Security: passphrase, Rotate / Encrypt, Verify the library),
  `converting.rs` (the dialog, the key's places and the Converting screen), `backup_settings.rs` (Settings ›
  Backup), `import_view.rs` (the Import screen), `export_view.rs` (the Export dialog). Tests: core
  `tests/{passphrase,convert,verify,backup,import,export}.rs`, app `tests/{passphrase,convert,backup,import_export}.rs`
  (`crash_matrix_*`: every owner setup, kind and crash point).
- Acting on many and taking it back (ADR 0013): `selection.rs` (one selection by id for both grids, the drag box
  maths), `undo.rs` (the session's undo and redo: two `Vec`s, memory only, dropped on lock, close and quit),
  `palette.rs` (entries and ranking, pure) and `palette_view.rs` (the overlay: gpui-kit's `Command`, its own filter
  off), `trash_screen.rs` (the Trash screen). Organising (M15): `tag_editor.rs` (one tag editor for one item or
  many), `collections_view.rs` (the sidebar's Collections section, Add to collection…'s picker, the list maths;
  `Screen::Collection(id)` is the Galleries grid with a fixed filter), `regroup_dialogs.rs` (Rename, Merge into…,
  Move to new gallery), and in `pictures.rs` the drag to reorder (Gallery order only, from a tile; the maths in
  `selection.rs`, one `Edit::Order` built with `order_with` per drop). Rules:
  - Every library change the window makes is an `edits::Edit` applied through `MezzotintApp::apply_edit` (one at a
    time, off the UI thread), which records its undo; a star's own writer applies it and sends `Edited` to record
    it. Nothing writes around it (but the deletions with no undo: Delete now, ADR 0029, and Start over), and an undo
    is an ordinary edit, never a file copy.
  - Right-click menus list registry ids (`GALLERY_MENU`, `PICTURE_MENU`, `VIEWER_MENU` in `actions.rs`); the palette
    lists `actions::available`. A new action is a registry row first.
  - The window opens a browser in three places only, one open per click: Open the source page (`listing::web_page`,
    `http`/`https` only; it also serves **Open in browser** on any address a row shows, `addresses.rs`, from the
    row's right-click menu `ADDRESS_MENU`, never a plain click, never under the cover or locked, never for a hidden
    gallery's row; `browser_opens_only_in_three_places`), About's **Release notes** (the update check's `html_url`, on
    `github.com/TerrorSquad/mezzotint/releases/` only; ADR 0026) and the guide and What's new (`site::open`, under
    `site::PREFIX` only; ADR 0036).
  - The 30-day purge runs `PURGE_AFTER` an open's first sync, off the UI thread, and a lock or quit stops it.
- Labels and smart folders (M16, ADR 0017): core `labels.rs` (`labels.json`: gallery ratings and colour labels,
  picture ratings by file name; `tag-groups.json`), `seen.rs` (`seen.json` and `SeenWriter`'s batched writes, not
  an `Edit`, left out of backups), `smart.rs` (`smart-folders.json`: a query's text, Match all / any and its
  `place`: galleries (the default; their own screen, Match any too), pictures or Starred (that grid with the text in
  its box); the sidebar's one list of named queries, made by the rule dialog or a search's Save),
  `stats.rs` (Library overview: plain queries over the index, every count joined with the galleries and pictures
  there are, each site's watched galleries and `site-health.json` word); app `rating.rs` (stars, the colour dot and picker), `tag_groups_settings.rs` (Settings › Tag groups),
  `smart_view.rs` (the sidebar's Smart folders and the rule dialog; a rule's value never adds a clause) and
  `stats_screen.rs` (`Screen::Overview`, the sidebar's Overview and the palette's `library.statistics`: each row
  opens what it counts through the ordinary search, `site:` or a month's `added>=` / `added<`). Actions that need an id
  (`collections.open`, `smart.*`) stay out of the palette (`palette::NOT_LISTED`).
- Out of sight (M19, ADR 0019): core `shown.rs` (`Shown`: usual, hidden revealed, safe only, held by `OpenLibrary`;
  the hide and safe marks live in `labels.json`, `Edit::Hide` / `Edit::Safe`); app `out_of_sight.rs` (the reveal and
  its passphrase prompt, the sidebar's **Hidden galleries shown** chip and **Safe mode** switch, "Hidden gallery" on
  rows the engine owns), `panic.rs` (the panic key's steps, pure), `screen_watch.rs` (Lock when the screen locks:
  the screen saver's and logind's D-Bus signals through zbus, Linux only), `clipboard.rs` (Copy picture and its
  clearing) and `sharing.rs` (Hide from screen sharing, macOS only). Rules:
  - One chokepoint: every listing the window shows goes through `OpenLibrary`'s listing functions, which apply
    `Shown` through one fragment in `index.rs`; engine lookups (`picture_from`, `gallery_with_source`, the archive)
    never filter. `every_listing_classified` makes a new listing pick a side. Hidden means nowhere: rows the engine
    owns (Downloads, Watching) read "Hidden gallery"; a stale route says "This gallery isn't available". A marks
    file that won't read hides everything (fail closed).
  - A reveal is memory only, for the session: dropped on lock, close, quick-hide's cover and the panic key; with a
    passphrase set it asks for it first. Safe mode (`prefs.json` `safeMode`) wins over a reveal. A narrowing view
    closes what was built under the wider one (`sight_changed`).
  - The panic key (`app.panic`) is cover, reveal, clipboard, pause, lock, minimise, in that order, the cover in the
    key's own update; a plain library gets everything but the lock. A panic or screen lock during an open is owed by
    the open that lands (`interrupted`, carried by `open_with`, cleared only by the owner's own clicks).
  - Copy picture decodes in memory and never writes a file. In an encrypted library the picture leaves the clipboard
    after `CLEAR_AFTER`, at a lock and at quit; the panic key takes it in any library, and a narrowing takes one
    copied during a reveal (`Copied::revealed`); each only while the clipboard still holds it (`clear_if_ours`, by
    the image's digest). The panic's and the narrowing's reads come only after the cover's (or the narrowed view's)
    frame is drawn (`clear_after_cover`): a clipboard read can wait seconds on another program.
  - M21's surfaces read through the same filter: Surprise me and Surprise mix pick from `surprise_candidates`, and a
    pick, Play all or Continue still in flight when the view narrows opens nothing.
  - Platform calls only through safe bindings (`unsafe` stays forbidden): a feature with none is left out on that
    system and the guide says so (no screen-lock watch on macOS, no sharing switch on Linux).
- Finding by look (ADR 0015): `crates/mezzotint-core/src/looks/` (`model.rs` the pinned CLIP files, their download
  and the tract runtime; `tokenizer.rs` the CLIP tokenizer over `regex`; `colours.rs` dominant colours in Oklab, pure;
  `mod.rs` the index's `looks` table, the indexer's batches and the searches by colour, words, picture and More like
  this; `duplicates.rs` near-copy pairs from the dHash table, capped at `PAIRS_KEPT`, the bigger picture as `a`, and
  `not-same.json`: `pairs` not the same and `keptBoth`, each settled pair never listed again). In the
  app: `looks_view.rs` (the indexer handle, the look controls beside a search box, a look search into the ranked
  results), `looks_settings.rs` (Settings' Search by look) and `duplicates_screen.rs` (the Duplicates screen).
  Rules:
  - The model is fetched only on Settings' button, from the pinned addresses, checked against pinned sizes and
    SHA-256 digests; never on start or by itself.
  - A dropped picture is read into memory with size caps and never written anywhere (library, thumbs, a temp file,
    the index); its name is never shown or logged.
  - The indexer runs only while Search by look is on (default off), on two background threads, paused during a
    slideshow; it holds the library weakly between rounds and lets it go on lock, close and quit. It loads the
    picture tower only for a round with pictures to look at and lets it go after; the words tower goes after 2 idle
    minutes.
  - Keep left / right and Keep all the bigger ones… (one batch) on Duplicates are an `Edit::SetAside` through
    `apply_edit`, never a delete; the pair list is memory only. Keep both and Not the same aren't edits: their toast's
    Undo (and Ctrl+Z while it shows) clears the mark.
- Blur faces while browsing (M44, ADR 0038): core `looks/faces.rs` (the three pinned models: YOLOv11l-face, AGPL-3.0,
  exported by `tools/face-model.sh` and hosted on the `models-1` release; MediaPipe's selfie segmenter and face
  landmarker, Apache-2.0; `Finder`, `Outliner`, `hide`, `hide_whole`, `Style`) and `looks/face_blur.rs`
  (`face-blur.json`, `face_shield`, `face_pass`); app `face_blur.rs` (`apply`, `key`, `drawable`: the drawing) and
  `faces_view.rs` (the actions, the pass runner, the banner, Settings' section). Rules:
  - Every decode of a blurred gallery's picture goes through `face_blur::apply` before it is uploaded (thumbnails,
    the viewer's full size, thumbnail and strip, compare, Duplicates, the Trash); a picture not looked at yet is
    hidden whole; a decode made under another key loads again, and one made unhidden is never drawn for a picture
    now hidden (`drawable`). An animation there shows as its hidden still. Copy picture asks first. The pictures on
    disk and `thumbs/` never change.
  - The models are fetched only on Settings' one button, pinned by address, size and SHA-256. The pass runs one at a
    time off the UI thread, never under the cover, locked or converting, saving every 20 answers; turning a gallery
    on needs the models (else the toast says where to get them, the viewer too).
  - Turning blur on or off isn't an `Edit` (like `seen.json`); hand areas (`viewer.add_blur`, `viewer.remove_blur`)
    outlast a look again. Face data is never searchable, grouped, logged, in `Debug` or sent anywhere.
- Collages (ADR 0039): core `collage/` (`recipe.rs` the recipe and its `layout` version, `layout.rs` the seeded
  layouts, `render.rs` the drawing through tiny-skia, `make.rs` `sources` / `draw` / `make`, in memory; `mod.rs`
  `collage.json` and `Edit::Collage`'s apply); app `collage_view.rs` (**Make collages…**'s dialog, its debounced
  preview, the make, the collage gallery's banner with **Make again** and **Edit recipe…**). Rules: every picture is
  decoded through `thumbs::decode_oriented` and drawn as face blur shows it (`face_blur::apply`; pictures its pass
  hasn't looked at are left out of the pick); the collages land only as one `Edit::Collage` after every one is drawn
  (a stop, the cover, a lock or a close writes nothing); no collage bytes outside the library.
- Know your pictures (M30, ADR 0024): core `meta_read.rs` (EXIF through `kamadak-exif` (crate `exif`) and PNG text
  chunks through `png` into `PictureMeta`, generation data from A1111, ComfyUI, NovelAI and InvokeAI; pure, bounded,
  never fails), `histogram.rs` (bins and the aspect ratio's name, pure), `jxl.rs` (JPEG XL through `jxl-oxide`:
  sniff, header caps, first-frame decode), `limits.rs` (`MAX_PIXELS`, `MAX_ALLOC`, shared with `download::prepare`)
  and `looks/suggest.rs` (the vocabulary, `WordVectors`, `suggest`, `mean`, `words.txt`); app `picture_facts.rs`
  (the details panel's Taken, Camera, Exposure, Generation, Histogram and Location), `suggest_view.rs` (the
  session's `Suggester` and the **Suggested** row), `compare.rs` (split, fade, shared zoom maths, pure) and
  `compare_view.rs` (Duplicates' compare view). Rules:
  - Metadata is read from the picture's bytes in memory, only for the picture the details panel shows, and dropped
    with it: never written, indexed, logged or in `Debug`; no search field reads it. GPS shows only after **Show
    location** (`viewer.show_location`), as text, hidden again by the next picture, the cover and a lock; never
    searchable. Only `meta_read.rs` names `exif`.
  - The histogram counts the texture the viewer already holds: no second decode.
  - Suggestions only while Search by look is on with the model; a picture's vector only from the `looks` table (the
    picture tower stays the indexer's). Never applied by themselves: the details panel's `+` is one
    `Edit::PictureTags` through `apply_edit`, the editor's waits for Done; a dismissal and the word vectors live on
    the look handle in memory only, gone with the switch, a lock, a close and quit, forgotten on a narrowing. The
    word pass runs on its own background task, never the indexer's threads, and waits while the indexer is in a
    round or a slideshow plays. Vocabulary through `all_tags` (`Shown`-filtered).
  - JPEG XL: only `jxl.rs` names `jxl_oxide`; bytes over `MAX_PICTURE_BYTES` aren't parsed, the header is checked
    against `MAX_PIXELS` / `MAX_ALLOC` before any pixel buffer, a container's boxes are joined here (never a
    `brob`), first frame only. `thumbs::decode_oriented` sniffs it, so the viewer, thumbnails, the indexer, Copy
    picture and Duplicates share the one decode path. Downloads store `.jxl` as it came (never converted to WebP).
  - The compare view is always dark, has no clock, obeys `reduce_motion()`; its two decodes count in the viewer's
    budget and go on Back, a lock and the cover.
- Ready to open (M27, ADR 0027): `docs/security/` (the threat model, the long form of the guide's encryption page:
  same claims, each defence naming the test that holds it; `threat_model_tests_exist`, `threat_model_matches_guide`)
  and `tools/scrub/` (`scan.sh`, the history scan, report only; `gitleaks.toml`, `allow.toml`).
- `crates/mezzotint-sites`: what Mezzotint knows about gallery sites, pure (no network, no disk): `scraper` (page
  reading, picture and gallery addresses), `favourites`, `naming`, `cookies` (the jar), `http` (robots.txt,
  Retry-After), `retry`, `similar` and `dhash`, `util` (sites, list pages, JS-style parsing). It follows JS semantics
  where saved files and pages expect them (`js.rs`, `utf16.rs`). Its own lints (not the workspace's pedantic set).
  mezzotint-core names it only in `src/ports.rs`.
- `crates/mezzotint-plugins` (ADR 0023, docs/plugins.md): the plugin host, behind mezzotint-app's default-on
  `plugins` feature; core and the CLI never depend on it (wasmtime-free). `wit/` (package `mezzotint:plugin@0.1.0`,
  an interface per hook and per permission), `manifest.rs` (the `mezzotint-plugin` custom section, pure),
  `permission.rs`, `runtime.rs` (wasmtime, limits, one fresh store per call, `stop_all`), `grants.rs`
  (`plugins.json` and `plugins/<id>.wasm`), `caps/` (one file per permission: library, pictures, write, import,
  export) and `host.rs` (`PluginHost`, one per open library: `call`, `stop_all`, `refuse`, `offered`), and the
  `embed-manifest` tool. App: `plugins_screen.rs` (the Plugins screen and install card) and `plugin_menus.rs` (the
  `plugins.actions` slot, the palette's plugin rows, **Import from…** / **Export to…**'s chooser, the running call).
  `plugins/sample` and `plugins/misbehave` build the test fixtures (`mise run plugin-fixture`), `plugins/examples/`
  the first-party examples into `plugins/examples/dist/` (`mise run plugin-examples`); each is its own Cargo project
  outside the workspace, committed prebuilt with `SHA256SUMS`, and `fixtures_fresh` / `examples_fresh` rebuild and
  compare. Rules:
  - No WASI and nothing the WIT doesn't offer: an import outside the manifest's declared permissions is refused at
    install. A call into an ungranted permission returns `error::denied`, never a trap. Nothing is granted by
    default; plugins are unsigned and the install card says so.
  - Handles, not names: galleries and pictures reach a plugin as `u64` handles minted per call. Listings go through
    `OpenLibrary` with `Shown::Usual` (or safe only) whatever the window shows, so a reveal is never passed on.
  - One fresh store per call, with the limits in `runtime.rs` (512 MiB, 1 MiB stack, 30 s or 10 min); nothing
    survives a call. One call at a time per library, on its own thread; the window polls its result on the
    executor's clock.
  - Every write through `apply_edit`: a plugin never writes; the host collects its writes and the window applies
    them as one `Edit` after the call ends cleanly (one call, one undo step, with a toast). A trap, an error or a
    stop applies nothing.
  - `stop_all` at a lock, close, failed open and quit (`retire_plugins`, before the library is let go), in the
    cover's own update, as the panic key's `StopPlugins` step and on a narrowing view; a call is refused while
    covered (`PluginHost::refuse` too), locked or converting. Its banner never shows under the cover.
  - An exporter writes only into the folder picked in M18's Export dialog (inside the library refused, the "not
    encrypted" warning), one plain name at a time, `.part` then linked, never over a taken name. An importer sees
    only the folder or file picked, read only. Nothing a plugin returns is logged.
- Site and decoder plugins, rules and the directory (M25, ADR 0025, docs/plugins.md): core stays wasmtime-free and
  holds ports the app fills: `download/sites/hook.rs` (`SiteHook`, `Resolved::Plugin`, the walk's caps),
  `decoders.rs` (`Decoders`: routing, magic then extension, and the caps on an answer), `Net::plugin_get` /
  `Downloads::plugin_get` (the `net` permission's one path), `rules/` (`mod.rs` the `rules.json` store, `events.rs`
  the bus, `plan.rs` an event to one `Edit::Batch`, pure) and `directory.rs` (the signed index: pinned `INDEX_URL`,
  `SIG_URL`, `ALLOWED_HOSTS`, `PUBLIC_KEY`, `ENABLED`; verify, parse, fetch through `Net`). Plugins: `wit/{net,site,
  decoder}.wit`, `caps/net.rs`, `site_hook.rs` (`PluginSites`), `decoder_hook.rs` (`PluginDecoders`). App:
  `rules_screen.rs` and `rules_run.rs` (the Rules screen; the bus drained into `apply_edit`), `directory_view.rs`
  (the Plugins screen's **Directory** tab), `plugins_screen.rs` (host ticks, plugin sites and formats), `sites.rs`
  (plugin sites). Rules:
  - A plugin never makes a request of its own: `net.get` and a site hook's pages go through `Net` (lanes, gaps,
    robots.txt, Retry-After, the private-network guard, the speed limit), GET only, no cookie jar, no plugin headers,
    only to the hosts the owner ticked (`netHosts`, checked on every hop). A site hook's pages stay on the address'
    own site; pictures go through `fetch.rs`, full size only, never a thumbnail. mezzotint-plugins names no network
    crate.
  - `resolve`: assigned, the owner's TOML, a plugin site, profile, built-in, probe, scraper. The ports are set at
    open (`sync_plugin_ports`) and cleared in `retire_plugins`; the CLI sets none, so it runs no plugin and no rule.
  - A decoder's answer is checked against `MAX_PIXELS` / `MAX_ALLOC` and `w * h * 4` before any image is built; a
    format Mezzotint reads itself never routes to a plugin; no decoder, no thumbnail written; decodes are refused
    while covered, locked or converting.
  - Rules: every write one `Edit::Batch` through `apply_edit` (a plugin action's edit after it, its own step);
    `rules.json` changed only through `Edit::Rules`. Rules react only to arrivals (`GalleryAdded`, `DownloadDone`,
    `SubscriptionFound`), never to edits; match through the one evaluator in the usual view (never a hidden
    gallery); once per `(rule, gallery)` a session and a depth guard; no destructive action. Nothing runs under the
    cover, a lock, a conversion or a panic; a lock or close drops the bus.
  - The directory ships switched off (`directory::ENABLED = false`, a placeholder `PUBLIC_KEY` that verifies
    nothing) until `TerrorSquad/mezzotint-plugins-directory` is public; turning it on is a release that flips the
    const and pins the owner's key. The owner signs `index.json` offline with `tools/directory-sign.sh` (keygen,
    pubkey, sign); the private key never enters the repository or CI. Tests reach the path only through
    `TEST_SOURCE` / `Source::for_tests` behind the dev-only `test-directory` feature (`directory_url_knob_test_only`).
    The list is fetched only on **Check the directory** / **Refresh**, verified before parsing, held in memory until
    a lock or close; a listed file is matched by size and SHA-256, then its manifest's id, version and permissions,
    before M24's install card shows ("checked" in place of the unsigned warning). Nothing updates by itself.
- Fresh eyes (M31, ADR 0028, plan `drafting-table/mezzotint/plans/2026-12-19-m31-fresh-eyes.md`): core `start_over.rs` (`Options`,
  `Plan`: `plan` (what goes, stays and is refused, with sizes; a walk that never follows a link), `carry_out`,
  `finish_interrupted`) and `fsio::remove_file` / `remove_dir` (`Op::Remove`); app `start_over_view.rs` (the Start
  over dialog and the steps outside the data folder: keychain, presence-checked item, `desktop.json`, start at
  login, the remembered folder), `tours.rs` (`TOURS`: steps over Show me's anchors, pure) and `tour_view.rs` (scrim,
  card, keys), `app_menu.rs` (the ☰ menu on Linux) and `themes::from_zed` (a Zed theme family mapped onto gpui-kit's
  schema in front of `check`). Rules:
  - Start over is the third deletion (The library format, below): only from Settings › About or the palette with a
    library open and unlocked, never acting without the typed phrase (and the key or passphrase for an encrypted
    library); no CLI command; never through a link; the cover, the panic key and a lock close its dialog with
    nothing removed. The crawler and monkey never confirm it. With the key lost (ADR 0028 amended 2026-12-22) Key
    needed's **Lost the key?** › **Delete this library…** runs it with no key (`start_over::plan_key_lost`,
    `KEY_LOST`, the same `carry_out`) after `delete everything`, only when nothing opened the library at start, never
    after a lock.
  - A removal anywhere in the library goes through `fsio::remove_file` (never follows a link) or `fsio::remove_dir`
    (an empty folder only), so `Faults` reach it.
  - Tours reuse Show me's ring and `app.show`, never a second highlight; never under the cover, a lock or a
    conversion (the cover ends one in its own update); ending one returns to the `Place` it began on; the scrim
    takes clicks; memory only, nothing saved.
  - On Linux the window asks for client-side decorations and, when granted (`app_menu::title_bar`), draws gpui-kit's
    `TitleBar` on top with the ☰ in it (out of the sidebar's foot and the folded toolbar's lead); server-side, the
    window manager's bar stays and the ☰ stays in the foot. The ☰ menu (`app.menu`, F10, not drawn on macOS) is built from `actions::MENU_BAR` through `actions::menu`'s rows
    only: a command joins `MENU_BAR` once and reaches both systems.
  - An imported Zed theme passes the same `themes::check` as any theme file; `input.border` holds 3:1 on every
    surface a field sits on (`CONTRAST_PAIRS`), and an imported theme's is lifted, never refused.
- Sample pictures (M28, plan `drafting-table/mezzotint/plans/2026-12-20-m28-open-the-doors.md` decision 3): core `demo.rs` (the pinned
  `ASSET_URL`, `ALLOWED_HOSTS`, `SIZE`, `SHA256`, `ENABLED`; `fetch`, `unpack`, `add_samples`) and
  `tools/demo-asset.sh` (builds the zip from `tools/demo-library/manifest.json`, prints the size and digest to pin).
  Fetched only on the empty Galleries' **Add sample pictures** click, through `Net` with every hop on the pinned
  hosts, its size and SHA-256 checked before the zip is read, its entries checked before any is written to a
  temporary folder outside the library, then an ordinary Copy import (undoes like one). Off (`ENABLED = false`, no
  button) until the repository is public; the release that flips it uploads the asset and adds the guide's line. Tests reach it only through `TEST_SOURCE` / `Source::for_tests` behind the dev-only `test-demo`
  feature (`demo_url_knob_test_only`).
- Agent skills in `.claude/skills/` (see its README): `gpui-kit` for GPUI and gpui-kit code, `gpui-kit-design-guides`
  for any screen or UI review, `gpui-test` for writing or debugging GPUI tests, `gpui-bench` for frame-time work,
  `mezzotint-polish` for a polish pass or new motion. Load
  the matching one before such work, and name it in an agent's brief; CLAUDE.md wins where they differ.
- GPUI tests: `#[gpui_kit::test] fn t(cx: &mut TestAppContext)`. Never `use gpui_kit::*` in a test module (its
  `test` macro shadows `#[test]` and recurses); import names explicitly. `render_frame` / `click` need
  `gpui_kit::test::TestWindowExt`. Answer a folder picker with `cx.simulate_path_prompt_response`. The test platform's
  keychain is always empty. Linux builds need `libfontconfig-dev libxkbcommon-x11-dev libxcb1-dev`.
- Slideshow code runs on the executor's clock (`cx.background_executor().now()` / `.timer()`), which tests move with
  `advance_clock`. It never calls `Instant::now`, `SystemTime::now` or `thread::sleep`; a test greps for them.
- Rust and every tool version are pinned in `mise.toml`; run `mise install`. Lints in `[workspace.lints]`; `unsafe` is forbidden in our crates
  (mezzotint-sites denies it, allowing it only in its counting-allocator test).

## QA (M32)

Deterministic tools that click through the whole window, plus judgement. Load the `mezzotint-qa` skill
(`.claude/skills/mezzotint-qa/`) to check or review a screen, read a failing QA tool, run the heuristic review, or
triage a finding: it holds how to run and read each tool, charters per user task, the desktop heuristics and the
triage rules. Plan: `drafting-table/mezzotint/plans/2026-12-17-m32-qa-tooling.md`.

- **In CI and `check`** (`crates/mezzotint-app/tests/qa/`, modules of the `it` binary, `test-support` only):
  - The control registry (`src/qa/controls.rs`): the shared builders (`chrome`'s helpers, `chrome::button` /
    `chrome::select`, `showme::anchor`, `actions::menu`) note each control's id, kind and action at paint; the root
    names each frame's screen with `qa::screen_name`. It exists only with `test-support` (`qa_registry_test_only`).
  - Crawler (`crawl.rs`, `src/qa/walk.rs`'s `Place` and `tree_digest`): every route clicked and every applying
    action run; no panic, frames draw (`HUNG_FRAME`), Esc brings back the `Place`, a library change undoes
    (`NEVER_RUN`, `UNDO_EXEMPT`, `CHANGES_PICKS`, `SWITCHES` each say why). A failure prints its steps.
  - Monkey (`monkey.rs`): seeded walks of controls, actions and keys, 4 x 300 in CI, shrunk to
    `target/qa/monkey-<seed>.walk`; `mise run monkey` (`tools/qa/monkey.sh`) runs long walks or `--replay` one.
  - Model tests (`model.rs`, `src/qa/model.rs`): the window against a small model (screens, overlays, selection,
    undo depth, galleries' marks), 4 x 200; shrunk to `target/qa/model-<seed>.walk`.
  - Accessibility (`a11y.rs`, `focus_visible` in `tests/smoke.rs`): every control named and with a role, Tab
    reaches every control (`NOT_TAB_STOPS`), focus visible. Contrast: `src/look/contrast.rs`, every
    `CONTRAST_PAIRS` token pair of `assets/theme.json` and the viewer constants at WCAG AA. A live screen-reader
    pass is by hand: `tools/qa/charters/screen-reader.md`.
  - Reachability (`reach.rs`): every action in the palette or `palette::NOT_LISTED`; within 3 clicks (or 2 and a
    key) of where it applies (`ActionDef.applies`), else `BURIED_OK` with a reason.
  - Copy lint (`copy.rs`): sentence case (`PROPER`), `…` exactly for `ActionDef::opens_dialog`, verb-first buttons
    (`VERBS`, `NOUN_OK`), `BANNED` words and `SYNONYMS` (`ALLOWED` names place and reason). It reads labels and the
    tours, not the guide (Markdown on the site) or strings built at runtime (errors, toasts): keep those to the same words by hand.
  - Click budgets (`budgets.rs`, `tools/qa/budgets.toml`): the walk scripts run in the harness;
    `click_budgets_hold` fails a task over its clicks or keys, `every_walk_has_a_budget`.
  - Faults: core `tests/faults.rs` over `fsio` (ENOSPC, EIO, slow, vanishing), `chmod 0555`, damaged sealed files
    and the fake site's `Fault`s; app `tests/qa/faults.rs` for the banners and screens. A clear error, nothing lost,
    no half-written file, plain words (`io_words_are_plain`).
  - `fuzz_corpus_replays` (core's, mezzotint-plugins' and the app's `it`): `fuzz/`'s bodies over `fuzz/seeds/<target>/`.
- **By hand** (or a `workflow_dispatch` workflow):
  - `mise run walk -- <task>` (`tools/qa/walk.sh`, `walk.py`): the release window (`--features test-support`)
    under Xvfb with xdotool, in `tools/smoke/linux.sh walk`'s container on a Mac, driven by
    `tools/qa/walks/<task>.walk` (the language: `src/qa/steps.rs`, `walk_dsl_parses`). Scripts name controls, never
    coordinates: with `MEZZOTINT_QA_SOCKET` the window answers `where <id>` (`src/qa/socket.rs`; never in a dist
    build, `qa_socket_absent_in_release`). Output: `target/qa/<task>-<stamp>/report.md`, a PNG per step,
    `counts.json`.
  - `mise run fuzz -- <target> [seconds]` (`tools/fuzz.sh`; `query_parse`, `query_sql`, `site_def`,
    `plugin_manifest`, `rules`, `meta`, `decoder_output`, `sealed_open`, `send_parse`, `theme_import`; 60 s default). Nightly and
    cargo-fuzz from rustup and `cargo install`, never `mise.toml`; `fuzz/` is outside the workspace. CI's `fuzz`
    workflow (by hand) runs each 60 s. A crash's minimised input goes into `fuzz/seeds/<target>/` with its fix.
  - `mise run soak -- [--minutes 60] [--seed N]` (`tools/qa/soak.sh`, Linux): one monkey seed in release on a copy
    of the 50k bench library (made under `~/.cache/mezzotint-soak/`, removed after), sampling RSS, fds and threads;
    fails when they end higher than after warm-up by more than `monkey.rs`'s `SOAK_*` bounds, or at a dead end.
  - Usage diary (`src/diary.rs`, dev builds only): `cargo run -p mezzotint-app --features diary` with
    `MEZZOTINT_DIARY=1` writes a 0600 JSON Lines file a day to `$XDG_STATE_HOME/mezzotint/diary/`
    (`~/Library/Logs/Mezzotint/diary/` on macOS): action ids, screen and dialog kinds, undos, Esc, gaps; nothing of
    the library (every field a `&'static str`), paused under the cover and while locked. A release build refuses
    the feature, dist never names it (`diary_never_in_release`). `tools/qa/diary.sh` summarises it (needs `jq`).
  - The heuristic review, before each milestone merges (advisory): the skill's procedure over the approved screens,
    written to `drafting-table/mezzotint/qa/review-<date>.md`; every severity 3-4 finding triaged before the merge.
- **Rules new code keeps:**
  - A clickable control goes through a `chrome` helper or calls `qa::note` (`every_clickable_noted`), and has an
    accessible name (an icon button's is its registry label).
  - A new `Screen`, Settings page or dialog action is a route in `tests/qa/crawl.rs` and in `needs`
    (`routes_cover_every_screen`, exhaustive matches); a new action fills `ActionDef.applies` and `opens_dialog`.
  - Copy follows the lint's lists; a word added to an exemption list carries its reason.
  - A new user task gets a `.walk` script and a `budgets.toml` row; raising a budget is a reviewed diff with a reason.
  - Every library write goes through `fsio` (`fsio_is_the_only_writer`).
  - A test over 20 s alone joins the slow set (`.config/nextest.toml`, `tools/quick.sh`), which `quick` and
    pre-push leave out and `check` and CI run.
  - A finding becomes a failing test, a roadmap line, or an upstream issue (no private paths); never only a note.

## The library format

- The data folder: `images/<gallery>/` (pictures named by content id with their format's extension, `.jxl` included, `gallery.json`, `starred.json`,
  `order.json`, `cover.json`, `tags.json`, `picture-tags.json`, `note.txt`, `deleted.json`, and in a collage gallery
  `collage.json`: its recipe and source folder, sealed, gallery data, ADR 0039), `thumbs/`, `collections.json`, `key-check` when
  encrypted, and Mezzotint's own `<data>/mezzotint/` (index, `prefs.json`, `jobs/`, `partial/`, `cookies.json`,
  `favourites/`, `subscriptions.json`, `archive/`, `not-same.json`, `site-health.json`, `library-id.json`, `places.json`, `labels.json`,
  `tag-groups.json`, `seen.json` (left out of backups), `smart-folders.json`: ADR 0017; `face-blur.json`, the blurred
  galleries and each picture's face outlines, sealed, backed up, not in the rebuild file, a file that won't read
  hiding everything: ADR 0038; `plugins.json` and
`plugins/<id>.wasm`, installed plugins and their grants (`askedHosts`, `netHosts` and `source`, file or directory,
since ADR 0025), backed up: ADR 0023; `places.json`, left out
  of backups: ADR 0020; `rules.json`, the automation rules, backed up, never brought in by a restore or an
  import: ADR 0025; `rebuild.json`, the rebuild file's folder, salt and derived key, never the passphrase, backed
  up: ADR 0031, `rebuild.rs`; the rebuild file's plaintext is version 3, listing the unfinished downloads and the collage galleries' recipes too; `history.json`, every address worked with (galleries, folders, organizers,
  listings, watched pages) and its outcome, sealed, at most 100,000, kept after its gallery goes, cleared only by
  **Clear history…** or Start over, backed up, not in the rebuild file: ADR 0035, `download/history.rs`; a job file
  under `jobs/` also holds its last 500 log steps, `log`: `download/log.rs`).
- Format identifiers (ADR 0010): sealed files start `MZTSEAL1` (`sealed::SEALED_MAGIC`); sub-keys come from HKDF
  labels `mezzotint/content|names|db` (`key.rs`), a file's key from `mezzotint/file`; `key-check` holds
  `mezzotint-key-check-v1` (`key::CHECK_TEXT`); the passphrase wrap's associated data is `mezzotint-passphrase-v1`
  and the library id's folder digest starts `mezzotint/library-folder` (`backup::FOLDER_LABEL`). Each is one named
  constant; tests use it, never a copy. Changing any of them makes every encrypted library unreadable. Environment variables are
  `MEZZOTINT_*` (ADR 0007); `DATA_DIR`, `IMAGES_DIR` and `THUMBS_DIR` are read after their `MEZZOTINT_` names.
- It writes only new thumbnails (in the format's names), `starred.json`, the organising files (`tags.json`,
  `picture-tags.json`, `note.txt`, `cover.json`, `order.json`, `gallery.json` `title`: `organise.rs`, ADR 0014;
  read-modify-write under the index lock, unknown keys kept, one write per gallery file per edit, nothing deleted:
  an empty note is an empty file, a cleared cover `{}`), `<data>/mezzotint/themes.json` (imported themes, `themes.rs`, at most 20, changed only while whole) and
  `<data>/mezzotint/views.json` (each gallery's sort, size and layout, `views.rs`), both own files in `OWN_FILES`
  (sealed with a key; `views.json` also in `FOLDER_REFS`), `<data>/collections.json` (`collections.rs`, entries it
  doesn't own kept in place), `<data>/mezzotint/rules.json` (`rules/mod.rs`,
  only through `Edit::Rules`: sealed, unknown keys kept, at most 100 rules of 16 actions; one that won't open runs
  no rule), merge and split (`regroup.rs`: pictures hard-linked, or their stored bytes copied,
  through `images/.staging/` (removed after each; Backup, Verify and conversions skip it like `.restoring`),
  `gallery.json` `files` and `sources` rewritten, the source gallery trashed or the moved copies set aside; their
  undo removes only a link whose twin holds the same picture; refused for a gallery in use), collages (`Edit::Collage`, ADR 0039: an import of bytes into a new gallery, its `collage.json` and the
  source's Hidden and Safe marks), new gallery folders (`mkdir_in_library`)
  and pictures (temp file + hard link), `gallery.json`, `<file>.deleted` + `deleted.json` (setting a picture aside,
  from the engine or the window, and restoring it), gallery moves to and from `images/.trash/<ms>-<name>/` and its
  own files (`trash.rs`, ADR 0013), installed plugins (`mezzotint-plugins` `grants.rs`, ADR 0023: `plugins/<id>.wasm`
byte for byte and its `plugins.json` entry, sealed with a key, atomic; another plugin under the id replaced only on
the owner's confirmed update; remove takes only that file and entry), and `<data>/mezzotint/sites/<id>.toml` from the definition editor and import
  (`sites/edit.rs` `save`, ADR 0018: plain like the owner's own, atomic, never through a symlink, over an existing
  file only when it is the one edited or the owner confirmed, at most `MAX_USER_DEFS`; `remove`, on the owner's
  confirmed Delete, takes one `.toml` directly in that folder, never a link). Every move is a rename after `assert_available`. The 30-day purge is its one
  deletion by itself (Delete now, ADR 0029, removes chosen Trash entries at once after a confirmation, through the
  purge's own path: the same shapes, locks, tombstones and `fsio` removals, no undo): shape-matched `.deleted` files and `.trash` folders only (a purged picture leaves a tombstone,
  `{ "purged": ms }` in `deleted.json`, while `gallery.json` records it, so Repair never fetches it again (one purged
  before tombstones looks lost: Repair's notice counts those); a due folder is first renamed
  `.trash/.purging-<entry>` under the index lock, so a restore can't race it), never through a symlink; a time at
  or before 2020 (`trash::FLOOR_MS`) is no time known and counts from the purge's own. What is deleted for good takes
  its thumbnails with it (`trash.rs` `forget_thumbs`: thumbnail-shaped files only, never through a link, never while the
  library or the Trash has a gallery of the name), and each purge clears orphans in the library's own `<data>/thumbs`,
  never in a custom `THUMBS_DIR`; the Trash keeps its thumbnails. Writes are atomic and sealed when a key is loaded, and go through `fsio` (`fsio.rs`: every create, write,
  rename, hard link, copy and folder of the library's writers, so `test-hooks`' `Faults` reach them; shipped, each is
  the bare `std::fs` call: `fsio_faults_test_only`, `fsio_is_the_only_writer`); with a key, job and partial
  names use `Key::name_hmac` and a new gallery folder is a random 10-character id.
- A conversion (`convert/`, ADR 0016: encrypting a plain library, or a new key) is the one other writer and the
  second deletion after the 30-day purge: gallery by gallery into `images/.converting/`, every file read back, then
  swapped in; the original (`.converting/<n>.old`) and `thumbs/<g>`'s thumbnails go only after the journal
  (`<data>/mezzotint/convert.json`) records the gallery. While the journal exists `OpenLibrary::open` and
  `Library::locate` return `Converting`. It never follows a symlink (refused), refuses loose files and unknown dot-folders at the top of the galleries
  folder (listed), uses the custom folders exactly as opening does, and before the commit removes from the
  thumbnails folder only files shaped as its thumbnails (anything else there is refused up front and listed: a custom
  `THUMBS_DIR` may be shared). The index goes whole (its `looks` table too; the indexer looks again). A file
  no key opened before is carried over byte for byte and listed (`Progress::unreadable`). Own files in
  `own::OWN_FILES` (or already sealed) are sealed again one by one; other plain ones (the `lock`) are left alone;
  job, subscription and favourites names are made again under the new key; folder renames follow `FOLDER_REFS`.
  The archive keeps its digests: its own digest key (`archive/digest-key`, sealed) is written or sealed again.
  Its order: the new key is written to every chosen place and read back, and a sealed `key-check-next` is on disk,
  before the first file changes; the commit renames `key-check-next` over `key-check`; only then do the places move
  (keychain `-next` entry to the main one, the `.env`'s `MEZZOTINT_NEXT_KEY` to `MEZZOTINT_KEY`, the passphrase's
  `next` to its wrap) and the journal go (`finish_commit`), and only once every place took it: a failed move stays
  on the Converting screen with Carry on. Resuming asks for the new key first, and for the old one only when the
  new key doesn't open `key-check` yet. A new own file Mezzotint writes gets an `OWN_FILES` row (`plugins.json` and `plugins/*` have theirs) (and a `FOLDER_REFS`
  row if it names gallery folders); `nothing_plain_left` holds the list.
- Start over (`start_over.rs`, ADR 0028) is the third deletion, after a typed confirmation (`start over`, or
  `delete everything` with the galleries; with the key lost, Key needed's `plan_key_lost` is that with the galleries,
  the key's places and no key, `sites/` still kept, a gallery told by its `gallery.json`'s sealed magic). It removes only what
  Mezzotint made: `<data>/mezzotint/` whole, except
  `sites/` (the owner's definitions, unless **Also remove my site definitions**) and, for an encrypted library whose
  galleries stay and whose key isn't forgotten, `passphrase.json` and `library-id.json`; the thumbnails folder's
  thumbnail-shaped files, then the folder if empty (anything else listed and left; in a custom `THUMBS_DIR` only the
  folders named after this library's galleries, in `images/` or its Trash); with **Forget the key too** (it
  needs the key text) or the galleries, this library's keychain entries (`library-key/<id>`, `…-next/<id>`, never
  another library's) and the presence-checked item; `desktop.json`, the start-at-login file only
  when marked ours, the remembered `data-dir` only when it names this library, this library's row in
  `recent-libraries.json` (the file with its last row), and the config folder only when then
  empty. It keeps the galleries folder and everything in it (`.deleted` pictures and `images/.trash` too),
  `collections.json`, `key-check`, the `.env`,
  backups and the installed program and its menu entry. **Also remove the galleries** (off by default) takes
  gallery-shaped folders (a parsing `gallery.json`), `images/.trash/`, `images/.staging/`, `collections.json` and
  `key-check`, and the galleries folder only when then empty; everything else is listed and left. A symlink anywhere
  it would remove refuses it whole, before anything changes. Order: refused while converting, while another process
  holds the `lock`, while covered or a plugin call runs; the library closes as a lock closes it; the keychain,
  `desktop.json` and start at login first; then one rename of `<data>/mezzotint/` to
  `<data>/.mezzotint-start-over-<ms>/`, what stays renamed into a fresh `<data>/mezzotint/`, the renamed tree removed
  file by file; thumbnails; the galleries if chosen; the remembered `data-dir` last. `finish_interrupted`
  (`OpenLibrary::open`, `Library::locate`, the next Start over) removes leftover folders of exactly that shape.
- Restore and import only add galleries under free names (never over one); an import whose `gallery.json` write
  fails removes, in that same call, only the pictures it wrote into the gallery folder it had just made and then that
  folder (`remove_file` never follows a link, `remove_dir` only takes an empty folder; a Move's originals are untouched
  until success), so a failing disk leaves no loose files nothing lists (M32 Task 12, `import_io_error`); backup never deletes at its destination
  and copies `passphrase.json` (ADR 0016, amended 2026-12-22); a restore places it only in a library that has none; a Move-import removes a source file outside the library only after its copy
  reads back with its content id and the gallery is synced to disk. Writes
  outside the data folder: only the folder the owner picked (backup, export), the file the owner names in Settings'
  Export theme (a plain colours-and-fonts file, never inside the library), the `.env` the key came from (its
  `MEZZOTINT_KEY` / `MEZZOTINT_NEXT_KEY` lines, the rest byte for byte), the keychain, the rebuild folder the owner
  picked (ADR 0031: only `mezzotint-rebuild-<yyyymmdd-hhmmss>.mzrebuild` files, atomic through `fsio`, sealed with
  the rebuild passphrase; older files of exactly that name past the newest 5 removed, never a link), and Start over's removals in
  Mezzotint's config folder (above). Export refuses a folder
  inside the library. No source path is ever recorded on import.

## Downloading rules

- Every request goes through `Net::polite_get`. Per-host lanes: pages one at a time, pictures `pictures_at_once`
  (at most 4); jittered gaps (x0.75-1.25) of the slowest of the three paces; robots.txt and Crawl-delay for pages;
  Retry-After on 429/503 pushes the whole host back, at most 2 retries. The private-network guard checks every hop
  (DNS and IP literals); no proxy. The User-Agent is always `download::UA` (robots.txt token `mezzotint`).
- A thumbnail address is never requested, and a thumbnail is never saved as a full-size picture: it waits
  (`ONLY_THUMB`) for the night retry.
- A cookie value never reaches a log, a job file, a note, an error, `Debug` output or the screen (counts and names
  only). `cookies.json` is 0600 and sealed with a key.
- Sign-ins come only from the jar. **Import cookies.txt…** (Settings › Sign-ins, `sign_ins_view.rs`; core
  `cookies::read_cookies_txt`, `Jar::import`) reads a file the owner picks (at most 4 MiB and 10,000 cookies, UTF-8),
  files each cookie under its own domain's site (domain endings such as `.com` or `co.uk` refused) and never writes
  or copies the picked file. **Forget** asks in its row first, with no undo: the jar is the engine's, not an `Edit`.
- A favourites read asks only for pages (folder pages and photo pages) through `Net::fetch_page`, on the same lanes
  as downloads: never a thumbnail, a picture or a gallery page. A check stops it at once. Nothing reads by itself
  (not after a restart, not when a folder is listed), and a read never queues a download: only the Find screen's
  Download button does, with the galleries ticked, and its **Download as found** switch (`FindScreen::as_found`: off
  each session, only what the reads ticked themselves, off again when the words change). The one other exception is a
  subscription (below), the owner's standing click.
- A first download's pictures start while its later pages are still read (`Inner::download_while_reading`, fed by
  `GalleryOptions::pages`), each on its own lane; a job with pictures already (a check, a repair, a resumed run) and
  a site plugin's wait for the whole list, since matching and numbering need it. A gallery growing past the size that
  asks first stops downloading, is listed to its end, then asks with the whole count.
- Subscriptions (ADR 0009): made only with a Watch button, never by an arrival. A check is an ordinary job (a
  gallery) or Find read (a listing) on the same lanes, gaps, robots.txt, Retry-After and `galleriesAtOnce` /
  `galleriesPerSite` limits: no second network path. Only a subscription's own check reads by itself, and only a
  listing's check queues the new galleries it finds. A listing's first check is a baseline (what the folder lists
  then is never queued): watching a folder downloads galleries added after you start watching. The shortest
  interval is 6 hours; next checks are jittered ±10 % (the random number passed in). A failed check doubles the
  interval (up to 7 days) and 5 in a row pause it, with the reason shown; a bot check holds every subscription on
  its site instead, until a newer read of the site ends cleanly. Nothing is checked while the library is locked or
  closed; checks that fell due while closed start one per minute tick.
- The archive (ADR 0009): 128-bit digests, never addresses (HMAC under `Key::archive_digest` with a key, SHA-256
  without), of the `archive_id` (host, `picture_identity`, sorted query) of the address each picture was fetched
  from. Every variant is checked before a fetch (the big-download size probe too), never the thumbnail.
  Append-only, sealed whole segments; compaction writes the merged segment before removing the ones it replaces. It
  is checked after `picture_from` (a picture still in the library is linked, not stopped), and its hits are
  `ItemStatus::Removed`. Settings › Downloads' **Forget** (`Archive::clear`, asked in its row, no undo) empties it and
  keeps the marker and digest key. A sealed segment that won't open stops the engine. The Downloads box's tick ignores it for
  one download.
- The speed limit and the download hours (ADR 0018, Settings › Downloads, `prefs.json` `downloads`): one token
  bucket in `Response::chunk` shared by every lane (`Net::set_rate`), and the hours gate before each request of a
  `Stop::held_to_hours` (download jobs, subscription checks, night retries; never Find or a Test). Both only slow or
  hold, never undercut a site's pace, robots.txt or Retry-After; the hours are by the local clock through
  `next_in_window` (DST as the night window has it).
- Requests made only on an explicit setting or click, each to a pinned host through `Net`: the CLIP model (Settings'
  button), the plugin directory (**Check the directory**) and the update check (`update.rs`, ADR 0026:
  `update::ENABLED = false` until the repository is public, then **Check for updates** off by default; one `GET` of
  `RELEASES_URL` on `ALLOWED_HOST` `api.github.com`, 60 s after start and daily only when the last is over 24 h old,
  never locked or under the cover, plus **Check now**; `download::UA` and nothing personal, no cookies, a 256 KiB
  cap; it never downloads anything).
- Bad input (address, page, header, cookie file, job file) never panics: it becomes a job or item error.
- No key, or a wrong one, on a sealed library: open nothing, write nothing.
- A sealed file that fails to open is an error, never a default. A missing `imagesDir` is reported, never created.

## Site definitions (ADR 0011)

- Built-in families are TOML definitions read by the same interpreter as the owner's files: one walker, one validator.
  A family's need beyond the format becomes a format feature any definition can use. Families name software, never a
  site: no host names in `builtin/`.
- A definition never carries credentials: no headers, no POST, no user-info, and keys, variables and query parameters
  named like credentials are refused. The owner's session reaches a site only through the cookie jar.
- Pages a definition asks for stay on the address' own site (`site_of`), checked when each is asked for; a redirect
  off the site isn't followed. Pictures may be anywhere public. GET only, through `Net::get_page` and the picture
  fetch: no new network path.
- Full size only: `full` or `[post]`; `thumb` is kept, never requested. No full size is a failed item (`GUESTS`),
  never a sample. Pace hints only slow down, held per read (`Net::hold_hints`: the slowest held applies). A probe is
  one request per candidate (at most 2 per address shape, one site at a time), remembered per family; a Test writes
  nothing. The editor (ADR 0018, `sites/edit.rs`) checks text with the same `parse` + `validate`; typing never
  requests (`test_text` with `fetch` false reads only the pages a Test kept: 8 pages, 8 MiB); only Test fetches,
  within its three pages. A family reads only addresses its `paths` match, even when assigned (`Registry::resolve`).
- No gallery-dl (GPL-2.0-only) or other GPL downloader code, patterns, regexes or test data; families come from the
  software's own public docs, source and guest pages, cited in each TOML header and ADR 0011. Only SFW examples in
  the repo (museum open access, Wikimedia Commons); tests use the fake site and `example.org` names.

## Keys and passphrases (ADR 0016)

- A key, a passphrase and every derived secret live in `Zeroizing` buffers, never in `Debug`, a log, an error, a
  notice or the title; their text fields are made anew after use.
- `<data>/mezzotint/passphrase.json`: the key text wrapped with AES-256-GCM under Argon2id (m 64 MiB, t 3, p 4, a
  16-byte salt, associated data `mezzotint-passphrase-v1`), mode 0600, atomic; `next` beside it during a rotation.
  Read bounds: `m` <= 1 GiB, `t` <= 20, `p` <= 16, a 16-byte salt, else "damaged". Set, changed or opened only when
  `strong_enough` (at least 12 characters, trimmed; opening checks it after Argon2 has run).
- A passphrase is a typed source (`lock::unlock_sources().typed`): after a lock it opens the library like a typed key.
- Passphrase first (ADR 0016, amended 2026-12-22): Encrypt asks for a passphrase twice, then shows the key once as
  the **recovery key** (Copy, **I saved it**, or **Skip** behind its warning); Key needed and the lock ask for the
  passphrase when `passphrase.json` exists (**Use the recovery key** switches the same field, which takes either),
  else for the recovery key; Settings › Security shows the key only after the passphrase. A copied key
  (`converting::copy_key`) leaves the clipboard after `CLIPBOARD_FOR`, at a lock and at quit, only while still
  ours. People read "recovery key", never "library key" (the copy lint's `SYNONYMS`); the code keeps `Key`.
- Keychain entries are per library: `startup::keychain_url` gives `mezzotint://library-key/<id>` (and
  `…-next/<id>`), the id from the plain `<data>/mezzotint/library-id.json` (`backup::library_id_made`). Nothing done
  for one library reads, replaces or deletes another's entry. The id is tied to its folder (a copy or move makes
  its own and remembers the earlier) by `folder`, a digest of the real path salted with the id (ADR 0019); a file
  whose digest isn't this folder's is a copy's, and a backup's copy has no `folder`.
  A missing own entry falls back to the earlier ids' (a copied or moved folder), used only when the key opens this
  `key-check`, copied in, never removed there.
- At start a key from the environment or a `.env` that doesn't open the library doesn't hide the keychain's, which
  does (a rotated library whose old key is still in the shell); one that opens it always wins.
- While `convert.json` exists, `OpenLibrary::open` returns `Converting` and the window shows only the Converting
  screen.

## Auto-lock (ADR 0008)

- Only for an encrypted library (off by default, `prefs.json` `autoLock`): after N idle minutes or at system sleep.
  A lock is a full close: every `Arc<OpenLibrary>`, grid, viewer, thumbnail cache, atlas image, Find view and the
  engine are let go, so `Key` zeroizes and SQLCipher closes. The key field is made anew, so no edit history keeps it.
- After a lock, and until the library opens again (whatever screen shows meanwhile), no key comes from `MEZZOTINT_KEY`,
  `.env` or the plain keychain entry: only a typed key or the presence-checked item (`lock::unlock_sources`).
- Locking writes only what the engine's ordinary shutdown saves. The title stays `privacy::TITLE`; a lock never
  raises or notifies, and under quick-hide's cover it happens unseen. Idle time runs on the executor's clock.
- Lock when the screen locks (`autoLock.onScreenLock`, off by default, Linux only) and the panic key lock through
  `MezzotintApp::lock` too; for a plain library they put the cover up instead. The watch trusts any
  `ActiveChanged(true)` or logind `Lock` (a spoof can only lock), and hears only desktops that announce a lock.

## Arrivals, the socket and installing

- Any web page can open a `mezzotint://` link, so an arriving address never acts alone: no download, no Find read, no
  request of any kind until a click in the arrivals panel (Download, or Find its galleries for a list page). Only
  `http`/`https` addresses are kept, the rest dropped and counted ("2 ignored"), never shown raw; at most 1000
  addresses and 1 MiB per arrival. Arrivals live in memory only, never on disk, and wait behind quick-hide's cover.
  They appear only in the window: never in the title (always `Mezzotint`), a notification, a log or a recent list
  (no `add_recent_document`, no `CFBundleDocumentTypes`, the desktop entry's only `MimeType` is the scheme).
- One engine per user: the socket lives in `MEZZOTINT_RUNTIME_DIR`, else
  `$XDG_RUNTIME_DIR`, else `<temp>/mezzotint-<uid>` (0700, refused if not ours); the socket file is 0600. A message is
  at most 1 MiB, read within 2 s, else dropped, and never logged. A later launch hands off and exits; one that gets no
  answer in 2 s exits with a message instead of starting a second engine. Nothing in mezzotint-core or mezzotint-app
  listens on TCP.
- The CLI's `download` beside a running Mezzotint hands its addresses over the same socket (a message with no
  addresses, `instance::running`, only asks whether one is there and brings nothing forward); they wait in the
  arrivals panel like any arrival. `mezzotint --background` (what start at login runs) is accepted only on its own:
  with a tray it opens no window, and beside a running Mezzotint it exits quietly.
- Besides CLAUDE.md's list above, the app writes `desktop.json` in Mezzotint's config folder (beside the remembered
  `data-dir` file; `keepRunning` and `plainTrayIcon`, plain, nothing about any library) and the start-at-login file
  (Linux `$XDG_CONFIG_HOME/autostart/mezzotint.desktop`, macOS `~/Library/LaunchAgents/app.mezzotint.login.plist`):
  atomic, marked ours (`X-Mezzotint-Installed=true`, `MezzotintInstalled`), removed only when ours, by Settings ›
  Desktop or `--uninstall-desktop`; one without the mark is never changed or removed.
- The start screen (M42, ADR 0037, `start_screen.rs`; core `recents.rs`, `paths::why_missing`): `Screen::Start`, the
  first start, a library that isn't where it was left and Switch library…. `recent-libraries.json` beside `data-dir`
  (plain, 0600, atomic, marked `"marker":"mezzotint"`, at most 10, newest first; damaged or not ours reads as empty
  and is only replaced whole); noted on every successful open, drawn from two rows. An encrypted library's path is
  never drawn until **Show path** on its row (memory only). **Find it…** reads only the picked folder and matches the
  library by its id (`recents::same_library`); nothing searches the disk and the screen writes nothing inside a
  library. "Unplugged" only under `/media`, `/run/media`, `/mnt` or `/Volumes` with the mount point gone.
- Installing writes only under the user's home (`$XDG_DATA_HOME` or `~/.local/share`, `~/Applications`) or `--to`: never
  the library, a system folder or `sudo`. It is idempotent; uninstall removes only what install wrote (the desktop file
  only with `X-Mezzotint-Installed=true`, the icons by name, our `mimeapps.list` line). The `.app` is ad-hoc signed only. Helpers
  (`update-desktop-database`, `xdg-mime`, `codesign`, `lsregister`) are best effort.
- The desktop file is `io.github.TerrorSquad.Mezzotint.desktop` (`install::app_id()`). From an AppImage the entry's `Exec` is `"$APPIMAGE" %u`, and nothing is written
  on first run.
- Packaging (M26, ADR 0026, plan `drafting-table/mezzotint/plans/2026-12-18-m26-install-anywhere.md`): `packaging.rs` (core, pure:
  which install this is), `about.rs` (Settings › About), `packaging/` (the shared metainfo and desktop file in
  `linux/`, the Homebrew cask template `homebrew/mezzotint.rb.in`). Linux ships the
  AppImage and dist's archive (no AUR package: ADR 0026's 2026-12-09 amendment); macOS a cask in `TerrorSquad/homebrew-tap` (no Flatpak, no `.deb`:
  ADR 0026's 2026-12-22 amendment). Built and checked locally in containers: the AppImage by `tools/appimage.sh`
  (compiled in Ubuntu 22.04 for the glibc floor; `appimagetool` and its runtime pinned by address and SHA-256, cached
  in `~/.cache/mezzotint/appimage/`) + `tools/smoke/appimage.sh` (Ubuntu 22.04, Debian 12; `appstreamcli validate`
  through `tools/appimage.sh metainfo`); `mise run package` runs both.
  Checksums, SBOM, auditable binaries, attestations and `MEZZOTINT_BUILD_COMMIT` (`.github/build-setup.yml`) are dist
  settings; `release.yml` stays generated (`tools/check-dist.sh`, `release_yml_generated`). No dist installer and no
  dist custom jobs (0.34.0 writes their `uses:` as `$/…`). dist builds Linux only (its one target):
  `release-extras.yml` is started by hand with the tag once the Release workflow is done, packs that
  release's Linux binaries into the AppImage, uploads it with its `.sha256` and attestation, builds the macOS app,
  and then writes the release notes. Its `macos` job (`macos-15`, Apple silicon; ADR 0026 amended 2026-12-12) runs
  `tools/macos-release.sh <tag>`, which the owner can still run on a Mac as the fallback: it builds Apple silicon only (no Intel since 0.5.0)
  from the tag with the pinned Rust, packs the `Mezzotint.app` zip (the bundle from `--install-app
  --to`, `mezzotint-cli` a symlink to the program, signed ad hoc), uploads it with its `.sha256` (the job attests it), adds the macOS row to the notes (either order:
  Release extras writes that row itself when the zip is already there) and pushes the filled cask to the tap, with
  the `TAP_DEPLOY_KEY` secret (the tap's write deploy key, over SSH with GitHub's pinned host key) in CI (else it fails there, after the uploads) or the owner's own git access by hand
  (`cask_names_release_files`, `release_extras_builds_macos`). Release builds use
  the Rust `mise.toml` pins (`.github/build-setup.yml`), never the runner image's. release-please bumps the metainfo's release (`extra-files`). macOS
  stays unsigned: the cask's caveat and the README say Open Anyway in Privacy & Security, or `xattr -dr
  com.apple.quarantine` (right-click › Open stopped working in macOS 15).

## Workflow

- Conventional commits; forge owns every git hook (`forge install`, `core.hooksPath` = `.forge/hooks`): fmt and
  gitleaks on commit, tests and the LFS upload on push (see Commands). Git LFS gets only its filters (`git lfs install
  --local --skip-repo`), never its own hooks: with no `core.hooksPath` set, forge isn't installed and nothing is
  checked.
- The repo is on GitHub (public). Push only when the user asks. Every workflow starts only by hand
  (`workflow_dispatch`), on purpose: no push, pull-request or schedule trigger (dist's `pr-run-mode = "skip"`).
  `mise run check` and the pre-push hook are the gate. A release: run Release Please, write the version's summary
  for people in `docs/whats-new.md` on its PR (`tools/site.py --check` fails without one), merge it, run it again;
  that run dispatches `release.yml`, then run Release extras by hand with the tag.
- Licence GPL-3.0-or-later (`LICENSE`, every crate's `license.workspace`); cargo-deny allows only GPL-3-compatible
  dependency licences.
- Community files (M27, ADR 0027): `CONTRIBUTING.md` (for people; CLAUDE.md stays the agents' guide, and every
  `mise run` task it names exists), `CODE_OF_CONDUCT.md` (Contributor Covenant 2.1) and `SECURITY.md` at the root,
  sharing one contact (`repo_files::CONTACT`); `.github/ISSUE_TEMPLATE/` (issue forms that
  never ask for a library, a key, addresses or pictures) and `.github/pull_request_template.md`;
  `docs/security/threat-model.md`. Their guards are core's `repo_files` module, with `no_old_names`: neither of the
  app's earlier names (ADR 0030, 0034) appears in a tracked file, any case, but `CHANGELOG.md`'s past releases.
- gitleaks (pinned in `mise.toml`, rules in `tools/scrub/gitleaks.toml`, known false positives in
  `tools/scrub/allow.toml`, each with a reason) runs on staged changes in the pre-commit hook and over the tree in
  `mise run check`. A real secret is never allow-listed: it is removed and rotated.
- Agents never rewrite history, force-push or delete a ref: they scan (`mise run scrub`, report in
  `target/scrub/`, never committed) and report.
- Record significant decisions as ADRs in `docs/adr/`. Comments say why, in plain English. Every behaviour gets a test.
- Working notes live outside this repository, in the private `TerrorSquad/drafting-table` (cloned beside this one,
  `../drafting-table`) under `mezzotint/`: milestone plans (`plans/`), the roadmap, the backlog, the go-public
  checklist (`launch.md`), QA reviews and scan reports (`qa/`) and design notes (`design/`). A path
  `drafting-table/mezzotint/…` here names a file there. New plans, reviews and roadmap lines go there, never into
  this repository; ADRs and the user-facing docs (`docs/cli.md`, `docs/sites.md`, `docs/plugins.md`,
  `docs/security/`) stay here.
