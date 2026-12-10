# 0007. Everything is named Mezzotint

- Date: 2026-11-29
- Status: Accepted

## Context

The app needs one name that every visible and on-disk identifier follows, so a user, a script or a reviewer finds
the same word everywhere.

## Decision

- The app is **Mezzotint**: the window title (constant, never a gallery's name), the texts, the crates
  (`mezzotint-core`, `mezzotint-app`, `mezzotint-sites`, `mezzotint-fake-site`), the binaries (`mezzotint` and
  `mezzotint-cli`), the Homebrew formula `mezzotint`, the bundle id `io.github.TerrorSquad.Mezzotint`,
  `Mezzotint.app`, `mezzotint.desktop`, the `mezzotint://` scheme, the socket and runtime folder names, the app's own
  folder `<data>/mezzotint/`, and the keychain entries (`mezzotint://library-key/<id>`, username `MEZZOTINT_KEY`).
- Environment variables are `MEZZOTINT_*`: `MEZZOTINT_KEY`, `MEZZOTINT_ENV_FILE`, `MEZZOTINT_DATA_DIR`,
  `MEZZOTINT_IMAGES_DIR`, `MEZZOTINT_THUMBS_DIR` (the plain `DATA_DIR`, `IMAGES_DIR` and `THUMBS_DIR` are read after
  them), `MEZZOTINT_RUNTIME_DIR`, `MEZZOTINT_COOKIES`, `MEZZOTINT_USER_AGENT`, `MEZZOTINT_ALLOW_PRIVATE_NETWORK` and
  the pace settings (`MEZZOTINT_PAGE_DELAY_MS`, `MEZZOTINT_IMAGE_DELAY_MS`, `MEZZOTINT_MIN_FREE_MB`).
- The library format's identifiers are Mezzotint's too (ADR 0010): the sealed-file magic, the key labels
  `mezzotint/…` and the key-check text (ADR 0034). The User-Agent and the robots.txt token name Mezzotint.

## Consequences

- No other name is carried: there are no aliases or migrations from earlier names.
