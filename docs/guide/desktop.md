# On the desktop

## The tray

Where your desktop has a tray (KDE, Xfce, Cinnamon, GNOME with the AppIndicator extension) or a menu bar (a Mac),
Mezzotint puts an icon there: Open Mezzotint, how many downloads run and wait, Pause everything, Quick-hide, Lock and
Quit. It shows counts only, never a name or address, and nothing under the cover or while locked. **Plain tray
icon** (the Desktop page of Settings) swaps it for a plain dot.

## Running in the background

**Keep running in the tray when the window closes** (on at first, where there is a tray) lets downloads and watched
checks go on after you close the window. Open it again from the tray or by starting Mezzotint. Revealed hidden
galleries are hidden again when the window closes, and an idle encrypted library still locks. **Start at login**
starts Mezzotint in the tray, with no window, when you log in.

## Progress on the Dock

While downloads run, the Dock icon (a Mac) or the launcher (KDE Plasma, Dash to Dock, Plank) shows the overall
percentage. Nothing shows while paused, locked or covered.

## Open pictures from your files

Choose Mezzotint in your file manager's "Open with" for a picture (or run `mezzotint picture.jpg`) and it opens in
a plain viewer, outside your library: nothing is added, copied or remembered. It opens whatever the library is
doing, locked too, but waits while the cover is up. Its name never shows in the window's title.

## The command line

`mezzotint-cli` lists, searches, tags, exports and downloads from a terminal, with JSON out, using the same
[search](searching.md) as the window. Beside a running Mezzotint the read-only commands work, and `download` hands
its addresses to the window, where they wait for a click. A key comes from standard input (`--key-stdin`), never an
argument. Every command is in [docs/cli.md](https://github.com/TerrorSquad/mezzotint/blob/main/docs/cli.md).
