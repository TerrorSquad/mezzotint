# The QA tools: what each checks, how to run it, how to read it

All app-side harness tools are modules of `crates/mezzotint-app/tests/it.rs` (`tests/qa/*.rs`) and need the
`test-support` feature, which the dev-dependency turns on. Filter with `-E 'test(<name>)'`. Run cargo through
`mise exec --`. Where it runs: **CI** = `mise run check` and the CI workflow; **hand** = by hand or a
`workflow_dispatch` workflow.

Contents: control registry · crawler · monkey · model tests · walkthroughs · click budgets · accessibility ·
contrast · reachability · copy lint · fault tests · fuzzing · usage diary · smoke screens · the slow set.

## The control registry (`src/qa/controls.rs`)

Every clickable control is noted at paint with its id, kind and registry action: `chrome`'s helpers,
`chrome::button` / `chrome::select`, `showme::anchor` and `actions::menu` do it; anything else calls `qa::note`.
The root names each frame's screen with `qa::screen_name` (an exhaustive match over `Screen`).

- `every_clickable_noted` (CI): a focusable element with a clickable role that no noted control covers. **Fix**:
  build it through a chrome helper, or call `qa::note`. Never exempt it.
- `controls_listed_on_galleries`, `qa_registry_test_only` (the list never exists in a shipped build).

## The crawler (`tests/qa/crawl.rs`, `src/qa/walk.rs`) (CI)

Every route (screen, Settings page, dialog) from the route table; every noted control clicked and every registry
action that applies run; after each: no panic, the frame draws within `HUNG_FRAME`, Esc (up to 3) or the close
button brings back the same `Place` (screen, overlay stack, selection), and any change to the library's files
(`tree_digest`) is undone by `app.undo`.

- Tests: `routes_cover_every_screen` (a new `Screen` or dialog action without a route fails), `crawl_galleries`,
  `crawl_viewer`, `crawl_settings`, `crawl_settings_more`, `crawl_downloads`, `crawl_plugins_rules`, `crawl_help`,
  `crawl_dialogs`, `crawl_encrypted_library`, `crawl_closed`, `undo_restores_files`.
- **Reading a failure**: it names the route, the control or action, what broke (Place differs: before/after;
  files differ: the paths), and the steps from a fresh window. Reproduce with that test alone.
- **Lists that excuse a control, each entry with a reason**: `NEVER_RUN` (quits, opens a browser, waits on the
  desktop), `UNDO_EXEMPT` (Lock, Rotate, Backup's destination, settings switches: not library edits),
  `CHANGES_PICKS`, `SWITCHES`. An entry is honest only when the behaviour is right and the check can't see it; a
  control that really fails Esc or undo is a bug.

## The monkey (`tests/qa/monkey.rs`, `tools/qa/monkey.sh`)

Seeded random walks: 70 % noted controls, 20 % registry actions, 10 % keys (registry bindings, Esc, Tab, Enter),
with the crawler's checks after each step. CI: `monkey_ci_seeds` (4 seeds x 300), `monkey_replay_is_identical`,
`shrinker_finds_minimal`, `walk_text_round_trips`, `walks_never_fetch_the_model`.

- By hand: `mise run monkey` (50 x 2000), `mise run monkey -- --seeds 20 --steps 500 --seed 7`.
- **A seed failed**: the message gives the seed, the failure and a shrunk walk at `target/qa/monkey-<seed>.walk`
  (the full one at `monkey-<seed>.full.walk`). Steps are by control id (`click galleries.toolbar.filter`,
  `key escape`, `action viewer.next`), so they read as a story. Replay it: `mise run monkey -- --replay
  target/qa/monkey-<seed>.walk`; `MEZZOTINT_MONKEY_TRACE=1` prints where each step left the window. Then turn
  the shrunk walk into a named regression test that clicks the same ids (keep it short), fix, and keep the seed
  run green.
- **Reproducing a CI seed**: CI's first seed is a hash of the test name and the next seeds count up from it, so
  `mise run monkey -- --seed <seed> --seeds 1 --steps 300` repeats the one that failed. The `.walk` files are under
  `target/qa/` on the machine that ran them; CI prints the shrunk walk in the failure message, so copy it from the
  log into a file to replay.
- **Locking the fix in**: a `#[gpui_kit::test]` in the module of the screen the walk ends on (for Esc or undo, in
  `tests/qa/crawl.rs` beside the route), doing the shrunk walk's steps with the same helpers the monkey uses
  (`click` by id, `key`, the registry action) and asserting what failed. The `.walk` file is not committed.
- Env: `MEZZOTINT_MONKEY_SEED`, `MEZZOTINT_MONKEY_SEEDS`, `MEZZOTINT_MONKEY_STEPS`, `MEZZOTINT_MONKEY_REPLAY`,
  `MEZZOTINT_MONKEY_DATA` (walk that library in place of the fixture; it changes it, so give it a copy).

### Soak (`tools/qa/soak.sh`, `Soak` in `tests/qa/monkey.rs`) (hand, Linux)

One monkey seed walking for a time, in release, on a copy of the 50k bench library: `mise run soak` (60 minutes,
seed 1, a sample every 1000 steps), `mise run soak -- --minutes 5 --seed 7 --every 200`. The copy lives under
`~/.cache/mezzotint-soak/` and goes at the end; the bench library is made first when missing. A step that recorded
an undo is undone (so the library stays near its start), but the files aren't digested (two digests of 50k
pictures a step would leave no time to walk): a soak looks for leaks and dead ends, the CI monkey for undo bugs.

- **Reading it**: a line per sample: step, minutes, RSS MB, open fds, threads, the slowest step since the last
  line, the step that raised RSS most (where a leak shows first), the last step that opened a file or started a
  thread, and the place. The end prints, per measure, the start, the level after warm-up (the sample a tenth of the
  way in), the end (the lowest of the last tenth, so a picture held for a moment doesn't count) and the peak, and
  fails when the end is over the warm-up level by more than `SOAK_RSS_MB` / `SOAK_FDS` / `SOAK_THREADS` (their
  comment holds the measured hour they come from: RSS plateaus by minute 20; threads and fds move with switches
  such as Lock when the screen locks, and come back).
- **Step times aren't frame times**: the test platform draws no pixels, and a step's time includes the background
  work it started, run to the end. Slow steps are leads for `mise run bench`, not verdicts.
- **It grew**: the "biggest rise" and "last opening" columns name steps; rerun the seed shorter with `--every 10`
  and see which steps sit under the rises. The walk done is in `target/qa/soak-<seed>.walk`.
- **`trapped`** (ten samples at one place) or **`stuck`** (fifty steps with nothing to click and no action): a dead
  end; the message names the place, the walk file the steps into it. Replay the steps before it on the fixture
  (`MEZZOTINT_MONKEY_REPLAY`, `MEZZOTINT_MONKEY_TRACE=1`) to see where it closed in. Every walk takes quick-hide's
  cover down after a step that put it up (a click meant for a control under an open menu can land on Hide now), and
  closes an Export dialog whose Close is below the window (a known dead end with a big library, found by the first
  soak).

## Model tests (`tests/qa/model.rs`, `src/qa/model.rs`) (CI)

The window and a small model (screen, overlays, selection, undo/redo depth, galleries with title, pictures, tags,
stars, rating, hidden, trash) walk the same seeded ops on the encrypted fixture; after every op they must agree,
and undo must restore the files. `model_matches_app` (4 x 200), `model_lock_drops_undo_and_reveal`,
`model_ops_round_trip`. A failure is shrunk to `target/qa/model-<seed>.walk`; replay with
`MEZZOTINT_MODEL_REPLAY=<file>`, trace with `MEZZOTINT_MODEL_TRACE=1`. Decide first whether the app or the model is
wrong: the model encodes M13/M15/M19's rules (undo dropped on lock, hidden means nowhere).

## Walkthroughs (`tools/qa/walk.sh`, `walk.py`, `tools/qa/walks/*.walk`) (hand)

The real release window (`--features test-support`) under Xvfb with lavapipe and xdotool; on a Mac it runs in
`tools/smoke/linux.sh walk`'s container. `mise run walk -- <task>` (no task: all). Scripts name controls, never
coordinates: the window answers `where <id>` over its socket (`qa::socket`, only with `MEZZOTINT_QA_SOCKET` in a
test-support build; `qa_socket_absent_in_release`).

- The language (`src/qa/steps.rs`, `walk_dsl_parses`): `open <fixture>` (`plain`, `fresh`, `keyed`, `none`),
  `click` / `right-click <id | menu:<row> | label:<name>>`, `key <xdotool keys>`, `type <text>`, `wait`, `expect`,
  `expect-not`, `pick <empty|library>`, `shot`, `note` (what a newcomer is trying to do), `stall` (where they'd
  stall).
- **Output**: `target/qa/<task>-<stamp>/report.md` (a row per step: clicks and keys so far, time, the PNG, the
  app's warnings), `NN-<step>.png`, `app.log`, `counts.json`; `target/qa/summary-<stamp>.md`.
- **Reading a report**: look at every PNG in order as the newcomer in the `note` lines would. Add a "Where it
  stalls" section judged against the gpui-kit design guides: the next step not visible, a label that doesn't
  promise what happens, feedback missing after a click, a dead end.

## Click budgets (`tools/qa/budgets.toml`, `tests/qa/budgets.rs`) (CI)

The same `.walk` scripts interpreted in the harness, counting clicks and keys (a `type` is one key, `pick` one
click). `click_budgets_hold` fails a task over its budget and prints a note when one is under (lower it);
`every_walk_has_a_budget`, `keys_translate`. A budget change is a reviewed diff with a reason in the commit. A new
user task gets a `.walk` and a budget row.

## Accessibility (`tests/qa/a11y.rs`, `focus_visible` in `tests/smoke.rs`) (CI)

Read from GPUI's accessibility snapshot (what AccessKit gets): `every_control_named` (role and a non-empty name; an
icon button's name is its registry label), `tab_reaches_everything` (Tab/Shift-Tab alone reach every noted control
on every route; `NOT_TAB_STOPS` lists the exceptions with reasons), `palette_field_named`,
`focus_visible` (a ring of at least 2 px at 3:1 around the focused control), `overlays_hold_navigation_keys`. A live
screen-reader pass is by hand: `tools/qa/charters/screen-reader.md`.

## Contrast (`src/look/contrast.rs`) (CI)

`theme_contrast_light`, `theme_contrast_dark`, `viewer_constants_contrast`: every `CONTRAST_PAIRS` text/background
token pair in `assets/theme.json` at WCAG AA (4.5:1 text, 3:1 large text, borders and focus rings), and `look.rs`'s
viewer constants on the viewer's dark. A new token pair a view draws joins `CONTRAST_PAIRS`; a failing one gets the
smallest colour change that passes (re-approve the screens, add a `WHATS_NEW` line).

## Reachability (`tests/qa/reach.rs`) (CI, slow set)

`everything_in_palette`: every registry id is in `palette::available` where it applies, or in
`palette::NOT_LISTED` with a reason. `nothing_buried_*` (library, picking, picking_more, downloads, settings,
screens, duplicates): a breadth-first search over noted controls from each screen in `ActionDef.applies` finds
every action within `N` = 3 clicks (or 2 and a key); one deeper fails unless in `BURIED_OK` with a reason. 100-225 s
each, so `quick` and pre-push leave them out. A new action fills `applies`; a buried one moves up a level (a More
menu row, a right-click row) rather than joining `BURIED_OK`.

## Copy lint (`tests/qa/copy.rs`) (CI)

Every registry label and description, every noted control's label, Help's titles and bodies, `WHATS_NEW`:
`copy_sentence_case` (`PROPER` keeps capitals), `copy_ellipsis_for_dialogs` (an action with
`ActionDef::opens_dialog` ends in `…`, never `...`; one that acts at once doesn't), `copy_verb_first` (`VERBS`, or
a noun in `NOUN_OK` with its reason), `copy_no_banned_words` (`BANNED`: set aside, purge, invalid, abort, please,
just, e.g., config, directory, "!" and more, each with its replacement; `ALLOWED` names place and reason),
`copy_one_word_per_thing` (`SYNONYMS`: picture, gallery, Trash, star, folder). **It does not read** error strings
built at runtime (search errors, job errors, toasts): read those by eye in screenshots. A renamed label updates
its Help topic and `WHATS_NEW` (`named_labels_on_screen` must stay green).

## Fault tests (CI; one by hand)

- Core `tests/faults.rs`: the `fsio` seam (`crates/mezzotint-core/src/fsio.rs`, every library create, write,
  rename and link; `fsio_is_the_only_writer`, `fsio_faults_test_only`) injects ENOSPC, EIO, slow and vanishing
  files; real `chmod 0555` for read-only (skipped as root); damaged sealed files; the fake site's `Fault`s (drop,
  stall, trickle, reset mid-body, 5xx with Retry-After, garbage). The rule: a clear error, nothing lost, no
  half-written file, the library still opens.
- App `tests/qa/faults.rs`: `full_disk_shows_banner_not_panic`, `read_only_library_opens_read_only_or_refuses`,
  `sealed_damage_shows_error_screen`, `slow_disk_keeps_frames_under_budget`, `network_drop_on_downloads_screen`,
  backup, import and export io errors. Their messages must be plain words (`io_words_are_plain`).
- A real tmpfs full disk (the seam mapped to the real errno) is a by-hand idea (owner answer 10), not built yet.

## Fuzzing (`fuzz/`, `mise run fuzz`) (by hand, or CI's fuzz workflow started by hand)

`mise run fuzz -- <target> [seconds]`: `query_parse`, `query_sql`, `site_def`, `plugin_manifest`, `rules`,
`meta`, `decoder_output`, `sealed_open`, `send_parse`, `theme_import`. Nightly and cargo-fuzz from rustup / `cargo install`, never
`mise.toml`. A crash: its minimised input goes into `fuzz/seeds/<target>/` with the fix, and
`fuzz_corpus_replays` (stable, CI) keeps it.

## Usage diary (`src/diary.rs`, `tools/qa/diary.sh`) (dev builds, hand)

`cargo run -p mezzotint-app --features diary` with `MEZZOTINT_DIARY=1`: registry action ids, how they started
(click, key, palette), screen and dialog kinds, undos, Esc and gaps, in `$XDG_STATE_HOME/stillroom/diary/`
(`~/Library/Logs/Mezzotint/diary/` on macOS). Never library text. `tools/qa/diary.sh` (needs `jq`) summarises: the
most-undone actions and dialogs closed without acting are charters waiting to be written.

## Smoke screens (`tests/smoke.rs`, `mise run smoke`) (CI / hand)

Every screen rendered offscreen, light and dark, compared with `tests/screens/<os>/`; `mise run screens` on a Mac,
`-- update` to approve. They are the heuristic review's input. `mise run smoke` is the real window under Xvfb
(`target/smoke/x-*.png`).

## The slow set

Tests over 20 s alone (`qa::reach::nothing_buried_*`, `fast_memory_is_flat`, `strip_memory_bounded`,
`download_e2e::*`) are left out of `mise run quick` and pre-push, and run in `check` and CI. A new QA test that
takes more than 20 s joins that list in `.config/nextest.toml` and `tools/quick.sh`.
