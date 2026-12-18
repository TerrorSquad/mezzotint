# Appearance

On the Appearance page of Settings:

- **Theme**: Mezzotint's own, one that comes with it (Catppuccin, Gruvbox, One Dark Pro) or one you imported.
- **Light or dark**: light, dark, or following your computer.
- **Accent**: one of ten colours, or any colour from the last circle's picker. Text on it is white or dark,
  whichever reads better.
- **Text size** and **Font**. Ctrl+= and Ctrl+- zoom the whole window, Ctrl+0 resets it.
- **Flat look** (off by default) draws the window plainer: the selected row in the sidebar and Settings in a neutral
  fill rather than a soft glow of the accent, dialogs without the accent's band across their top, pictures without
  their faint edge, and on macOS a solid sidebar rather than one that lets what is behind the window show through,
  blurred.

The viewer stays dark whatever the theme.

On macOS the window has no separate title bar: its buttons sit at the top of the sidebar, and you move the window by
dragging an empty part of the toolbar (a double click zooms it, as your system settings say).

A new screen fades in, and a message rises into place at the foot of the window and fades away when its time is
up. Nothing moves while your system asks for reduced motion.

**Reset to defaults**, at the foot of Appearance, Browsing, Viewer & Slideshow, Privacy, Downloads, Search by look,
Desktop and Customise, puts that page back as a new library has it; its toast's **Undo** (or Ctrl+Z while it shows)
brings your values back. Imported themes, downloaded models and your keys stay.

## Themes

**Import…** under **Theme** reads a theme file (gpui-kit's, Mezzotint's own **Export…** and Zed's) and shows a
preview first; **Use** keeps it. A file that isn't a theme or has a colour it can't read is refused, and nothing
changes. Themes are only colours, fonts and names: they can't run anything. **Export…** writes the look you have now
to a file you name, outside the library. Mezzotint keeps up to 20 imported themes; **Remove** forgets the chosen one.

## Browsing

On the Browsing page, **Density** makes toolbars, lists and grids tighter or roomier, **Thumbnail size** changes the
grids, and **Layout** sets how pictures sit (see [Organising](organising.md#grid-layouts)).

**Play animations in grids** plays animated GIF, WebP and PNG pictures in the grids: **On hover** (the default) plays
the one under the pointer, **Always** plays the ones on screen, twelve at most, nearest the top first. A ▶ marks an
animated picture. Nothing plays while your system asks for reduced motion, while Mezzotint isn't the window in front,
or in a gallery whose faces are blurred (it shows its blurred still).

**Rotate covers** (off by default) shows more of each gallery: every 8 seconds one gallery on screen moves its cover to
its next picture, each in turn. It only uses thumbnails already made, never a hidden picture, and never moves a cover
you chose. It pauses while Mezzotint isn't in front, under quick-hide's cover, while locked and during a slideshow, and
nothing is saved: the gallery's cover stays as it was.

## Customise

On the Customise page:

- **Toolbars**: drag a button by its handle to move it, or use its ⋯ menu; **Move to toolbar** brings one back from
  More; **Reset** restores the bar. A hidden button's action stays in More, the palette and its key.
- **Sidebar**: **Move up**, **Move down** and a switch to hide each row; Galleries, Privacy, Help and Settings always
  show. A new library's sidebar starts with **Galleries**, **Home**, **Starred**, **Downloads**, **Import**,
  **Collections** and **Smart folders**; **Overview**, **Sites**, **Duplicates**, **Trash**, **Rules** and **Plugins**
  appear once you have something there (or open them from **Find anything**), and stay. A row's switch shows or hides any row, one not there yet too.
  Drag the sidebar's edge to resize it. Ctrl+B folds it away; the same key or the button at the toolbar's left
  brings it back.
- **Start screen**: Galleries, **Home** (Galleries while the library has no galleries), Starred, Downloads, a
  collection, a smart folder or the last screen you used.
