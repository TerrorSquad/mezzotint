# 0001. Mezzotint is its own repo, and its library is a plain folder on disk

- Date: 2026-11-29
- Status: Accepted

## Context

Mezzotint keeps a library of image galleries on disk, plain or encrypted, and must stay usable at 50k pictures. The
library should be a folder people can see, back up and move, not an opaque database, and the code should stay one
Cargo workspace with one set of hooks, releases and instructions.

## Decision

- Mezzotint is a single Cargo workspace (`crates/mezzotint-*`). The library is a data folder: `images/<gallery>/`
  (pictures named by content hash, `gallery.json` and the other per-gallery files), `thumbs/`, and Mezzotint's own
  folder `<data>/stillroom/` (index, preferences, jobs, pieces, cookies, favourites, subscriptions, archive).
- The rules that read gallery sites (page reading, names, cookies, robots.txt, retries, similar pictures) live in
  their own crate, `mezzotint-sites`, pure and tested on their own; mezzotint-core names it in one place.

## Consequences

- Everything that defines the library format is in this repo, and changes with its own tests (see
  [0010](0010-mezzotint-owns-its-library-format.md)).
- The per-gallery files are read again whenever a gallery changes on disk; the index (ADR 0002) is only a cache.
