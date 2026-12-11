# Charters per user task

One charter per user task, the same list as `tools/qa/walks/*.walk` and `tools/qa/budgets.toml` (plan decision
6). Shape: **Explore** target **with** resources **to discover** information. Each lists the risks worth a look;
the desktop heuristics (`heuristics.md`) apply to all of them. 45-90 minutes each; a charter that turns out bigger
splits into two.

Fixtures: the demo library (`tools/demo-library.sh`), the small fixture library
(`crates/mezzotint-core/tests/fixtures/`, plain and keyed), the fake site
(`cargo run -p mezzotint-fake-site --example serve`; `/g/<name>-<n>-<w>-<h>` galleries, `/organizer/<n>/<name>`
lists, `Site::fault` for a flaky one), an empty folder for a first library.

| Task (walk) | Charter | Look hard at |
|---|---|---|
| first-library | Explore the first start with an empty folder and an existing library to discover whether a newcomer knows what a library is and where to put it | the choose-folder card's words, Help reached from it, the welcome's keys, what happens with a folder that isn't a library |
| download-gallery | Explore Downloads with the fake site (good, 404, a partly failing gallery) to discover whether people know it worked, and why when it didn't | feedback after Download, where the gallery lands, the failed row's reason (not only counts), Retry |
| find-decide | Explore the Find screen with two favourites folders on the fake site (one stopped by a check) to discover whether people can decide gallery by gallery what to download | what starts ticked and why, the Show chips and words, the keyboard's ticks, the foot's count with filters on, Download leaving reads running, Esc back to Downloads |
| find-by-tag | Explore tag search and the filter bar with a tagged library to discover whether people can narrow to one tag without knowing the query syntax | the filter chips vs typed text, a typo'd field's error, an empty result's state |
| rate-picture | Explore stars and ratings in the viewer and grids to discover whether the two ideas (star, rating) are told apart | keys vs clicks, feedback in the viewer, the Starred screen afterwards |
| tag-gallery | Explore the tag editor for one gallery and many to discover how tags are added, removed and undone | Esc keeping typed chips, suggestions, undo of a many-gallery tag |
| add-to-collection | Explore collections from the menu, the picker and the sidebar to discover whether a gallery's place in several collections is clear | the picker's search, a new collection made mid-pick, removing |
| undo-trash | Explore Move to Trash and Undo with one and several galleries to discover whether a mistake is always recoverable | the undo toast, Ctrl+Z after leaving the screen, after a lock (undo dropped: is that said?) |
| restore-trash | Explore the Trash screen to discover whether people find what they threw away and know when it goes for good | the 30-day wording, restore into a renamed gallery, empty state |
| search-picture | Explore searching pictures (text, colour, look) with Search by look off and on to discover what each search promises | a look search with the model not fetched, Same colour's availability, result counts |
| slideshow | Explore the slideshow with speeds, orders, Ken Burns and reduced motion to discover whether it can be controlled and left without the mouse | Esc, the popover, the cover during play, pause on lock |
| backup | Explore Settings > Backup with an empty drive, a full one (fault test) and a restore to discover whether people trust the backup | Check the backup's result words, restore's "beside, never over" promise |
| lock-unlock | Explore auto-lock, Lock now and the panic key on a keyed library to discover whether locked always means nothing shows | the Locked card, typed key vs passphrase, Forgot your passphrase?, what survives a lock |
| lock-now | Explore Lock now from the palette and the Mezzotint menu on a keyed and a plain library to discover whether people can lock on purpose without the panic key's cover, pause and minimise | the palette's words, a plain library's answer (no lock, says why), the Locked card after |
| hide-reveal | Explore Hide, the reveal and Safe mode to discover whether a hidden gallery ever shows | search, Surprise me, Downloads rows ("Hidden gallery"), Duplicates, the passphrase prompt |
| switch-library | Explore Switch library… with a plain and a keyed second library to discover whether people know which library is open | the title, the remembered folder, a key needed on switch |
| install-plugin | Explore Plugins (directory, Install from file…, grants) with the sample plugin to discover whether people know what a plugin may do | the unsigned warning, each grant's words, Revoke |
| make-rule | Explore Rules (New rule…, Preview, Run now) to discover whether people can predict what a rule will do before it runs | the When/Match/Then wording, Preview, undo of a Run now |
| close-dialogs | Explore every dialog, chooser, menu and popover with Esc only to discover any surface Esc doesn't close or that loses focus | focus returning to the trigger, a dialog under the cover |
| start-over, start-over-confirm | Explore Start over with a keyed library and a shared thumbnails folder to discover anything it removes that isn't Mezzotint's | a custom `MEZZOTINT_THUMBS_DIR` holding another program's `.webp` files and another library's thumbnails, a link inside `<data>/mezzotint/` or the thumbnails folder, **Forget the key too** (key text, not the passphrase), the cover, the panic key and a lock during the dialog, what the next start offers (review 2026-12-02 found the shared-folder loss) |
| fold-sidebar | Explore folding the sidebar away (its foot's button, the View menu, the key) on every screen, at 1024 px and Larger text, to discover whether people find the way back and every toolbar still fits | the unfold button and ☰ leading each toolbar, F10's menu opening under them, the viewer's own `B`, Show me and a tour into a folded sidebar folding it back after, a restart opening folded, the keyboard staying on the switch |
| keep-bigger | Explore Keep all the bigger ones… (Duplicates' More menu, the likeness levels, the count, Move to Trash) with the `copies` fixture and a library where pictures share pairs, at 1024 px and Larger text, to discover whether people trust what the batch will move before they confirm | the count changing with the level, a picture two pairs share kept, same-size pairs left, one Ctrl+Z bringing the batch back, Esc and a click outside closing it with nothing moved |
| keep-duplicate | Explore Duplicates (the strip, ↑ ↓, the toolbar's choices, Compare) with the `copies` fixture and a library of thousands of pairs, at 1024 px and Larger text, to discover whether people can tell what they decided and get it back | the ✓ rows after Keep left / right / both and Not the same, Ctrl+Z and the toast's Undo clearing them, the toast never over a picture's details, the strip's focus ring, thumbnail blur in the strip |
| take-tour | Explore each tour (first look, downloading, privacy, organising) with the keyboard only, at 1024 px and Larger text, light and dark, to discover whether every step points at a control that is there and every way out returns where it began | the scrim (visible, takes clicks), the ring on a control off screen, the ☰ step on Linux only, Esc / Skip tour / the cover / a lock mid-tour, Back on the first step |

Screens without a task above (Duplicates, Statistics, Sites, the definition editor, Import, Export, Settings'
pages, Help) get a charter written the same way when they change: Explore <screen> with <its fixture> to
discover <what its main action promises and whether it keeps it>.

## Session notes

Write as you go, in this shape (in `target/qa/session-<task>-<date>.md`, or the review file when it is part of
one):

```
Charter:   Explore ... with ... to discover ...
Time box:  60 min, started 14:05      Fixture: demo library, light, 1024x700
Setup %:   10   Testing %: 70   Investigating bugs %: 20
Did:       (steps, short)
Saw:       (what happened, with screenshot names)
Bugs:      [sev] screen: what, steps to repeat
Issues:    [sev] questions, confusions, things that aren't bugs but slow people down
Not done:  what the time box didn't reach (the next charter)
```

## Tours (when a charter runs dry)

- **Keyboard tour**: the whole task without the pointer.
- **Bad-day tour**: a full disk, a dead site, a wrong key, a damaged file (the fault tests' set-ups).
- **Narrow tour**: 1024 px wide, Larger text, zoom 150 %.
- **Privacy tour**: quick-hide, the panic key and a lock at every step; anything of the library still visible is
  severity 4.
- **Return tour**: leave mid-task (another screen, a lock, quit) and come back: is the place kept, is it said?
