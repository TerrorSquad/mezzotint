# 0002. Mezzotint keeps an index, SQLCipher with the db sub-key

- Date: 2026-11-29
- Status: Accepted

## Context

Listing 300 galleries by reading every gallery's files each time is too slow for a 50k-picture library. A cache
rebuilt from the files and kept in step by per-gallery stamps avoids that, as long as the files stay the truth.

## Decision

- Mezzotint keeps its cache at `<data>/mezzotint/index.db` (tables `galleries` and `pictures`), only ever read from
  the files. `list_galleries` / `read_gallery` answer from it after a stamp check per gallery.
- A stamp is the mtimes (ms) of the gallery folder, its stamped JSON files and `thumbs/<gallery>`, joined with ':';
  '' (always read again) when any is from the last 2 s. A changed stamp reads the gallery again; a folder gone from
  disk drops its rows.
- With a key it is SQLCipher 4 (rusqlite `bundled-sqlcipher-vendored-openssl`), keyed with the raw db sub-key
  (`PRAGMA key = "x'<hex>'"`, first statement), checked by a read. No key: plain.
- A locked library (key missing or wrong) never opens or creates it. If a plain index (and its -wal/-shm) is left
  from before the library was encrypted, it is removed: it holds titles in the clear.
- Once the key is known to open the library (`key-check` passes, or there is none), the index is only a stale cache
  when it won't open: damaged, made with another key, encrypted while no key is loaded, or plain while one is. It is
  deleted and rebuilt from the files (with the loaded key, or plain). A lock held by another connection past the
  busy timeout is the one exception: reported, never deleted under it. That is safe only because the index is a
  cache of files Mezzotint reads, holding nothing of its own. Writes take the lock up front (`BEGIN IMMEDIATE`), so
  two connections never fail each other with `SQLITE_BUSY_SNAPSHOT`.

## Consequences

- If the index ever stores something only it knows (views, history), the "rebuild when plain meets a key" rule must
  become a rekey.
- Writing a file the index doesn't read (`hashes.json`) changes the folder's time and resyncs that gallery.
