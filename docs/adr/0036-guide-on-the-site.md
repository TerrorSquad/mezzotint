# 0036. The guide and What's new live on the website

- Date: 2026-12-10
- Status: Accepted
- Amends: [0026](0026-install-anywhere.md) (the places the window opens a browser), and the Help rules of milestone 12
  ("Help links never leave the app", "every user-visible change gets a `WHATS_NEW` line and updates its Help topic")

## Context

Help was Rust: about 2,900 lines of topics with Markdown bodies in `help.rs`, a Help screen with its own search, a
`WHATS_NEW` table, and some 2,400 lines of tests holding the prose to the screens (every bold label drawn, every
Show me ringed, every link resolving). Each user-visible change meant editing Rust prose and rebuilding the app, and
the guards that kept the prose honest were among the slowest tests. The owner asked to move the prose to the website,
as editors such as Zed and VS Code do: a short card in the app after an update, and the full notes and guide online.

## Decision

- **The guide is Markdown** in `docs/guide/*.md` (`index.md` and a page per area). `tools/site.py`, a small
  standard-library script, builds `site/guide/*.html` in the site's look, and `site/whats-new.html` from
  `CHANGELOG.md` (newest first, an anchor per version). The guide pages are committed and `--check` fails when they
  are stale; What's new is built by the Pages workflow, since release-please changes the changelog in its own pull
  request.
- **One opener:** `site::open(page)` opens `https://terrorsquad.github.io/mezzotint/` plus a page from `site::GUIDE`
  (checked against `docs/guide/`, `guide_links_exist`), or `whats-new` with a version anchor. It opens on a click
  only, never under quick-hide's cover or while locked, and nothing else in the window builds a guide address
  (`site_prefix_pinned`). This is the third place the window opens a browser, after Open the source page and About's
  **Release notes**.
- **Where Help goes:** Help in the sidebar, the ☰ menu, the palette and F1 open the guide's index; each `?` by a
  section heading and each **Learn more** opens its page. A label the guide bolds is drawn somewhere in the window
  (`guide_labels_exist`).
- **The update card:** when the running version is newer than `prefs.json` `lastVersion` (which replaces
  `whatsNewSeen`), Galleries shows "Updated to <version>" with **What's new** (that version's notes on the site) and
  **Dismiss**; either records the version. Not on a first run (the welcome shows; the version is recorded), not after
  a downgrade, never under the cover or while locked.
- **What stays in the app:** the keyboard cheat-sheet (made from the action registry), the guided tours (now listed
  on a Tours card from **Take a tour…**) and Show me's ring, which tours, Search settings and the verify banner use.
- **What went:** the Help screen, its topics, search and links, `WHATS_NEW` and its "unseen" maths, the palette's
  help topics and Settings rows, the `app.show_me` action, the Locked screen's "Forgot your passphrase?" link (the
  opener refuses while locked), and every test that only held the prose.
- **The new rule:** a user-visible change updates its guide page in Markdown; the changelog is What's new.

## Consequences

- Less Rust to build and read: the prose is edited and reviewed as Markdown, with no rebuild of the app.
- The guide needs a network and a browser, and it describes the newest release, not necessarily the one installed.
  The cheat-sheet and the tours stay offline.
- Labels are held loosely: `guide_labels_exist` finds each bold label in the source, not on its screen. A renamed
  control still fails it; a label moved to another screen doesn't.
- The metainfo's newest release is checked against the changelog's newest heading
  (`metainfo_releases_match_changelog`) instead of What's new's date.
