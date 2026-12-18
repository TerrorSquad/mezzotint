# Installing Mezzotint

The short version is in the [README](../README.md#install); this page has every way, and how to check what you
downloaded.


Every release on GitHub carries the macOS app, an AppImage and plain archives, each with a `.sha256` beside it, a
combined `sha256.sum`, and a CycloneDX SBOM (`mezzotint-app.cdx.xml`) listing every crate in the build.

## macOS

The easiest way: download
[Mezzotint-macos-aarch64.dmg](https://github.com/TerrorSquad/mezzotint/releases/latest/download/Mezzotint-macos-aarch64.dmg)
(Apple silicon: M1 and later), open it, and drag Mezzotint to the Applications folder beside it. The first launch is
as below.

With Homebrew instead, which also updates it:

```sh
brew install --cask terrorsquad/tap/mezzotint
```

That puts Mezzotint.app in Applications and `mezzotint` and `mezzotint-cli` on your path; `brew upgrade` updates
it. The app isn't signed by an Apple Developer ID, so the first time macOS blocks it. Open it once and dismiss the
warning, then in **System Settings › Privacy & Security** click **Open Anyway** next to "Mezzotint was blocked" (and
**Open** in the dialog). After that it opens normally. Or, in a terminal:

```sh
xattr -dr com.apple.quarantine /Applications/Mezzotint.app
```

(Right-click › Open no longer gets past this on macOS 15 Sequoia and later.)

Or the zip: download `Mezzotint-<version>-macos-aarch64.zip` from the release (Apple silicon only: there is no
Intel build since 0.5.0), unzip it, move Mezzotint.app to Applications and open it the same way.

## Linux

The AppImage runs on x86_64 distributions with glibc 2.35 or newer (Ubuntu 22.04, Debian 12 and later):

```sh
mkdir -p ~/Applications && cd ~/Applications
curl -fLO https://github.com/TerrorSquad/mezzotint/releases/latest/download/Mezzotint-x86_64.AppImage
chmod +x Mezzotint-x86_64.AppImage && ./Mezzotint-x86_64.AppImage --install-desktop
```

`--install-desktop` is optional: it adds the app menu entry and lets `mezzotint://` links open Mezzotint.

`releases/latest/download/Mezzotint-x86_64.AppImage` is always the newest release's AppImage (each release carries it
under that name too, beside `Mezzotint-<version>-x86_64.AppImage`), so running the same lines again updates it in
place and the menu entry keeps working.

Or the plain archive, `mezzotint-app-x86_64-unknown-linux-gnu.tar.xz`: `mezzotint` (the window) and `mezzotint-cli`
(the command line, a small script that starts the same program under that name), then `mezzotint --install-desktop` once.

## Checking a download

```sh
sha256sum -c Mezzotint-<version>-x86_64.AppImage.sha256   # on macOS: shasum -a 256 -c <file>.sha256
gh attestation verify Mezzotint-<version>-x86_64.AppImage --repo TerrorSquad/mezzotint
```

The macOS zip is checked the same way (`Mezzotint-<version>-macos-aarch64.zip`), for releases after 0.9.0.

The attestation says the file was built by this repository's release workflow from the tagged commit.
`mezzotint-app.cdx.xml` is the SBOM: open it in any CycloneDX tool to see what went into the build.

## Installing as a desktop app

From an archive or a source build, add Mezzotint to your apps once, with its icon, so `mezzotint://` links from the
"Send to Mezzotint" bookmarklet open it (the cask does this for you):

```sh
mezzotint --install-desktop   # Linux: the app menu entry (~/.local/share); --uninstall-desktop removes it
mezzotint --install-app       # macOS: ~/Applications/Mezzotint.app (--to <folder> for another place)
```

Neither needs `sudo` or writes outside your home folder. On macOS, re-run `--install-app` after building a new
version: the app holds a copy of the program.

## Build from source

### Requirements

- Linux (Wayland or X11) or macOS
- [mise](https://mise.jdx.dev), which installs the pinned Rust toolchain and the dev tools
- On Debian or Ubuntu: `sudo apt install libfontconfig-dev libxkbcommon-x11-dev libxcb1-dev`, plus
  `mesa-vulkan-drivers` if your machine has no Vulkan driver (the window draws through Vulkan on Linux)

### Build and run

```sh
git clone https://github.com/TerrorSquad/mezzotint.git
cd mezzotint
mise install
mise run app        # the window (release build)
```

On first start, Mezzotint asks for your library folder and remembers it. You can also give it up front:

```sh
MEZZOTINT_DATA_DIR=~/Pictures/library mise run app
```

### The command line

`mezzotint-cli` reads and changes a library without opening a window (`ls`, `show`, `search`, `tags`, `tag`,
`export`, `download`), with plain lines or `--json` out; see [docs/cli.md](cli.md) for every command, the key
(`--key-stdin`) and how it works beside a running Mezzotint. For example:

```sh
cargo run -p mezzotint-core --bin mezzotint-cli -- ls --data ~/Pictures/library
cargo run -p mezzotint-core --bin mezzotint-cli -- show <gallery> --data ~/Pictures/library
```
