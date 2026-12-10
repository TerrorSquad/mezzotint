# 0021. Make it yours: themes from a file, any accent colour, a second font

- Date: 2026-12-01
- Status: Accepted

## Amended 2026-12-10

- **No second font.** `appearance.titleFont`, Settings' **Titles and numbers** and `chrome::title_font` are removed:
  titles, counts and figures use the interface's Font. A `prefs.json` that still holds `titleFont` opens; the key is
  passed over.

## Context

ADR 0006 gave Mezzotint two themes of its own (`assets/theme.json`), ten accents set over them and a choice of font.
Milestone 22 lets the owner bring a theme file, share theirs, pick any accent colour and set a second font for
titles and numbers. A theme file comes from anywhere, so it is untrusted input; an encrypted library keeps nothing
plain on disk; and the viewer is a darkroom whatever the theme.

## Decision

- **gpui-kit's own schema only.** A theme file is a `ThemeSet`, as `assets/theme.json` is. Importing Zed or Fleet
  themes (what WEEP and zex do) is left for later: it needs a mapping table per editor.
- **Checked whole, first.** `themes::check` reads the file (refused above 256 KiB before it is read whole; a pipe
  or folder is never opened) and checks all of it before anything is kept or drawn: one or two themes, at most one
  per mode, names of 1 to 60 characters without control characters, every colour through gpui-kit's
  `try_parse_color` (and every part of it in 0..=1, so "red/NaN" is refused), `font.size` 10 to 24. The first problem
  is the error; a refused file changes nothing.
- **Only colours, fonts and names come in.** An import keeps each theme's name, mode, colours, `font.family` and
  `font.size`; the radius, shadows, code highlighting, mono font and unknown keys are counted ("3 settings this
  version doesn't use") and dropped. The text size stays the owner's **Text size** (the file's `font.size` is checked,
  not applied); the file's `font.family` is used only when it is installed and draws Latin text, and the owner's
  **Font** goes over it.
- **Kept in a sealed own file.** Imports live in `<data>/stillroom/themes.json` (`{"themes": [{"id", "name",
  "set"}]}`), written through `update_own_json` (sealed with a key, other keys kept), an `OWN_FILES` row so an
  Encrypt seals it and Verify reports a plain one. Each entry is checked again by the same checker when read; one
  that doesn't pass is left out (and left in the file). At most 20; a name Mezzotint's own or another import has gets
  " 2". It goes into backups with the other own files. The choice is `appearance.themeId` in `prefs.json`; an id
  that's gone is Mezzotint's own.
- **Export is a plain file where the owner says.** **Export…** writes the look (Mezzotint's pair or the imported
  one, with the accent, the font and the text size in) to the one path picked, atomically and plain: colours and
  fonts are not library data. It is the third write outside the data folder, beside backup and export.
- **One accent over any theme.** The accent (preset or custom) goes over whichever theme is drawn, as it goes over
  Mezzotint's own; export writes it into the file, so a round trip draws the same colours. A custom accent is one
  colour (`appearance.accentCustom`, "#rrggbb", cleared by picking a preset): the fill as picked, the text on it
  white or ink, whichever contrasts more, or black when neither holds 4.5:1. A fill under 3:1 on the window's
  background is allowed with a note ("This colour may be hard to see"). In dark mode (the viewer's stage too) a fill
  under 3:1 on the stage is lightened toward white until it holds it. The picker's opacity is dropped: always opaque.
- **Gradients are refused.** gpui-kit reads its colour tokens as backgrounds too (`linear-gradient(...)`); a theme
  file's colours must be plain colours, so such a file is refused as a bad colour.
- **Export stays outside the library.** Export theme refuses a path inside the data or galleries folder (the same
  check as a gallery export), and `themes.json` is changed only while it is whole: a damaged file is an error.
- **A second font for titles and numbers.** `appearance.titleFont`: toolbar and section titles, the toolbar's count
  and Statistics' figures (`chrome::title_font`). Resolved once per `apply`, never per frame.
- **The viewer stays dark.** The stage, its panels and the slideshow popover keep `look.rs`'s constants; themes and
  accents never reach them (the stage's accent is the dark-mode one).
- **Toolbars, the sidebar and the start screen are prefs, drawn from pure tables** (`customise.rs`). Each toolbar's
  action buttons are a list of registry ids (`toolbars` in `prefs.json`; none saved is today's); what is not on the bar
  is in its More menu. Ids this version doesn't know stay on disk and are ignored when drawn. The caps (`max_buttons`)
  are what fits 1024 px at Larger text (`toolbar_fits_full`). The viewer's slideshow speed and M21's View menu are
  fixed controls that follow Play (or lead without it); M21's viewer actions (turn, mirror, the reading modes, the
  animation's frames) and M19's Copy picture are choices, not defaults. An action with no key context is bound as deep as a text
  field and later, so it may not hold a field's editing keys (Backspace, Enter, the arrows...).
- **The sidebar's sections have stable ids** (`SECTIONS`); a hidden row's screen stays reachable by its key and the
  palette. Galleries, Help and Settings always show, and so do M19's Safe mode switch and its "hidden galleries
  shown" chip with Hide again (ADR 0019): they are a privacy state, so they are fixed above the foot rather than a
  `SECTIONS` id the owner could hide (a ruling at the rebase onto M19, over the plan's "give it a `SECTIONS` id").
  The start screen is a top-level screen only (never a gallery), so no folder name is saved.
- **Field keys come from the keymap.** Every keystroke gpui-kit binds in its text fields (`Input`: Ctrl-A, Ctrl-C,
  Ctrl-Z, Ctrl-Left, Esc...) is read once at start (`learn_field_keys`), and no action without a context may hold
  one, in capture or in a hand-edited `prefs.json`. The sidebar is drawn no wider than leaves the main area
  `MAIN_MIN_REM`, so the bars fit whatever width is saved; a gallery's bar has no room for the owner's buttons, so
  its sort reads in full and **Export gallery…** is in its More menu.
- **Grid layouts keep one row height.** Squares, own shape (the whole picture in a square cell) and justified rows
  (`grid_layout.rs`): every layout is rows of one height, so the grid stays a `uniform_list` and the 50k frame budget
  holds; a justified row is widened to the width by at most `MAX_STRETCH` with each tile cropped a little (cover),
  never by a taller row; a row that would need more is left ragged, the last one unwidened. The packing runs off the
  UI thread and is cached by the list, width, size and layout; until it lands the rows drawn last (or squares) draw.
  The pointer, the drag box and a drag to reorder read the same rows (`Flow`). Picture grids only: Galleries keeps
  its cards.
- **Each gallery's own view is a sealed own file.** `<data>/stillroom/views.json` (`{"galleries":{"<folder>":{"sort",
  "size","layout"}}}`), written through `update_own_json` off the UI thread, one write at a time; core keeps the words
  and the window reads one it doesn't know as the default. Not an `Edit` (no undo): a view setting. An `OWN_FILES`
  row seals it on Encrypt and a `FOLDER_REFS` row (`["galleries", "*key"]`) renames its keys with the folders;
  a trashed gallery's entry stays (a restore brings its view back) and the 30-day purge forgets it. Outside a gallery the View menu changes the defaults
  (`appearance.thumbSize`, `appearance.layout`); the sort there isn't remembered.

- **Keys are overrides of the registry, saved by action id.** `prefs.json` `keys` maps an action id to its keys
  (`secondary-` is the platform modifier); no entry is the default. `actions::rebind` binds the whole table again
  with the overrides, masking each replaced default with `Unbind` for that action alone (a `NoAction` would also hide
  an outer context's binding of the key, such as the viewer's around the strip's); an action's override replaces all
  its keys. Capture refuses the keys text fields use for an action that works everywhere (read from the keymap, see
  below) and Escape; the app's own keys (quick-hide's, the panic key and the reveal key, `actions::APP_KEYS`) are
  never an override's, and while a row waits they end the capture and reach their action, so the window hides on the
  first press. The panic and reveal keys' rows are read-only, like quick-hide's (`actions::is_fixed`), so a key let
  through always reaches its own action. A click outside the row ends a capture too. Clashes count contexts active at
  once: the grids' shared `Grid`, and the strip inside the viewer. A
  clash is shown with **Use here instead**, never applied silently. Hand-edited entries get the same checks; unknown
  ids and keys stay on disk. A lock or close puts the defaults back with the rest of the window's state.
- **A view's packing never outlives its list.** Justified rows are packed off the UI thread; a result lands only for
  the generation still shown (`pack_accepted`), `shown_gen` moves only when the shown pictures or their shapes did,
  so a star click or a refocus keeps the rows drawn. The 30-day purge forgets a purged gallery's `views.json` entry
  with its labels.

## Consequences

- A theme made for a later gpui-kit imports with its unknown keys counted rather than refused.
- A theme with one mode replaces that mode only; using it switches **Light or dark** to its mode so it shows.
- The mode control is now **Light or dark**; **Theme** names the colour set.
