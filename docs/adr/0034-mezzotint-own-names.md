# 0034. Mezzotint's own names

- Date: 2026-12-10
- Status: Accepted

## Context

ADR 0030 kept the earlier name wherever an existing library depended on it, so libraries opened with no migration.
The owner decided on 2026-12-10 that the earlier app is retired: assume no one is using it and there is no backwards
compatibility to chase.

## Decision

- Every name is Mezzotint's: the library's own folder `<data>/mezzotint/` and the config, state and cache folders,
  the keychain entries `mezzotint://library-key/<id>` (and `…-next/<id>`), a backup's `mezzotint-backup.json`, the
  plugin ABI (`mezzotint:plugin@0.1.0`, the `mezzotint-plugin` custom section), and the format identifiers of ADR
  0010 (the sealed magic, the HKDF labels, the key-check text, the passphrase wrap's associated data).
- No migration, no reader for the old shapes, no upgrade: a library made before this release doesn't open in it
  (export what you want with the earlier release first). Code that only read an older shape goes with it.
- `no_old_names` (core's `repo_files`) fails when either earlier name appears in a tracked file, `CHANGELOG.md`'s
  past releases aside.

## Consequences

From the next release on, CLAUDE.md's rule applies again: a change that would stop an existing library opening needs
a migration and a test that opens the old shape.
