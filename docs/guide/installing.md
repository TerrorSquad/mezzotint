# Installing and updating

## Linux

Download the AppImage from the [releases](https://github.com/TerrorSquad/mezzotint/releases/latest), make it
executable and run it. `mezzotint --install-desktop` puts Mezzotint in your menu and lets `mezzotint://` links from
the browser bookmark reach it; `mezzotint --uninstall-desktop` takes away only what it wrote. From an AppImage the
entry points at the AppImage itself: run `--install-desktop` again after moving it. Nothing is installed on a first
run. `--install-desktop` also connects the Firefox, Chrome and Chromium found here, for the
[browser extension](browser-extension.md); `--uninstall-desktop` disconnects them.

Once installed, Mezzotint is in your file manager's "Open with" for JPEG, PNG, GIF, WebP and JPEG XL pictures, on
Linux and on a Mac. It is never made the default for them: your usual viewer stays as it was.

## macOS

The simplest way is the disk image,
[Mezzotint-macos-aarch64.dmg](https://github.com/TerrorSquad/mezzotint/releases/latest/download/Mezzotint-macos-aarch64.dmg)
(Apple silicon: M1 and later): open it and drag Mezzotint to the Applications folder beside it. Or
`brew install --cask terrorsquad/tap/mezzotint` puts Mezzotint.app in Applications and `mezzotint` and
`mezzotint-cli` on your path. From a zip, `mezzotint --install-app` writes the app there. Mezzotint isn't signed by
Apple, so macOS blocks it the first time: open it once, then choose Open Anyway in Privacy and Security, or run
`xattr -dr com.apple.quarantine /Applications/Mezzotint.app`.

`--install-app` also connects the Firefox, Chrome and Chromium found here, for the
[browser extension](browser-extension.md). Installed another way (the cask, an AppImage, the archive), press **Connect
browsers** on the Desktop page of Settings.

Every release file has a `.sha256` beside it: `sha256sum -c` checks your download.

## About and updates

**About**, the last page of Settings, shows the version, build, system, how it was installed and the library open
now. **Copy details** copies those for a bug report, never a folder or anything of your library. **View licence**
and **Third-party licences** show the licences.

**Check for updates** (off at first) asks GitHub once a day for the latest release; **Check now** asks at once.
Nothing else is sent and nothing is downloaded: a newer version shows a banner with **Release notes** (opens in
your browser) and **Dismiss**. Update the way you installed (`brew upgrade`, or the new AppImage).

After an update, Mezzotint says once which version it is now, with **What's new**, which opens
[What's new](../whats-new.html) in your browser.
