# Agent skills

Project skills that every Claude Code session and agent in this repository can load. The upstream ones were copied
unchanged on 2026-12-09 (their first commit here); update them by copying again, never by editing them here.
`mezzotint-qa` and `mezzotint-polish` are this project's own and are edited here.

| Skill | Source | Licence | Load it for |
|---|---|---|---|
| `gpui-kit` | [longbridge/gpui-kit](https://github.com/longbridge/gpui-kit) `skills/gpui-kit`, commit `ae40691abc` | Apache-2.0 | GPUI and gpui-kit code: components, state, actions, focus, overlays, async, tests |
| `gpui-kit-design-guides` | same repository, `skills/gpui-kit-design-guides` | Apache-2.0 | Any screen, layout, copy or UI review |
| `gpui-test` | [zed-industries/zed](https://github.com/zed-industries/zed) `.agents/skills/gpui-test`, commit `e09d1f018f` | GPL-3.0 / Apache-2.0 (Zed's) | Writing or debugging `#[gpui_kit::test]` tests: seeds, iterations, parked tasks |
| `mezzotint-qa` | this repository (M32); session method adapted from [petrkindlmann/qa-skills](https://github.com/petrkindlmann/qa-skills) `exploratory-testing` | GPL-3.0-or-later; the adapted method MIT (`LICENSE-exploratory-testing`) | Checking or reviewing screens, reading a failing QA tool (crawler, monkey, budgets, a11y, copy lint), the heuristic review before a merge, triaging findings |
| `gpui-bench` | same repository, `.agents/skills/gpui-bench` | GPL-3.0 / Apache-2.0 (Zed's) | Benchmarks and frame-time work (`gpui::bench`, `BenchAppContext`; in our gpui-pre snapshot) |
| `mezzotint-polish` | this repository; ideas from the web's design-engineering checklists (Jakub Krehel's "make interfaces feel better"), rewritten for GPUI | GPL-3.0-or-later | A polish pass, restyling a screen, adding motion, reviewing a screen for craft |

Version caveats:

- The gpui-kit skills follow gpui-kit's main branch; Mezzotint pins gpui-kit 0.11.0. When a guide names an API that
  doesn't compile here, the pinned crate wins.
- The Zed skills are written for Zed's own workspace (its crate paths, `script/`, CI). Mezzotint tests use
  `#[gpui_kit::test]`, the same macro re-exported, and its GPUI is the gpui-pre snapshot of zed@f126950.
- Mezzotint's own rules (CLAUDE.md, the ADRs) take precedence over any guide here.
