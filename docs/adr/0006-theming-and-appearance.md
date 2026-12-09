# 0006. Themes from one theme file plus an accent overlay, System by default, an always-dark viewer

- Date: 2026-11-29
- Status: Accepted

## Context

Until now the window used gpui-kit's stock light theme: no dark mode, no accent, and nothing that followed the
desktop. The owner asked for light and dark, an accent colour, text size, density, thumbnail size and a font choice,
applied live and remembered with the library. The look is in `drafting-table/stillroom/design/2026-11-29-visual-pass.md`.

## Decision

- **One theme file plus an accent overlay.** `crates/stillroom-app/assets/theme.json` holds two neutral themes, "Stillroom
  Light" and "Stillroom Dark", in gpui-kit's theme schema, embedded with `include_str!`. `look::apply` loads it once,
  switches the mode with `Theme::change`, then sets the accent's handful of keys (primary and its button, ring, link,
  slider, progress, caret, selection) with `Theme::update`, which is gpui-kit's documented order. Ten accents
  (libadwaita's nine and Graphite) are fixed values in `look.rs`. A generated colour system (Linear's LCH) was
  rejected: too much machinery for ten fixed accents.
- **System is the default theme** and follows the OS live through `Window::observe_window_appearance` (macOS, and
  Linux through the XDG portal's `color-scheme`). A desktop with no portal reports Light; the owner can pick Dark.
- **The viewer and slideshow are always dark**: a near-black neutral stage with fixed light chrome (named constants
  in `look.rs`), whatever the theme. Pictures read best on a neutral dark surround, the edges of light pictures stay
  visible, and the overlay scrims behave one way. The details panel and the slideshow popover follow it. The
  popover's Order and Transition dropdown lists still open in the app theme: gpui-kit's `Select` draws its list from
  the global theme and has no way to theme one popup.
- **No translucency.** GPUI can only blur the whole window background, which would show the desktop behind a private
  library. Every surface is opaque (`WindowBackgroundAppearance::Opaque`); elevation comes from opaque steps, borders
  and radii.
- **No bundled fonts.** The system UI font is the default. The Font setting lists the families GPUI's text system
  reports as installed. Bundling Inter would add megabytes and a licence for little gain.
- **Text size is the rem**, so it scales text and chrome together. Density and thumbnail size change grid geometry
  through pure functions (`Metrics`), so virtual lists keep fixed row heights and 50k grids stay O(visible).
- **Appearance lives in the sealed `prefs.json`**, under one `appearance` object of lowercase words, read field by
  field and leniently: a bad value costs only itself, and `Prefs::save` merges so other keys survive. Before a
  library opens, nothing sealed can be read, so the folder picker and Key needed follow the system with the default
  accent and size.
- **Hover is style-only** (`.hover` / `.group_hover` refinements), never per-tile state or a re-render. Blur's reveal
  stays the only per-tile hover state.

## Consequences

- A new themed key has to be added to both themes in `theme.json`; gpui-kit's defaults fill anything left out.
- View code takes colours from `cx.theme()` or `look.rs`'s viewer constants, never hex literals.
- A Dark-by-choice owner on a light desktop sees a light Key needed screen. Mirroring the theme to an unsealed file
  could fix that later.
- Left out, each easy to add: a custom accent picker, high-contrast themes, per-theme accents, a tile-backdrop
  setting, translucent sidebars on macOS, cursor hiding in full screen.
