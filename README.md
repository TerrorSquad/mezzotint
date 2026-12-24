<div align="center">

<img src="crates/mezzotint-app/assets/icon-128.png" alt="" width="96" height="96">

# Mezzotint

**A fast, private, native gallery app for your desktop.**

Browse, view, organise and download large image collections in a GPU-drawn window: no web view, no server, no
account. Your library can be encrypted at rest. Written in Rust with [GPUI](https://www.gpui.rs).

[Website](https://mezzotint.goranninkovic.com/) · [Guide](https://mezzotint.goranninkovic.com/guide/) ([source](docs/guide/index.md)) · [Install](#install) · [What it does](#what-it-does) · [Never](#what-mezzotint-will-never-do) ·
[Releases](https://github.com/TerrorSquad/mezzotint/releases/latest) · [Contributing](#contributing)

![Rust](https://img.shields.io/badge/rust-1.100-orange?logo=rust)
![Platforms](https://img.shields.io/badge/platforms-Linux%20%7C%20macOS-blue)
[![License: GPL v3+](https://img.shields.io/badge/license-GPL--3.0--or--later-blue)](LICENSE)
[![Latest release](https://img.shields.io/github/v/release/TerrorSquad/mezzotint?sort=semver)](https://github.com/TerrorSquad/mezzotint/releases/latest)
[![Listed on Rustyard](https://rustyard.store/badge.svg)](https://rustyard.store/apps/mezzotint/)

</div>

![The Galleries grid in the dark theme: covers, ratings, counts and sizes](docs/screenshots/galleries-dark.png)

![A picture in the viewer on its always-dark stage, the filmstrip below](docs/screenshots/viewer.png)

<table>
  <tr>
    <td><img src="docs/clips/browse.webp" alt="A clip: the Galleries grid, a gallery opened, and the viewer stepping to the next picture"></td>
    <td><img src="docs/clips/slideshow.webp" alt="A clip: a Ken Burns slideshow drifting across a print"></td>
    <td><img src="docs/clips/quick-hide.webp" alt="A clip: quick-hide covering the window with one key, and the same key bringing it back"></td>
  </tr>
  <tr>
    <td align="center">Browsing</td>
    <td align="center">A Ken Burns slideshow</td>
    <td align="center">Quick-hide, one key</td>
  </tr>
</table>

The pictures are public-domain artworks from The Metropolitan Museum of Art (CC0):
[credits](docs/screenshots/CREDITS.md).

## Why

Image collections outgrow the tools for them: photo managers want your files in their database, web galleries want an
account, and most viewers slow down at a few thousand pictures. Mezzotint is a native app that stays quick at
50,000 pictures, keeps your galleries as plain folders on your disk, and treats privacy as the default: an encrypted
library stays encrypted, and nothing leaves your computer unless you click.

## Install

**macOS** (Apple silicon): download
[Mezzotint-macos-aarch64.dmg](https://github.com/TerrorSquad/mezzotint/releases/latest/download/Mezzotint-macos-aarch64.dmg),
open it and drag Mezzotint to Applications. Or with Homebrew:

```sh
brew install --cask terrorsquad/tap/mezzotint
```

It isn't signed by an Apple Developer ID, so macOS blocks it the first time: open it once, then click **Open Anyway** in
**System Settings › Privacy & Security**, or run `xattr -dr com.apple.quarantine /Applications/Mezzotint.app`.

**Linux** (x86_64, glibc 2.35 or newer: Ubuntu 22.04, Debian 12 and later): the newest AppImage into
`~/Applications`, then the app menu entry and `mezzotint://` links. Run it again to update.

```sh
mkdir -p ~/Applications && cd ~/Applications
curl -fLO https://github.com/TerrorSquad/mezzotint/releases/latest/download/Mezzotint-x86_64.AppImage
chmod +x Mezzotint-x86_64.AppImage && ./Mezzotint-x86_64.AppImage --install-desktop
```

Or [download the AppImage](https://github.com/TerrorSquad/mezzotint/releases/latest/download/Mezzotint-x86_64.AppImage), or the plain archive from [the latest release][releases].

Every file has a `.sha256` and a build attestation beside it. Checking a download, the macOS zip, the desktop entry
and building from source: [docs/install.md](docs/install.md).

[releases]: https://github.com/TerrorSquad/mezzotint/releases/latest

## What it does

### Browse and view

- **Home:** where you left off, galleries new since you last looked, the newest and the starred, and a surprise. A
  new library's sidebar starts small and grows as you use it.
- **Back and forward** through the screens you visited, as a browser does: Alt+Left and Alt+Right, or the mouse's
  side buttons.
- **Big libraries, smooth.** Grids stay responsive at 50,000+ pictures: only visible rows are built, thumbnails
  decode off the UI thread, nearest first.
- **Grids your way:** squares, each picture's own shape, or justified rows, remembered per gallery; animations play
  in the grid under the pointer, and gallery covers can turn through each gallery's pictures.
- **A viewer that gets out of the way:** fit, fill or 1:1, zoom at the cursor, swipe and pinch, a filmstrip, bars that
  fade, animated GIF, WebP and APNG, JPEG XL, two-page spreads (right to left too) and a vertical strip.
- **Zoom your way:** open at fit or actual size, keep the zoom when you move on, and step on after a star or
  rating.
- **Slideshows** of a gallery, several, everything or Starred, with fades or Ken Burns.
- **Picture details:** camera and exposure, AI generation settings, a histogram; GPS only when you ask.
- **Collages:** **Make collages…** lays a gallery's pictures out as new pictures (a grid, a mosaic, a scatter, a ring
  or one picture repeated) in a new gallery beside it; **Make again** draws a new set from the same recipe.
- **Upscale…** adds a copy of a picture two or four times as big, made on your computer.
- **Open with Mezzotint** from your file manager: any picture shows in a plain viewer, library or not, and nothing of
  it is kept.

  ![Home: shelves of covers, the gallery last looked at under Continue and the rest under New since you last looked](docs/screenshots/home.png)

  ![A gallery in justified rows: Hokusai's prints packed edge to edge](docs/screenshots/layouts.png)

### Organise and find

- **Stars on galleries and pictures, ratings and colour labels,** tags on galleries and pictures, notes, covers, and your own picture order by
  dragging.
- **Collections and smart folders** in the sidebar; rename, merge and split galleries.
- **Search with fields** (`site:`, `-starred`, `w>2000`, `shape:portrait`, `rating:`, `tag:`), a filter bar that
  writes them for you, and saved searches.
- **Search by look, offline:** a colour, plain words, a dropped picture or More like this; near-duplicates side by
  side or overlaid, and **Keep all the bigger ones…** for every near pair at once.
- **Library overview:** where the library came from, site by site, with each site's share, its watched galleries and
  how downloading from it has gone lately; the largest galleries and growth month by month, each a click from its
  galleries.
- **Bring your library along:** imports read the tags, ratings and sources digiKam, darktable, Lightroom, Hydrus and
  gallery-dl leave beside pictures, and whole Eagle libraries; a folder export writes them back out as XMP files.
- **Drop or paste pictures in:** folders dropped on the window open Import; pictures dropped or pasted become a
  gallery in one step Undo takes back, and copied addresses wait for **Download**.
- **New pictures** in the sidebar: what arrived in the last 30 days that you haven't opened yet.
- **Go through one by one:** keep, trash, star, rate or tag each picture by a key, then **Apply** it all as one
  step Undo takes back.
- **Compare** two to six picked pictures side by side, zooming and panning together.
- **Duplicates that carry marks over:** the picture you keep takes the other's tags, higher rating and star.
- **Everything can be undone,** and what you set aside waits in the Trash for 30 days.

  ![The filter bar open over the Galleries grid, its chips written into the search](docs/screenshots/filter.png)

### Download, politely

- **Paste a gallery address,** or a page of them, and Mezzotint saves the full-size pictures: one page at a time per
  site, with robots.txt, Retry-After and pauses between requests. Jobs survive a restart.
- **Find a favourites folder's galleries,** several folders or organizers at once, then watch a gallery or a folder
  for what's new. A watched folder that floods queues 20 galleries a check (**Fetch the rest** takes the others now),
  and Watching sums up what it watches in one line.
- **Signed in where you are,** from a cookies.txt your browser exports (Settings › Sign-ins).
- **Failures in plain words:** a failed download says why ("Needs a sign-in", "Found no pictures: the site may have
  changed") with the one button that helps, and **Set up sign-in…** walks you through bringing your browser's sign-in.
- **Problems in one place:** a **Needs attention** strip on Downloads, **Retry all**, a **History** of every address
  you worked with, and a **Log** of each download's requests, with a copy for bug reports that hides every address.
- **Knows the software galleries run** (WordPress, Lychee, Piwigo, Omeka S, IIIF manifests), and a small TOML file teaches it another site,
  written and tested in the window. The **Sites** screen shows how each site is read and tries an address.
- **A "Send to Mezzotint" bookmark** lists a page's galleries in the window, and **the browser extension** for
  Firefox and Chrome sends a page or a link in one click; nothing is fetched until you click in Mezzotint.
- **Report this site…** on a download that stopped working opens a filled-in GitHub issue, every address replaced.
- **Your rules for saving:** a speed limit and download hours, the smallest picture worth keeping, WebP and
  camera-data removal, similar pictures skipped, night retries, and a download archive so a picture you deleted is
  never fetched again.

  ![Find its galleries: an organizer's galleries ticked beside the Downloads screen](docs/screenshots/find.png)

More in [docs/downloading.md](docs/downloading.md) and [docs/sites.md](docs/sites.md).

### Private by default

- **Encrypted libraries** (AES-256-GCM): pictures, names, the index and Mezzotint's own files, opened with a
  passphrase, with a recovery key for when it's forgotten.
- **Quick-hide** covers the window with one key; the **panic key** also stops downloads, locks and minimises.
- **Auto-lock** after idle minutes, at sleep, or when the screen locks.
- **Hidden galleries** shown nowhere until revealed, **Safe mode**, thumbnails blurred until hovered, and a window
  title that never says what you're looking at.
- **Blur faces** in a gallery: found on your computer and hidden in thumbnails, the viewer and slideshows, blurred or
  pixelated; the pictures themselves never change.
- **Backups and a rebuild file:** a small sealed list of every gallery and where its pictures came from, to download
  a lost library again.

  ![Settings, Security: the passphrase, encryption, Verify the library and the lock options](docs/screenshots/security.png)

### Make it yours

- **Themes:** light, dark and following the system, Catppuccin, Gruvbox and One Dark Pro built in, any accent colour,
  or a theme file of your own, imported from Zed too.
- **Keyboard first:** a command palette (Ctrl+K) for every action, setting and gallery, and every key rebindable.
- **Your toolbars, sidebar and start screen,** and a tray icon that keeps downloads going with the window closed.
- **More than one library:** recent libraries on the start screen, and a library that moved found again with
  **Find it…**.
- **Plugins:** sandboxed WebAssembly picture actions, importers, exporters, sites and picture formats, each
  permission granted by hand ([docs/plugins.md](docs/plugins.md)); rules that act on each gallery as it arrives.
- **`mezzotint-cli`** lists, searches, tags, exports and downloads without a window ([docs/cli.md](docs/cli.md)).

  ![The command palette over the Trash, listing actions and help topics as you type](docs/screenshots/palette.png)

F1 opens [the guide](https://mezzotint.goranninkovic.com/guide/) in your browser. The first start shows the defaults,
first-time tips and tours point at the control they are about with **Show me**, and `?` lists every key.
Settings and the environment variables: [docs/configuration.md](docs/configuration.md).

## What Mezzotint will never do

- **Send anything about you.** No telemetry, no analytics, no crash reporter, no account.
- **Ask the network by itself.** No request without your click, except the downloads and watched checks you set up.
  The update check is off until you turn it on, and the models (search by look, face blur, upscale) download only
  when you press their button. They run on your computer, on a few of its threads.
- **Install or update itself.** Updates come from your package manager.
- **Own your files.** Galleries are plain folders with a few small JSON files beside them; the index is a cache it
  can rebuild.
- **Show what you're looking at** to anything outside its window: not the title, a notification, a recent-files list
  or a log.

## Measured, not felt

Budgets the test suite holds on a synthetic library of 300 galleries and 50,000 pictures (`mise run bench`):

|                                           | Budget         |
| ----------------------------------------- | -------------- |
| Frame time while scrolling                | median < 16 ms |
| Start-up, warm / cold                     | < 0.5 s / < 3 s |
| Memory after scrolling the whole library  | < 1.2 GB       |
| Set aside all of Starred                  | < 2 s          |
| Surprise me                               | < 1 s          |
| The UI thread held by any of these        | never 50 ms    |
| The release binary                        | ≤ 115 MB       |

## Contributing

Bug reports, ideas and pull requests are welcome: [CONTRIBUTING.md](CONTRIBUTING.md) covers building, checking a
change and the rules a change keeps. Please follow the [code of conduct](CODE_OF_CONDUCT.md). Found a security
problem? Report it privately, as [SECURITY.md](SECURITY.md) says, never in a public issue.

<a href="https://github.com/TerrorSquad/mezzotint/graphs/contributors"><img src="https://contrib.rocks/image?repo=TerrorSquad/mezzotint" alt="Mezzotint's contributors"></a>

Design decisions are recorded in [docs/adr](docs/adr); the threat model is in
[docs/security](docs/security/threat-model.md). Building your own GPUI app? The
[gpui-stack](https://github.com/TerrorSquad/gpui-stack) template starts one with the same setup.

## License

Mezzotint is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
version. See [LICENSE](LICENSE).

[The public suffix list](https://publicsuffix.org/) ships inside it under the
[Mozilla Public License 2.0](https://mozilla.org/MPL/2.0/); release archives carry its notice in
`THIRD-PARTY-NOTICES.md`.
