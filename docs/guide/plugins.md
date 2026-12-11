# Plugins

A plugin adds to Mezzotint: actions on pictures, an importer or exporter, a site it reads for downloads, or a picture
format. Open **Plugins** from the sidebar, under Automate, or the palette. Writing one is in
[docs/plugins.md](https://github.com/TerrorSquad/mezzotint/blob/main/docs/plugins.md).

**Install from file…** picks a `.wasm` file. Before anything is installed Mezzotint shows what the plugin is and
what it asks to do, with nothing ticked. Plugins aren't signed: install only plugins you trust.

A plugin runs sealed off: no files, no network of its own, nothing kept between runs. You grant what it may do, one
permission at a time: read galleries (never a hidden one or a path), read pictures, change the library (never
delete; one run undoes in one step), add menu items, export into a folder you pick, read pages from sites you tick
(at Mezzotint's pace, never with your cookies), read sites for downloads, and read picture formats.

Click a plugin to **Grant** or **Revoke** a permission; its switch turns it off, **Remove** takes it away after
asking. One marked Damaged changed on disk and never runs.

While a plugin runs, a bar says so with Stop, which keeps nothing it did. A plugin stops by itself at a lock, the
cover and the panic key.
