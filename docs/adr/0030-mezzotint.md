# 0030. Stillroom is renamed Mezzotint

- Date: 2026-12-09
- Status: Accepted

## Context

Stillroom 0.1.1 went out on 2026-12-09. The same day the owner found stillroom.cc: another free, offline desktop
library for image folders (Windows), at 1.0 since 2026-11-18, with the name and the domain first. Journal, music and
ambient-sound apps share the name too. With one release out, no cask pushed and nothing announced, renaming cost
least now. Mezzotint (a printmaking technique of deep, soft tones) had no app of the kind, free crate names
(`mezzotint-*`), and `.app` / `.dev` domains apparently free.

## Decision

Everything a person sees is Mezzotint: the window, Help, the binaries `mezzotint` and `mezzotint-cli`, the crates
`mezzotint-*`, the app id `io.github.TerrorSquad.Mezzotint`, `Mezzotint.app`, the cask `mezzotint`, the
`mezzotint://` scheme, the `MEZZOTINT_*` environment variables, the User-Agent and robots.txt token, the repository
`TerrorSquad/mezzotint` and its website.

What existing libraries, keychains, backups and plugins depend on keeps the old name, unchanged:

- the library's own folder `<data>/stillroom/` (`paths::OWN_DIR`), and with it the config folder's `stillroom/`
  (the remembered data folder, `desktop.json`);
- the format identifiers of ADR 0010: the HKDF labels `stillroom/content|names|db|file`, `stillroom-key-check-v1`,
  the passphrase wrap's `stillroom-passphrase-v1`, the library id's `stillroom/library-folder` salt;
- keychain entries: `stillroom://library-key/<id>` (and `…-next`) under the account `STILLROOM_KEY`;
- a backup's `stillroom-backup.json`;
- the plugin ABI: the WIT package `stillroom:plugin@0.1.0`, the `stillroom-plugin` custom section, the plugin crates
  `stillroom-plugin-*` and their remapped `/stillroom` build path, so the committed plugins stay byte for byte.

Nothing reads the old environment names or scheme: nobody relied on them yet. What's new says so: set
`MEZZOTINT_KEY`, and drag the bookmarklet to the bookmarks again.

## Consequences

A Stillroom library opens in Mezzotint with no migration. Someone looking inside the data folder still sees
`stillroom/`; changing it would need a migration and a test that opens the old shape, for no gain.
