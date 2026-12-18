---
name: mezzotint-polish
description: >-
  The small details that make Mezzotint's window look made with care, in GPUI terms: matched corner radii, a faint
  edge round pictures, borders against shadows, tabular figures, optical alignment, motion that explains a change,
  hit areas, and the macOS-only touches (frosted sidebar, unified title bar). Load it for a polish or "make it look
  better" pass, when restyling a screen, when adding a transition or animation, and when reviewing a screen for
  craft rather than for rules ("does this look good?", "polish the Downloads screen", "why does this feel off?").
  The rules themselves are gpui-kit-design-guides (read it too); checking screens with the QA tools is
  mezzotint-qa.
---

# Mezzotint polish

A pass over the details people feel before they can name them. The Design Guides (`gpui-kit-design-guides`) are
the law; CLAUDE.md wins over both. This skill is the checklist of craft on top, translated for GPUI and for this
repository's constraints. The ideas come from the web's design-engineering checklists (Jakub Krehel's "make
interfaces feel better" among them), rewritten here: most of their CSS has no GPUI equivalent, and what does is
named below.

## Where the look lives

- `warmth.rs`: the warm look, Mezzotint's default chrome, and every polish constant (glows, radii, the picture
  edge, motion durations, the frosted sidebar). **Flat look** (`warmth::flat(cx)`) must turn each touch into the
  plain chrome: a new touch gets a flat branch and a line in `docs/guide/appearance.md`'s Flat look item.
- `look.rs`: `Metrics` (sizes, density, zoom), the viewer's always-dark constants, contrast.
- `chrome.rs`: the shared toolbar, buttons, empty states, `tabular()`, `UNIFIED` / `drag_area` (the macOS title bar).
- `assets/theme.json`: the colours. No hex at a call site; a missing role is a theme token, not a literal.

## The checklist

Run each item over the screen. Report only what changed (see Output).

1. **Corners nest.** An inner rounded shape inside an outer one: `inner ≈ max(0, outer − gap)`. With a large gap the
   inner one is its own surface with its own tier. Use the named radii (`warmth::CARD_RADIUS`, `DIALOG_RADIUS`,
   `list_radius(flat, inset, theme)`, `chrome::NAV_RADIUS`, theme tiers), never a new number. GPUI doesn't clip
   children to a rounded parent: give the child its own radius or `overflow_hidden`.
2. **Pictures keep their edge.** A picture on a surface gets the faint neutral edge, `warmth::picture_edge(cx)`
   (foreground at `EDGE`, none when flat): neutral, never the accent. In the picture grid and gallery cards it rides
   on a border the tile already has: an extra element per tile measurably slows the 50k grid.
3. **Borders separate, shadows stack.** A hairline for regions and focus, on the boundary's owner only (two neighbours
   never both draw it). A shadow only for something above something else: popover, menu, dialog, toast. Never on a
   card in a grid, never to mean "important".
4. **Numbers that change keep their width.** Counts, progress, sizes, times: `.font_features(chrome::tabular())` on
   the element or a parent (the sidebar, the toolbar's count and the card meta have it). Prose doesn't need it.
5. **Optical before geometric.** Icons sit in fixed slots so labels don't move; play triangles, stars and arrows may
   need a 1-2 px nudge, written as a named constant with why. Labels at one level share a leading edge: a chevron
   or icon that would push one label off the spine goes to the trailing end (as the sidebar's Collections heading).
6. **One level, one look.** Siblings at the same level (sidebar group labels, section titles, row heights) share
   size, weight and colour. Two styles for one level is the commonest "feels off".
7. **Empty states have a picture.** `chrome::empty_state` frames its icon (`EmptyMediaVariant::Icon`); keep one
   primary action at most, the rest outline, and the welcome's primary wins (`chrome::welcome_up`).
8. **Text wraps where it should.** GPUI has no `text-wrap: balance`: one-line labels `truncate()` with a
   `min_w_0()` parent; a title that may wrap gets a `max_w` so lines stay even; fix an awkward break in the copy.
9. **Hit areas.** Icon buttons go through `chrome::action_button` / `chrome::button` (sized by the component, named
   for screen readers). A hand-built target is at least 40 px where the layout allows (the viewer's side arrows are
   40 px and `occlude()`); `xsmall` only in dense rows and headings.
10. **States are distinct.** Hover is a style refinement only (`.hover`, `.group_hover`): no per-tile state, no
    `cx.notify()`. Pressed via `.active(...)`; GPUI has no transform on a div, so no press-scale.

## Motion

Motion explains a change (a screen arriving, the viewer opening from its tile, a toast arriving); never ambient.

- Gate every transition with `warmth::transitions(cx)`: off under `reduce_motion()` and in test builds (unless a test
  sets `QaKnobs::moving`), so no screenshot catches one half-way.
- `with_animation((name, key), Animation::new(d).with_easing(ease_out_quint()), ...)`: the key is stable for one
  state and changes with it (the screen move counter, a toast's text hash). Interruption must not restart from an
  old endpoint.
- Durations are named in `warmth.rs` (`SCREEN_IN` 160 ms, `TOAST_IN` 260 ms, `ZOOM_IN` 280 ms). Enter: opacity from
  part-way plus a small rise; exit shorter and quieter than enter, or none.
- Never on grid tiles (CLAUDE.md). The viewer's motion runs on the executor's clock; nothing reads `Instant::now`.

## Platform touches

- macOS-only polish is a `const` from `cfg!(target_os = "macos")` (`warmth::FROSTED`, `chrome::UNIFIED`), so one code
  path builds everywhere and the Linux screens stay untouched. The guide page says which system has it.
- Anything the test platform can't do (moving the window, a system blur) is a no-op under
  `cfg!(feature = "test-support")`: the crawler presses everywhere and GPUI's test window panics on
  `start_window_move`.
- With `UNIFIED`, a bar's leading edge leaves `chrome::lights_room(cx)` for the traffic lights when no sidebar is
  under them, and only empty space drags (`chrome::drag_area`): never wrap a button in it.

## See it, don't guess

- The screens: `mise run screens` renders every screen, light and dark, in the Linux container and compares them with
  `tests/screens/linux/` (a `<name>.diff.png` beside each that changed, in `target/linux-<arch>/smoke/` or wherever
  its output says); `mise run screens -- update` approves. Read the PNGs of the screens you touched, both themes. On
  a Mac `--test smoke` natively has no renderer: it passes without drawing, and `target/smoke/` holds old files.
  A polish pass lists the screens it expects to change.
- The real window: `mise run app` (quit any running Mezzotint first, or the launch hands off to it). The Flat look
  switch and macOS's Reduce motion show the plain and still versions.
- Check contrast after any colour change: `CONTRAST_PAIRS` and `look::contrast` hold AA.

## Output

A table of what changed, one row a principle, with the file:

| Principle | Before | After |
|---|---|---|
| Tabular figures | sidebar count shifted as it ticked | `chrome::tabular()` on the sidebar (`app.rs`) |

Then the screens expected to change and what was checked by eye. Leave out principles that already held.
