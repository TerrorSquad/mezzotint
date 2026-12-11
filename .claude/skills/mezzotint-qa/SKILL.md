---
name: mezzotint-qa
description: >-
  QA for the Mezzotint window: running and reading M32's tools (crawler, monkey, model tests, walkthroughs, click
  budgets, accessibility, reachability, copy lint, fault tests, fuzzing, usage diary, contrast), exploratory
  charters per user task, desktop heuristics, the heuristic review of screenshots, and triage of what is found.
  Load it when asked to check, test, explore, review or QA a screen or a milestone's UI ("check the Rules screen",
  "review M26's screens", "is this screen usable"), when one of those tools fails or prints something to read
  ("a monkey seed failed", "crawl_settings fails", "click_budgets_hold says over budget", "nothing_buried lists
  an action"), before a milestone merges (the heuristic review), or when deciding what to do with a usability
  finding. Not for writing ordinary feature tests (gpui-test) or the design rules themselves
  (gpui-kit-design-guides, which this skill uses).
---

# Mezzotint QA

Mezzotint checks its window from the outside with deterministic tools (M32), and with judgement where tools
can't: exploratory sessions and a heuristic review. This skill says which to reach for, how to read what they
print, and what every finding must become.

The one rule: **a finding is not done until it is a failing test, a roadmap line, or an upstream issue**
(`references/triage.md`). A note in a chat is not a finding.

## Pick the job

| You were asked to... | Do this |
|---|---|
| Fix a failing QA test | `references/tools.md`, the tool's section: what it checks, how to rerun one case, the exemption lists and when an entry is honest |
| Check one screen ("check the Rules screen") | Run its tests (below), then one exploratory session with the screen's charter (`references/charters.md`), then triage |
| Review a milestone's screens, or "before merge" | The heuristic review (below and `references/heuristics.md`), then triage every severity 3-4 finding |
| Judge a usability report or an idea | Score it (severity 0-4), then triage |
| Explore without a target | A charter from `references/charters.md`, 45-90 minutes, session notes |

## Running a screen's checks (the fast loop)

All harness tools live in the app's `it` binary; filter by name. Build through `mise exec --`.

```sh
mise exec -- cargo nextest run -p mezzotint-app --test it -E 'test(/qa::/)'           # every QA test (slow set too)
mise exec -- cargo nextest run -p mezzotint-app --test it -E 'test(crawl_settings)'   # one crawler group
mise exec -- cargo nextest run -p mezzotint-app --test smoke                          # screens vs approved PNGs
mise run monkey -- --seeds 5 --steps 500                                              # by hand, longer walks
mise run walk -- download-gallery                                                     # the real window, Linux/Xvfb
```

For a new or changed screen the minimum is: `routes_cover_every_screen`, its `crawl_*` group (below),
`every_clickable_noted`, `every_control_named`, `tab_reaches_everything`, the `copy_*` tests, `click_budgets_hold`
for its task, and the smoke shots (light and dark). Add `nothing_buried_<group>` (slow, 100-225 s) when an action
was added or moved. The tools, their outputs and their exemption lists: `references/tools.md`.

| Screen | Crawl group | Reach group | Walk / budget |
|---|---|---|---|
| Galleries, collections, smart folders, search, Trash, Statistics, Duplicates | `crawl_galleries` (an empty library: `crawl_empty_library`) | `nothing_buried_library`, `_picking`, `_picking_more` | tag-gallery, add-to-collection, undo-trash, restore-trash, find-by-tag, search-picture, hide-reveal |
| A gallery, Starred, the viewer, Play, look search, a picture search | `crawl_viewer`, `crawl_search` | `nothing_buried_library` | rate-picture, slideshow |
| Settings pages | `crawl_settings`, `crawl_settings_more` | `nothing_buried_settings` | backup, lock-unlock, lock-now, import-zed-theme, start-over, start-over-confirm |
| Downloads, Sites, the definition editor, Find, Watching | `crawl_downloads` | `nothing_buried_downloads` | download-gallery, failed-download |
| Import, Rules, Plugins | `crawl_plugins_rules` (their dialogs: `crawl_dialogs`) | `nothing_buried_screens` | install-plugin, make-rule |
| The cheat-sheet; every dialog; tours; the ☰ menu (Linux) | `crawl_tours`; `crawl_dialogs` | `nothing_buried_screens`, `_duplicates` | close-dialogs, take-tour, linux-menu |
| Locked, Key needed, Converting, first start | `crawl_encrypted_library`, `crawl_closed` | none | first-library, first-start, switch-library, lock-unlock, lock-now |

If unsure, `grep -n '<Screen variant>' crates/mezzotint-app/tests/qa/crawl.rs` shows the route's group.

## Exploratory sessions (session-based, after SBTM)

1. **Charter**: one line, "Explore <target> with <resources> to discover <information>". Take one from
   `references/charters.md` (one per user task, matching `tools/qa/walks/*.walk`) or write one in that shape.
2. **Time box**: 45-90 minutes. Set up the fixture the charter names (the demo library, `tools/demo-library.sh`;
   a keyed library; the fake site, `cargo run -p mezzotint-fake-site --example serve`).
3. **Work the charter through the desktop heuristics** (`references/heuristics.md`, "Desktop heuristics"): keyboard
   reach, Esc, undo, empty/error/loading states, cover/lock/panic, zoom and Larger text at 1024 px, light and dark,
   both systems' menus.
4. **Notes as you go**, in the session sheet's shape (`references/charters.md`, "Session notes"): what you did, what
   you saw, bugs, questions, what you didn't get to.
5. **Debrief**: each bug and issue gets a severity and goes through triage. Then ask "could a tool have caught
   this?" If yes, the failing test is the triage outcome, not a roadmap line.

An agent can't drive the live window on a Mac; it explores through the walkthrough driver (a new `.walk` script,
`mise run walk`) and its screenshots, or through the harness (a test that opens the screen and reads
`qa::controls`), and says which in its notes.

## The heuristic review (before each milestone merges)

Advisory (owner answer 9): not a CI gate, but **every severity 3-4 finding is triaged before the merge**.

1. **Get current screenshots.** Review the approved Linux shots, `crates/mezzotint-app/tests/screens/linux/`
   (`<name>.png` light, `<name>-dark.png` dark), on any system: they are what CI compares. `mise run screens --
   update` (a Mac, in a container) or the smoke test on Linux refreshes them; `mise run smoke` writes
   `target/smoke/x-*.png`; walkthrough reports are in `target/qa/<task>-<stamp>/`. **Stale?** Compare
   `git log -1 -- crates/mezzotint-app/tests/screens/linux` with the branch's commits touching labels
   (`actions.rs`, views) or `assets/theme.json`; if newer ones exist, say the shots are stale and name
   what they miss, and read labels from the code.
2. **Load `gpui-kit-design-guides`** and read its "Design review checklist" and "Interface language" sections.
3. **Look at every light shot of the screens in scope** (a milestone's new or changed ones; the whole set for a
   full review) **and the dark twin of each kind** (grid, viewer, settings page, list screen, dialog, centred card).
   Contact sheets help: 4 shots per image at ~760 px wide is readable (Pillow in `python3`, no ImageMagick needed).
4. **Score each screen** 0-4 against Nielsen's ten heuristics (`references/heuristics.md`, with Mezzotint examples)
   and note any guide section it breaks. Only write down problems (scores 1-4), each with evidence: the screenshot
   file and what in it.
5. **Rank** by severity, then by how many screens or tasks it touches.
6. **Write** `drafting-table/mezzotint/qa/review-<date>.md` (when asked for findings only, give the same table in the reply instead): the ranked table (severity, screen, heuristic or guide section, evidence,
   suggested fix), a note on what the shots can't show (focus, motion, timing), then the triage of each 3-4.
7. **Triage** (`references/triage.md`): small 3-4 fixes now (small: one place, under ~30 lines with its test, no
   design question), each with a test; the rest a line each in
   `drafting-table/mezzotint/roadmap.md` (the milestone that owns the area; M31 for first-use and copy). Severity 1-2 stay in the
   review file unless they are one-line fixes. If `gpui-kit-design-guides` can't load, review against Nielsen alone
   and say so.

## Severity (Nielsen's scale)

| | Meaning | Before merge |
|---|---|---|
| 0 | Not a usability problem | nothing |
| 1 | Cosmetic: fix if time allows | listed in the review |
| 2 | Minor: low priority | listed; fixed if one line |
| 3 | Major: people stall or get it wrong; high priority | triaged: fixed with a test, or a roadmap line |
| 4 | Catastrophe: data loss, a privacy leak, a dead end; fix before release | triaged; a privacy or data-loss one is fixed, not deferred |

Anything that breaks a CLAUDE.md rule (privacy, the cover, the library format, keys) is a 4 and a bug, whatever it
looks like.

## Credit

The session-based method (charters, time-boxed sessions, session notes, debriefs, "bugs found are the beginning")
is adapted from the `exploratory-testing` skill in
[petrkindlmann/qa-skills](https://github.com/petrkindlmann/qa-skills) (MIT, Copyright (c) 2026 Petr Kindlmann;
the notice is in `LICENSE-exploratory-testing`). Its text is not copied beyond short headings; the Mezzotint tools,
charters, heuristics and triage are this project's own. Nielsen's ten heuristics and severity scale are from
Jakob Nielsen (NN/g).
