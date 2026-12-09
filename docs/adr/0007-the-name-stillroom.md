# 0007. Everything is named Stillroom

- Date: 2026-11-29
- Status: Accepted

## Context

The app needs one name that every visible and on-disk identifier follows, so a user, a script or a reviewer finds
the same word everywhere.

## Decision

- The app is **Stillroom**: the window title (constant, never a gallery's name), the texts, the crates
  (`stillroom-core`, `stillroom-app`, `stillroom-sites`, `stillroom-fake-site`), the binaries (`stillroom` and
  `stillroom-cli`), the Homebrew formula `stillroom`, the bundle id `io.github.TerrorSquad.Stillroom`,
  `Stillroom.app`, `stillroom.desktop`, the `stillroom://` scheme, the socket and runtime folder names, the app's own
  folder `<data>/stillroom/`, and the keychain entry (`stillroom://library-key`, username `STILLROOM_KEY`).
- Environment variables are `STILLROOM_*`: `STILLROOM_KEY`, `STILLROOM_ENV_FILE`, `STILLROOM_DATA_DIR`,
  `STILLROOM_IMAGES_DIR`, `STILLROOM_THUMBS_DIR` (the plain `DATA_DIR`, `IMAGES_DIR` and `THUMBS_DIR` are read after
  them), `STILLROOM_RUNTIME_DIR`, `STILLROOM_COOKIES`, `STILLROOM_USER_AGENT`, `STILLROOM_ALLOW_PRIVATE_NETWORK` and
  the pace settings (`STILLROOM_PAGE_DELAY_MS`, `STILLROOM_IMAGE_DELAY_MS`, `STILLROOM_MIN_FREE_MB`).
- The library format's identifiers are Stillroom's too (ADR 0010): the sealed-file magic `STILLRM1`, the key
  labels `stillroom/…` and the key-check text. The User-Agent and the robots.txt token name Stillroom.

## Consequences

- No other name is carried: there are no aliases or migrations from earlier names.
