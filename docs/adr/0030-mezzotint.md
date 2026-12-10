# 0030. The app is renamed Mezzotint

- Date: 2026-12-09
- Status: Superseded by 0034

## Context

The first release went out under an earlier name on 2026-12-09. The same day the owner found another free, offline
desktop library for image folders under that name, with the domain first. With one release out, no cask pushed and
nothing announced, renaming cost least now. Mezzotint (a printmaking technique of deep, soft tones) had no app of the
kind, free crate names (`mezzotint-*`), and `.app` / `.dev` domains apparently free.

## Decision

Everything a person sees is Mezzotint: the window, Help, the binaries `mezzotint` and `mezzotint-cli`, the crates
`mezzotint-*`, the app id `io.github.TerrorSquad.Mezzotint`, `Mezzotint.app`, the cask `mezzotint`, the
`mezzotint://` scheme, the `MEZZOTINT_*` environment variables, the User-Agent and robots.txt token, the repository
`TerrorSquad/mezzotint` and its website.

What existing libraries, keychains, backups and plugins depended on kept the earlier name: the library's own folder
and the config folder, the format identifiers of ADR 0010, the keychain entries, a backup's manifest and the plugin
ABI.

## Consequences

A library made under the earlier name opened in Mezzotint with no migration. ADR 0034 (2026-12-10) renamed those
too, with no compatibility.
