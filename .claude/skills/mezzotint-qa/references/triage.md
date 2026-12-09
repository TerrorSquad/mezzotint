# Triage: every finding becomes one of three things

Decide in this order. Write the outcome next to the finding (in the review file or the session notes).

## 1. A failing test (preferred whenever a tool could have caught it)

- A crash, hang, Esc or undo failure, unreachable or unnamed control, banned word, contrast pair: add the case to
  the tool that should have caught it (a route, a `CONTRAST_PAIRS` row, a `BANNED` word, a regression test from a
  shrunk monkey walk), watch it fail, then fix.
- A behaviour bug on one screen: a `#[gpui_kit::test]` in the screen's test module that does the steps and asserts
  the right outcome.
- A small fix lands in the same branch, test first (`superpowers:test-driven-development`), with a `WHATS_NEW` line
  when users can see it and the Help topic updated when a label changes.
- Never "fix" a check by adding to an exemption list (`UNDO_EXEMPT`, `BURIED_OK`, `NOT_TAB_STOPS`, `ALLOWED`,
  `NOUN_OK`) unless the behaviour is right and the check can't see it; the reason goes in the entry.

## 2. A roadmap item (a design change, or too big for the branch)

- One line in `drafting-table/mezzotint/roadmap.md` under the milestone that owns the area: M31 (Fresh eyes) for first use, copy,
  navigation, explaining things; the screen's own milestone otherwise. Say what is wrong, where, the severity and
  the review it came from: `- Toolbar title squeezed at zoom ("Gall…") while the count stays (sev 3, review
  2026-12-17).`
- Severity 4 never waits on a roadmap line when it is privacy or data loss: fix it now.

## 3. An upstream issue (the cause is in a dependency)

- Confirm it is upstream first (`upstream-triage` skill): reproduce with gpui-kit's or GPUI's own example, not
  Mezzotint code.
- Look for an existing issue before filing:
  `gh search issues --repo longbridge/gpui-kit "<words>"` (and `zed-industries/zed` for GPUI). Comment on an
  existing one instead of filing a duplicate.
- File with `gh issue create --repo <owner/repo>`: a minimal repro in the library's own terms, versions (gpui-kit
  0.11.0, the gpui-pre snapshot), what you expected. **No private paths, library names, gallery titles, addresses
  or screenshots of the owner's library**; screenshots only from the fixtures or the demo library. The owner files
  it if the repo is private or the issue needs their account; then hand them the text.
- Add a roadmap line pointing at the issue if Mezzotint needs a workaround meanwhile.

## Severity reminder

0 none · 1 cosmetic · 2 minor · 3 major (triaged before merge) · 4 catastrophe (privacy, data loss, dead end; fixed
before release). The heuristic review is advisory: 3-4 must be triaged before a milestone merges, not necessarily
fixed.
