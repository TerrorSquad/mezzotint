# 0031. A rebuild file instead of copying every picture

- Date: 2026-12-10
- Status: Accepted

## Context

A full backup (ADR 0016) copies every picture: hundreds of gigabytes for a big library, too much for a cloud folder or
a second machine. Yet every downloaded gallery already records where each picture came from (`gallery.json`
`sources`, `files[].src`, `files[].page`), and Repair already fetches lost pictures from those addresses. The owner
asked for a periodic, encrypted copy of that record, kept where a sync program (Dropbox, OneDrive, Google Drive,
Syncthing) uploads it, from which a library can be rebuilt by downloading it again.

## Decision

Mezzotint writes a **rebuild file**, a sealed record of what the library downloaded, and can rebuild a library from one.

- **Encryption.** It is always sealed, with a **rebuild passphrase** the owner sets once (at least 12 characters,
  `passphrase::strong_enough`):
  - The key is Argon2id (m 64 MiB, t 3, p 4, a 16-byte salt) wrapping AES-256-GCM, the parameters of ADR 0016's
    passphrase.
  - It is not the library key: a plain library has none, and a new machine shouldn't need the recovery key to read the
    list of its own downloads.
  - To write by itself, Mezzotint keeps the derived key, never the passphrase, in the own file
    `<data>/mezzotint/rebuild.json`, along with the folder and the salt. That file is sealed with the library key when
    there is one; in a plain library it is plain like the rest of that library. It has an `OWN_FILES` row and goes in
    backups.
- **Format.**
  - **File name:** `mezzotint-rebuild-<yyyymmdd-hhmmss>.mzrebuild`. Nothing about the library is in the name.
  - **Bytes:** the magic `MZREBLD1`, then the Argon2id parameters as three little-endian `u32`s, the salt, a 12-byte
    nonce, and the AES-256-GCM ciphertext with associated data `mezzotint-rebuild-v1`.
  - **Read bounds:** `m` <= 1 GiB, `t` <= 20, `p` <= 16, a 16-byte salt and at most 64 MiB in all. Anything else is
    "damaged".
  - **Plaintext:** JSON, version 2, holding:
    - every gallery's title, sources, files (`src`, `page`), tags, note, and its hidden and safe marks;
    - collections, by gallery index;
    - subscriptions: address, kind, interval, night only;
    - unfinished downloads (version 2, 2026-12-10): the address of each download queued, running, paused or failed
      whose gallery folder isn't there yet (a Repair or a subscription's check is left out: its gallery or
      subscription brings it back), in the order they were added. Adding has no choice of gallery, so only the
      address is kept: an address a gallery already holds goes into it.

    Unknown keys are ignored, and a newer version is refused in plain words. Version 1 still reads (no downloads).
- **What it leaves out:** stars, ratings, colour labels, picture order and covers. Those key on content-id file names,
  which change when a site serves other bytes, so they need matching by `src` first.
- **Writing.**
  - **Where:** the folder the owner picked in Settings › Backup › **Rebuild file**. A folder inside the library is
    refused, as for Export.
  - **When:** 60 s after an open, then daily, only while unlocked and not covered. It writes only when the plaintext's
    SHA-256 differs from the last one written; **Write now** writes at once.
  - **Keeping:** the newest 5 rebuild files. Older files of exactly that name shape are removed, through `fsio`.
  - **Network:** no request of any kind.
- **Rebuilding.**
  - **Where it starts:** **Open rebuild file…** in the ☰ menu and the palette, and **Rebuild from a file…** on the
    first screen, which first makes the new library.
  - **Before anything is written:** the file is read with its passphrase and a summary shows the counts (galleries,
    sites, pictures and unfinished downloads) and the galleries with no address.
  - **On Download:**
    - every gallery is made under a free name, with its `gallery.json` as recorded;
    - then its tags, note and marks, collections and subscriptions, all through the library's ordinary writers;
    - then the unfinished downloads are added again through `Downloads::add`, as a click adds them;
    - then each gallery's Repair is queued, on the usual lanes, pace and archive.
  - **Undo:** one Undo removes only the folders it made, as an import's does. The downloads and subscriptions it
    added stay, as any download does.
  - **Not by itself:** opening a file never downloads; nothing reads one by itself.

## Consequences

- A library of any size can be rebuilt from a file of a few megabytes, provided the sites still serve the pictures.
  Pictures a site no longer has are lost, and the summary says so before Download.
- The rebuild passphrase is a second secret. Lost, the rebuild files are unreadable, but the library itself is
  unaffected.
- On disk, the derived key is as safe as the library: sealed in an encrypted library, plain in a plain one. Someone
  who can read a plain library can read its rebuild file anyway.
- `MZREBLD1`, `mezzotint-rebuild-v1` and the JSON shape are format identifiers: changing them makes older rebuild
  files unreadable.
