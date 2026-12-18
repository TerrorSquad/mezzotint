# 0026. Install anywhere: Flatpak, AppImage, AUR, release checks and the update check

- Date: 2026-12-18
- Status: Proposed (Accepted when M26 merges); amended 2026-12-22 (below): no Flatpak (its code removed too), a
  Homebrew cask; amended 2026-12-09: no AUR package; amended 2026-12-12: the macOS app is built in CI

## Amended 2026-12-18

One program ships, not two. `mezzotint-cli` was a second binary holding a second copy of the whole library (34 MB
of the Mac app's 109 MB); the window's program is now the command line when started under that name
(`mezzotint_core::cli`, returning before anything of the window, its plugins or rules starts). The Mac bundle and the
AppImage carry `mezzotint-cli` as a symlink to `mezzotint` (the bundle still signs and verifies with it), dist's
archive a two-line script, `packaging/linux/mezzotint-cli`; the cask and the command's name are unchanged. The Mac
build also moves to the `dist` profile (fat LTO, stripped) like dist's Linux build: the window's program went from
131 MB to 75 MB. mezzotint-core keeps its own `mezzotint-cli` binary for development and the CLI's tests.

## Amended 2026-12-12

- **The macOS app is built in CI.** The repository is public, so GitHub's standard macOS runners cost nothing, and
  the 2026-12-09 reason for building on the owner's Mac ("macOS runner minutes are dear") is gone. Release extras
  gains a `macos` job on `macos-15` (Apple silicon), started by the same hand dispatch with the tag. It runs
  `tools/macos-release.sh`, the script the owner ran, so CI and a Mac share one code path and the script stays the
  fallback by hand. The job attests the zip like the AppImage (a zip made by hand still has none). The cask is pushed
  to `TerrorSquad/homebrew-tap` over SSH with a write deploy key on that repository only (the 2026-12-09 amendment
  removed the earlier one), its private half the `TAP_DEPLOY_KEY` secret, written to a 0600 file in a temporary
  folder for the push and removed after, with only GitHub's published ed25519 host key trusted; without it the job
  fails at the cask, after the zip and the notes. The notes job waits for
  the `macos` job (finished or failed) so the two never write the release notes at once.

## Amended 2026-12-09

- **No AUR package, for now.** The owner has no AUR account and registration is closed, so decision 3 is not carried
  out: `packaging/aur/`, `tools/aur.sh`, the PKGBUILD's release-please bump, `Install::Aur` and its About and Help
  lines are removed. Linux ships the AppImage and dist's plain archive. Bringing it back is a new package from the
  release's archive, its own `packaging::detect` mark and an amendment here.

## Amended 2026-12-22

The owner's decisions, replacing the parts of decision 1, 4, 7 and 8 they touch. The original text below is kept as
it was written, for the reasoning.

- **No Flatpak, and no `.deb`.** Linux ships the AppImage (decision 2), dist's plain archive and the AUR
  `mezzotint-bin` (decision 3). The Flatpak's sandbox fought how Mezzotint works (hard links, the socket, the
  keychain, a library anywhere on disk) for a package that would have needed `--filesystem=home` anyway, and Flathub's
  review and a vendored-crates manifest are upkeep on every release; a `.deb` would add a third Linux package for no
  user the AppImage doesn't already reach. Decision 1 is not carried out: no manifest, no `finish_args_match_adr`.
  The Flatpak code already merged (`packaging::detect`'s Flatpak, the socket folder, `--install-desktop`'s refusal,
  `host_default_library`) stays, tested, for anyone packaging one; it changes nothing outside a Flatpak.
  *Later the same day:* at the owner's word that code was removed too (`Install::Flatpak`, the `$FLATPAK_ID` socket
  folder, the exit-2 refusal, the native library offered on the first-start screen, and their tests). Decision 1
  below is history only.
- **macOS: a Homebrew cask in the owner's tap** (`TerrorSquad/homebrew-tap`, `Casks/mezzotint.rb`), replacing
  decision 7's formula and "no cask". Official `homebrew/cask` refuses unsigned apps; an own tap doesn't. The cask
  installs `Mezzotint.app` (the bundle `--install-app` writes, plus `mezzotint-cli`, signed ad hoc) from a zip per
  architecture on the release, and links `mezzotint` and `mezzotint-cli` onto the path. Still unsigned: its caveat
  and the README say right-click › Open the first time (amended 2026-12-09: macOS 15 dropped that; they say
  Open Anyway in System Settings › Privacy & Security, or `xattr -dr com.apple.quarantine`). Homebrew's `--no-quarantine` is being phased out, so nothing
  relies on it. dist's Homebrew installer is off: one Homebrew package, not two.
- **How the extras ship.** Decision 2 and 4's "dist custom job" (`global-artifacts-jobs`) can't be used: dist 0.34.0
  writes a custom job's `uses:` as `$/.github/workflows/…`, which GitHub refuses, and `release.yml` is never edited
  by hand. `release-extras.yml` runs instead, started by hand with the tag once the Release workflow is done (its `workflow_run` trigger never fired, so it was dropped on 2026-12-09): it packs
  that release's own binaries into the AppImage and uploads it with its `.sha256` and a build attestation.
  Amended 2026-12-09: CI builds Linux only, since macOS runner minutes are dear; `tools/macos-release.sh`, run by the
  owner on a Mac, builds both macOS architectures from the tag, uploads the zips with their `.sha256` (no
  attestation: only CI can make one) and pushes the filled `packaging/homebrew/mezzotint.rb.in` with the owner's own
  git access. The tap's CI deploy key and `HOMEBREW_TAP_SSH_KEY` are gone. dist's combined `sha256.sum` therefore lists only dist's own files. The build commit reaches About through
  dist's `github-build-setup` (`.github/build-setup.yml`).
  Amended 2026-12-10: no Intel build from 0.5.0 on (the owner: Apple silicon came out six years ago). The script
  builds Apple silicon only, and the cask names one zip and says `depends_on arch: :arm64`, so Homebrew tells an Intel
  Mac plainly instead of installing an app that won't run. Earlier releases keep their Intel zips.

## Context

M26 makes Mezzotint installable from the places Linux and macOS users look: Flathub, the AUR, an AppImage and
Homebrew. Every release should carry checksums and an SBOM, Settings gains an About page, and an update check is
built but stays off. A Flatpak sandbox changes where the library, the socket and the keychain live; an update check
is a request Mezzotint makes by itself, which nothing did before. Both need settling before any of it ships. Plan:
`drafting-table/mezzotint/plans/2026-12-18-m26-install-anywhere.md`; its owner answers (provisional, taken from the recommended
defaults) are recorded there. Signing and notarising the macOS app is deferred (no Apple Developer account, owner
ruling 2026-11-29).

## Decision

### 1. Flatpak

- **App id `io.github.TerrorSquad.Mezzotint`.** Flathub needs a reverse-DNS id under a domain the owner controls;
  `io.github.<user>` is verified by the GitHub account. The native desktop file takes the same name
  (`install.rs` `app_id()`); `--uninstall-desktop` also removes the old `mezzotint.desktop` when it carries
  `X-Mezzotint-Installed=true`.
- **finish-args, each with its reason.** This list is the manifest's whole list (`finish_args_match_adr`): a new
  permission needs a line here first.
  - `--filesystem=home`: a library is a long-lived data folder chosen once, written by temp file + hard link,
    renames into `.trash/` and `.converting/`, merges by hard link and `assert_available` on real paths. The `.env`
    key file and the CLI's libraries live wherever the owner put them.
  - `--filesystem=/media`, `--filesystem=/run/media`, `--filesystem=/mnt`: libraries on external drives are common.
  - `--share=network`: downloads, the CLIP model, the plugin directory and the update check. The rules (nothing
    requests by itself, pinned hosts) are enforced in code, not by the sandbox.
  - `--socket=wayland`, `--socket=fallback-x11`, `--share=ipc`, `--device=dri`: GPUI draws with Vulkan (blade); the
    freedesktop runtime's Mesa extension (or NVIDIA's) provides the drivers.
  - `--talk-name=org.freedesktop.secrets`: the keychain (below).
  - `--talk-name=org.kde.StatusNotifierWatcher`, `--own-name=org.kde.StatusNotifierItem-*`: the tray. Its icon is
    drawn from pixmaps, so no host icon path is needed.
  - `--talk-name=org.freedesktop.ScreenSaver`, `--talk-name=org.gnome.ScreenSaver`,
    `--system-talk-name=org.freedesktop.login1`: the names `screen_watch.rs` listens to. Signals only; a spoof can
    only lock.
- **Refused.** The document portal: it is a FUSE mount (`/run/user/<uid>/doc/…`) exposing single files or folders,
  with no `link(2)` across entries and a different device, so save, merge and a conversion's swap would fail or
  silently copy. `xdg-pictures` alone: too narrow. `host`: system folders are never ours to write. `--device=all`:
  not needed. Notifications and other portals: none requested. The folder picker goes through the FileChooser
  portal as GPUI does in a Flatpak; a portal path outside the granted folders is refused with "Pick a folder in your
  home or on an external drive".
- **Default data folder: the XDG one,** which Flatpak redirects to `~/.var/app/<id>/data/mezzotint`. A library at the
  native default (`~/.local/share/mezzotint`) is found by a one-time check at start (`packaging::host_default_library`)
  and offered ("Open your existing library at …"); nothing is moved.
- **Hard links: kept, with a fallback.** On a real-path `home` permission links stay on one filesystem. When a link
  is refused (`EXDEV`/`EPERM`), saving falls back to copying the stored bytes as `regroup.rs` already does
  (`save_falls_back_when_link_refused`).
- **The socket: `$XDG_RUNTIME_DIR/app/$FLATPAK_ID/mezzotint.sock`.** Flatpak gives every instance of the app that
  folder, shared and private to it, so one engine per user still holds among Flatpak launches. The host's
  `$XDG_RUNTIME_DIR` is not visible; exposing it would matter only for mixed installs. A native install and the
  Flatpak run separate engines; the library's `lock` file keeps them from opening one library twice. `instance.rs`
  picks the folder through `packaging`; the 0700/0600 checks stay.
- **The keychain: the host's Secret Service, not the Secret portal.** The `keyring` crate speaks Secret Service over
  the session bus. The portal would hand the app one master secret for a file store inside the sandbox, invisible to
  a native install, `mezzotint-cli` and the presence-checked unlock, and would need a second backend. Per-library
  entry names (`mezzotint://library-key/<id>`) already keep libraries apart.
- **`mezzotint://` links come from the Flatpak's own desktop file** (`<app-id>.desktop`, `Exec=mezzotint %u`,
  `MimeType=x-scheme-handler/mezzotint;`), exported by Flatpak. `--install-desktop` and `--uninstall-desktop` refuse
  inside a Flatpak with "The Flatpak installs its own menu entry and link handler" (exit 2) and touch nothing: one
  handler per install method, no writes outside the sandbox's exports.
- **The CLI** ships as `/app/bin/mezzotint-cli`, run with `flatpak run --command=mezzotint-cli
  io.github.TerrorSquad.Mezzotint …`; no host wrapper.
- **Built from source** (Flathub's rule) on `org.freedesktop.Platform//24.08` with the `rust-stable` SDK extension
  (at least `mise.toml`'s Rust), crates vendored into `packaging/flatpak/cargo-sources.json` (`flatpak_sources_fresh`).
  Features: `cli` on; `test-pace`, `test-support`, `diary` off.
- **AppStream:** one `packaging/linux/<app-id>.metainfo.xml`, shared by the Flatpak, the AppImage and the AUR
  package, validated by `appstreamcli validate --pedantic`; its `<releases>` follow `WHATS_NEW`
  (`metainfo_releases_match_whats_new`).

### 2. AppImage

- **Built by hand** (`tools/appimage.sh`; dist has no AppImage installer) from dist's `x86_64-unknown-linux-gnu`
  binary with a pinned `appimagetool` checked by SHA-256, on Ubuntu 22.04 (glibc 2.35 floor). The Vulkan loader and
  Mesa are the host's. CI runs it as a dist custom job (`global-artifacts-jobs`, `release-extras.yml`), so
  `release.yml` stays generated.
- **No writes on first run.** `--install-desktop` from an AppImage writes `Exec="$APPIMAGE" %u`, the AppImage's own
  path, so the link handler survives; after a move, the next `--install-desktop` rewrites it.
- **No self-update:** no zsync update info for now. The update check (decision 5) says a release exists.

### 3. AUR

- **`mezzotint-bin` only,** from the release's Linux archive, `sha256sums` from its `.sha256` files. Building from
  source would mean a full Rust + GPUI build on every user's machine. `tools/aur.sh bump <tag>` and `check`
  (`makepkg --verifysource` + `namcap` in an Arch container); the owner pushes to the AUR. A from-source package is
  left to the community.

### 4. Checksums, SBOM, provenance

- dist's `checksum = "sha256"` (a `.sha256` per archive and a combined `sha256.sum`); the AppImage and Flatpak bundle
  add theirs. `cargo-cyclonedx = true` (a CycloneDX SBOM per release) and `cargo-auditable = true` (the dependency
  list embedded in each binary). `github-attestations = true` (free once public). All are dist settings: no custom
  scripting.

### 5. The update check

- **Switched off by a const until the repository is public:** `update::ENABLED`, as `directory::ENABLED`. While
  false the setting isn't drawn and nothing calls `check`. On since the repository went public (2026-12-08); a test
  build still never asks the real GitHub (`update_check_never_requests_in_tests`).
- **Off by default once on:** `prefs.json` `updates.check` is false; the owner turns on **Check for updates** in
  Settings › About.
- **One pinned request:** `GET https://api.github.com/repos/TerrorSquad/mezzotint/releases/latest`, the URL a const,
  `ALLOWED_HOST = "api.github.com"`, through `Net::polite_get` (the private-network guard, no cookies, no redirect off
  the host). Nothing personal is sent: `Accept: application/vnd.github+json` and `download::UA` only; no library id,
  no counts, no query. The answer is capped at 256 KiB; only `tag_name`, `html_url`, `draft`, `prerelease` and
  `published_at` are read, and an `html_url` off `github.com/TerrorSquad/mezzotint/releases/` is ignored.
- **When:** 60 s after the window opens and then daily, each only when the last check is over 24 h old
  (`update::due`, on the executor's clock); never before a library opens, under the cover or while locked. Plus
  **Check now**. A failure is quiet: About says "Couldn't check", and it tries again the next day.
- **Comparison:** semver (`semver`, already in `Cargo.lock`); `v` stripped; drafts and pre-releases ignored; newer
  only when strictly greater than `CARGO_PKG_VERSION`.
- **Never downloads.** About names the update path for the packaging detected (`flatpak update`, `brew upgrade`, the
  AUR helper, a new AppImage). A quiet banner on Galleries, once per new version, with **Release notes** and
  **Dismiss**; never a notification, never under the cover, never in the title.
- **Release notes is the second place the window opens a browser,** after Open the source page: `html_url` only,
  one open per click, through the same path as `listing::web_page`.
  (Amended by [0036](0036-guide-on-the-site.md): the guide and What's new on the website are the third.)

### 6. Settings › About

- The version, the build commit (`MEZZOTINT_BUILD_COMMIT`, else "local build"; no build date, for reproducible
  builds), the target, the packaging (`packaging::detect`: Flatpak, AppImage, Homebrew, AUR, archive, dev), the data
  folder, the licence (GPL-3.0-or-later) and **Third-party licences** (generated by `cargo about` into
  `assets/third-party.txt`, embedded; `third_party_lists_every_crate`), and the update section when `ENABLED`.
  **Copy details** copies version, build, target and packaging only: no paths, no library id.

### 7. macOS stays unsigned

- dist's `.tar.xz` per Mac target, no DMG, no universal binary. The Homebrew formula (`TerrorSquad/homebrew-tap`)
  installs `mezzotint` and `mezzotint-cli`; `mezzotint --install-app` adds the ad-hoc signed bundle. No cask until
  signing returns. The README covers right-click › Open and `xattr -dr com.apple.quarantine`.

### 8. Nothing ships outside the repository before it is public

- Homebrew, the AUR, Flathub and the update check all need public release assets; they wait for the repository to
  go public, not for a separate releases repository.

## Consequences

- A Flatpak permission, a request Mezzotint makes by itself, or a place the window opens a browser is a line in this
  ADR first; `finish_args_match_adr` and the update check's tests hold it.
- Flathub's reviewers will ask about `--filesystem=home` and `org.freedesktop.secrets`; decision 1's reasons answer.
- The Flatpak and a native install keep separate engines and data folders; the library lock and the "Open your
  existing library" offer cover the overlap. Keychain entries are shared.
- The packages are built and checked locally (containers for the AppImage, Flatpak, AUR and dist's Linux build)
  while the Actions budget is spent; the full `release.yml`, uploads and attestations are proven only on CI.
- macOS users see Gatekeeper's prompt on an archive until the app is signed.
