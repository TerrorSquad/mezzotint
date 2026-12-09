# Installing Stillroom

The short version is in the [README](../README.md#install); this page has every way, and how to check what you
downloaded.


Every release on GitHub carries the macOS app, an AppImage and plain archives, each with a `.sha256` beside it, a
combined `sha256.sum`, and a CycloneDX SBOM (`stillroom-app.cdx.xml`) listing every crate in the build.

## macOS (Homebrew)

```sh
brew install --cask terrorsquad/tap/stillroom
```

That puts Stillroom.app in Applications and `stillroom` and `stillroom-cli` on your path; `brew upgrade` updates
it. The app isn't signed by an Apple Developer ID, so the first time macOS refuses it: in Applications right-click (or
Control-click) Stillroom, choose **Open**, then **Open** again. After that it opens normally.

Without Homebrew: download `Stillroom-<version>-macos-aarch64.zip` (Apple silicon) or `-x86_64.zip` (Intel) from
the release, unzip it, move Stillroom.app to Applications and open it the same way.

## Linux

The AppImage runs on x86_64 distributions with glibc 2.35 or newer (Ubuntu 22.04, Debian 12 and later):

```sh
chmod +x Stillroom-<version>-x86_64.AppImage
./Stillroom-<version>-x86_64.AppImage --install-desktop   # optional: the app menu entry and stillroom:// links
```

On Arch, from the AUR, the release's own x86_64 build:

```sh
yay -S stillroom-bin    # or any AUR helper; it adds the app menu entry and the stillroom:// handler
```

Or the plain archive, `stillroom-app-x86_64-unknown-linux-gnu.tar.xz`: `stillroom` (the window) and `stillroom-cli`
(the command line), then `stillroom --install-desktop` once.

## Checking a download

```sh
sha256sum -c Stillroom-<version>-x86_64.AppImage.sha256   # on macOS: shasum -a 256 -c <file>.sha256
gh attestation verify Stillroom-<version>-x86_64.AppImage --repo TerrorSquad/stillroom
```

The attestation says the file was built by this repository's release workflow from the tagged commit.
`stillroom-app.cdx.xml` is the SBOM: open it in any CycloneDX tool to see what went into the build.

## Installing as a desktop app

From an archive or a source build, add Stillroom to your apps once, with its icon, so `stillroom://` links from the
"Send to Stillroom" bookmarklet open it (the cask and the AUR package do this for you):

```sh
stillroom --install-desktop   # Linux: the app menu entry (~/.local/share); --uninstall-desktop removes it
stillroom --install-app       # macOS: ~/Applications/Stillroom.app (--to <folder> for another place)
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
git clone https://github.com/TerrorSquad/stillroom.git
cd stillroom
mise install
mise run app        # the window (release build)
```

On first start, Stillroom asks for your library folder and remembers it. You can also give it up front:

```sh
STILLROOM_DATA_DIR=~/Pictures/library mise run app
```

### The command line

`stillroom-cli` reads and changes a library without opening a window (`ls`, `show`, `search`, `tags`, `tag`,
`export`, `download`), with plain lines or `--json` out; see [docs/cli.md](cli.md) for every command, the key
(`--key-stdin`) and how it works beside a running Stillroom. For example:

```sh
cargo run -p stillroom-core --bin stillroom-cli -- ls --data ~/Pictures/library
cargo run -p stillroom-core --bin stillroom-cli -- show <gallery> --data ~/Pictures/library
```
