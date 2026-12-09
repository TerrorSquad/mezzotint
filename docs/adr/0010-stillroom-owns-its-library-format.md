# 0010. Stillroom owns its library format

- Date: 2026-11-29
- Status: Accepted

## Context

Stillroom's library format (the data folder's layout, `gallery.json` and the other per-gallery files, the sealed-file
format, the key derivation, keyed names) started as a copy of an earlier web app's, and the code was held to it byte
for byte: cross-checks ran that app's code from a checkout, its download rules were vendored as generated crates
that could not be edited here, and its names (environment variables, the sealed-file magic, key labels) were kept.
Nobody runs that app on a Stillroom library, and there are no libraries in the old format to keep opening. The
cross-checks tied every build to a second repository and a Node toolchain, and the vendored crates could not be
fixed or simplified where they live.

## Decision

- The library format is Stillroom's own. It is defined by this repo's code and tests, and may change.
- No test, tool or build step depends on another implementation: the cross-checks became plain tests with fixed
  values (insta snapshots, a fixture library in `crates/stillroom-core/tests/fixtures/`), and the vendored download
  rules became first-party code (`stillroom-sites`).
- Format identifiers are Stillroom's: the sealed-file magic `STILLRM1`, the HKDF labels `stillroom/content`,
  `stillroom/names`, `stillroom/db` and `stillroom/file`, the key-check text `stillroom-key-check-v1`, the
  `STILLROOM_*` environment variables (ADR 0007).
- From now on a format change that would stop an existing Stillroom library from opening comes with Stillroom's own
  migration (read the old shape, write the new one) and a test that opens a library in the old shape.

## Consequences

- The build needs no second checkout, no Node, and no staleness check; anything in the repo can be edited.
- The fixtures and fixed values in the tests are now what pins the format: a change that alters them is a format
  change and needs a migration, not just new snapshots.
- Libraries written by the earlier app's format (a different magic and labels) do not open; none exist.
