# 0042. Ways in

- Date: 2026-12-14
- Status: Accepted

## Context

Milestone 48 makes it easier to get things into Mezzotint and to carry what you know about them out again: tags,
ratings and notes that live only in the app, a folder another program made, a picture double-clicked in a file
manager, a page sent from a browser, and a download that broke. Each way in must keep the rules the earlier ones set:
an arriving address never acts alone, nothing listens on TCP, nothing is written outside the data folder but what the
owner picked, and the library format still opens.

It amends four lines:

- CLAUDE.md's Arrivals line (and [0009](0009-subscriptions-and-the-archive.md)'s arrivals rule): the installed program
  may declare document types (a desktop entry's `MimeType`, an Info.plist's `CFBundleDocumentTypes`), always as an
  alternate, never the default for a picture type.
- The browser's places: the window opens a browser in four places, not three (decision 7).
- Installing: it may also write browser host manifests under the home folder, removed only when they are ours.
- Import's "no source path is ever recorded": it means file system paths. A web address read from a sidecar or an
  Eagle item is recorded as a download records it.

## Decision

- **Sidecars are XMP, read and written by pure code (`sidecars.rs`).**
  - A picture's `NNNN.<ext>.xmp` holds `dc:subject` (tags), `xmp:Rating` (1-5, left out at 0), `dc:source` and
    `mezzotint:Starred` (namespace `sidecars::NS`); a gallery's `gallery.xmp` holds `dc:title`, `dc:subject`,
    `dc:description`, `xmp:Rating` and `dc:source`. These are what digiKam, darktable, Lightroom and Bridge read, so
    the data isn't Mezzotint's alone. Hidden and Safe marks, colour labels, collections, seen, places and face
    outlines are never written.
  - Written by hand from a fixed template with XML escaping, only into an export's Folder format (ZIP and CBZ are
    unchanged), through `fsio` into the export's `.part` folder. The Export dialog's box is on by default, memory
    only, and an encrypted library's "not encrypted" warning says the tags, ratings and notes go too.
  - Read with `roxmltree` (MIT or Apache-2.0, DTDs refused by default): at most 1 MiB a file, both the element form
    and the attribute form (`xmp:Rating="3"`, as darktable writes it), a rejected rating (-1) as 0 and above 5 as 5.
- **Import reads what other programs leave beside pictures, and Eagle libraries.**
  - Beside `X.ext`: `X.ext.xmp` or `X.xmp`; Hydrus's `X.ext.txt` (the first line `web_address` accepts is the source,
    a later address is dropped, every other line a tag); gallery-dl's `X.ext.json` (only `tags`); a folder's `gallery.xmp`. A sidecar that won't parse
    is skipped and counted, never an error. Tags are joined, rating, star and source come from the XMP first.
  - An Eagle `.library` (metadata JSON, one `images/<ID>.info/` folder a picture): each folder a gallery titled
    "Parent / Child", items in no folder in a gallery named after the library, an item in its first listed folder
    only, deleted items left out, names checked plain and opened without following a link, an annotation counted and
    not kept. Its plan is Copy only. A file is capped at 1 MiB, the library's own at 16 MiB, folders at 10,000 and
    32 deep.
  - Carried data lands in one internal `Edit::Batch` after the gallery is written and before `GalleryAdded` is
    published; its undo is the import's own (the gallery goes to the Trash). The switch **Bring tags, ratings and
    notes** is on by default and memory only.
  - No importer plugin: the plugin interface carries neither per-picture data nor more than 10,000 entries, and
    widening it would break every plugin.
- **Open with: a plain viewer outside the library.**
  - Install adds the picture types the decoder reads to the desktop entry's `MimeType` and one `Viewer` document
    type, ranked `Alternate`, to the Info.plist. It never runs `xdg-mime default` for a picture type nor writes a
    `mimeapps.list` line for one.
  - A command-line argument that names an existing regular file becomes a canonical `file://` URL; only
    `parse_args` turns one into `Arrival::open`. A `mezzotint://` link, a paste and the CLI's hand-off never do, so
    a web page can never open a file.
  - The viewer holds no library and writes nothing (no seen, places, thumbnails or recents), opens regular files
    without following a link, and is always dark. It waits behind quick-hide's cover and closes at lock, close and
    the panic key.
- **A browser extension, whose native host is the `mezzotint` binary.**
  - Permissions are `activeTab`, `contextMenus`, `nativeMessaging` and `scripting`: no host permissions, no `tabs`,
    no `cookies`. It sends the page or the same-site gallery links the bookmarklet would, or a right-clicked link.
  - The host is the program itself, started by the browser: it reads one framed `{"urls":[...]}` message (at most
    `send::MAX_TEXT`), keeps only `http(s)` addresses through `parse_args`, hands them to the running window over
    the existing socket, answers once and exits. It starts no window, listens on nothing and never sees a cookie.
    With no host or no running window the extension falls back to the `mezzotint://send` link.
  - `install::connect_browsers` writes the host manifest only for browsers whose folder already exists, under the
    home folder, and removes it only when it parses with our name; Settings › Desktop offers the same for installs
    that never run an installer.
  - Out: cookie hand-over, Brave, Edge, Vivaldi, Safari, Flatpak and Snap browsers.
- **Report this site… is the window's fourth browser opener.** On a failed Downloads row whose cause is a changed
  site or other, a dialog shows exactly what will be filled in (version, the failure's words, the Log's report with
  every address replaced by a placeholder), and **Open on GitHub** opens one address starting
  `https://github.com/TerrorSquad/mezzotint/issues/new?`, at most 7,500 bytes, one open per click, never covered or
  locked, never for a hidden gallery's row. `browser_opens_only_in_four_places` pins it.
- **Threat model.** `docs/security/threat-model.md` gains three entries, each naming its test: sidecars and Eagle
  JSON are bounded, untrusted input; the native host is same-user, hands over only web addresses, starts nothing and
  listens on nothing; a scheme link or a paste can never open a file.

## Consequences

- The sidecar readers are pure and fuzzed (`fuzz/` target `sidecar`), so a new format is a reader there, not new
  library code. The browser extension's guide page is `browser-extension` (from Task 6 of the milestone).
- No library file changes shape: carried data lands as ordinary tags, notes, ratings, stars and sources, and an
  older Mezzotint opens such a library as it opens any.
- The picture types in the desktop entry put Mezzotint in "Open with" lists; it never becomes anyone's default.
- Updated site definitions in the report flow wait for `directory::ENABLED`.
