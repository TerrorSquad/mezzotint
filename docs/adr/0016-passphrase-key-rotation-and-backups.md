# 0016. A passphrase wraps the key; key changes and encrypting are one journaled conversion; backups are sealed copies

- Date: 2026-12-01
- Status: Accepted; amended 2026-12-22 (below): passphrase first, backups carry `passphrase.json`, at least 12
  characters

## Amended 2026-12-22

The owner's decisions for Milestone 34, "Passphrase first" (plan `drafting-table/mezzotint/plans/2026-12-22-m34-passphrase-first.md`),
replacing the parts of the decision below they touch. The original text is kept as it was written, for the
reasoning. What doesn't change: files stay sealed with the random 256-bit key (ADR 0010), the passphrase wraps it
exactly as below, a library made before stays as it is (no conversion), and the keychain, `MEZZOTINT_KEY`, the
`.env` and the CLI still read the key. The key is never derived from the passphrase: a change of passphrase would
then seal every picture again, a weak passphrase would be the key itself, and a key change would lose its meaning.

1. **Encrypt asks for a passphrase, not the key.** The Encrypt dialog asks for a passphrase twice; the key is made
   and wrapped without being shown. Save in keychain stays (with it the library opens without typing). The "type
   the last 6 characters" check goes: the passphrase typed twice is the check.
2. **The key becomes the recovery key.** After the passphrase, one step shows it under **Recovery key** ("Save it in
   a password manager or on paper. It is the only way back in if you forget the passphrase.") with **Copy** and
   **I saved it**. **Skip** is allowed behind a plain warning ("If you forget the passphrase, the pictures can never
   be opened again."). Settings › Security keeps **Show the recovery key**, behind the passphrase.
3. **Key needed asks for the passphrase.** The field reads **Passphrase**, with a **Use the recovery key** link that
   switches the same field. A library with no `passphrase.json` (made before, or its passphrase removed) asks for
   the recovery key. "One field, one answer" below still holds for what the field accepts.
4. **Backups carry `passphrase.json`**, replacing "`passphrase.json` is never copied" below. With the recovery key
   skippable, a backup that opened with the key only would often open with nothing the owner has. The cost: whoever
   holds the backup can guess the passphrase offline, each guess slowed by Argon2id (m 64 MiB, t 3, p 4); decision
   5 counters it, and the threat model and Help's `encryption` topic say so. A removed passphrase stays in a backup
   made before (marked `gone` by the next run: nothing is deleted at the destination), and so does a changed one
   until the next run copies the new file over it. `Backup::check` reads the copy within the wrap's bounds, beside
   its digest. Restore places the backup's `passphrase.json` in the library's own folder only when the library has
   none, never over one, and not when the backup's last run found it gone. It needs no key comparison of its own:
   a restore already refuses a library under any other key (galleries are copied as sealed, never sealed again on
   the way in), so the wrap always opens the library it lands in. The copy must match the manifest's digest and is
   written 0600.
5. **A stronger passphrase: at least 12 characters** (`passphrase::strong_enough`, replacing `MIN_LEN`'s 10
   characters): characters, not bytes, once trimmed. Nothing else is required (no symbols, no mixed case); the hint
   says four or more words make a good one. A first draft also let in "four words" by count, but four real words are
   already 12 characters, so that clause only admitted weak ones such as "a b c d"; it was dropped. It applies when a passphrase is set or changed (`set`,
   `set_next`), never when one opens the library: a 10-character passphrase set before still opens.
6. **Words.** "Library key" becomes "recovery key" wherever a person reads it (Help, labels, errors, the CLI's
   messages about a sealed library); the code keeps `Key`. The copy lint's `SYNONYMS` maps "library key" to
   "recovery key", so it can't creep back.

## Context

An encrypted library has one secret, a 32-byte key written as 44 characters of base64. It is hard to remember, so
owners keep it in the environment, a `.env` or the keychain, all of which open the library without asking anyone.
Milestone 18 adds a passphrase someone can remember, a way to change the passphrase or the key itself, encrypting a
plain library in place, backups on another drive, and pictures in and out (import, export). Each touches the key or
writes outside the usual paths, so the rules are set down together here.

## Decision

- **The passphrase wraps the key, it doesn't replace it.** `<data>/stillroom/passphrase.json` holds the key text
  sealed with AES-256-GCM under a key Argon2id makes from the passphrase:
  `{"v":1,"kdf":"argon2id","m":65536,"t":3,"p":4,"salt":"<32 hex>","nonce":"<24 hex>","wrapped":"<hex>"}`,
  associated data `stillroom-passphrase-v1`, mode 0600, written atomically (temp file, then rename). The key stays
  the library's one secret: changing the passphrase rewrites one small file, and the key still opens the library
  when the passphrase is forgotten. Only a key that opens `key-check` is ever wrapped.
- **Argon2id parameters:** m = 64 MiB, t = 3, p = 4 (RFC 9106's second recommended option), a 16-byte salt from the
  OS, a 32-byte output. They are stored in the file, so they can rise later without a format change, and bounded
  when the file is read (m ≤ 1 GiB, t ≤ 20, p ≤ 16, exactly 16 bytes of salt, a 12-byte nonce, a 60-byte wrap,
  version 1, kdf `argon2id`, the file under 64 KiB): anything else is "damaged" before Argon2 runs, so a planted
  file can't make Mezzotint allocate or loop without limit; the file is read through one bounded open. A passphrase
  is at least 10 characters and not only whitespace. The passphrase,
  the derived key and the unwrapped text live in `Zeroizing` buffers and never reach `Debug`, a log or an error.
- **One field, one answer.** Key needed's field takes a key or a passphrase: text that parses as a key and opens
  `key-check` is the key; otherwise, when `passphrase.json` exists, it is tried as the passphrase off the UI thread
  (Unlock spins for about half a second). Argon2 runs whatever the text's length, and a wrong passphrase and a
  wrong key say the same thing ("That key or passphrase doesn't open this library."), so the answer tells nothing
  of which was tried. The field is made anew after every attempt. Save in keychain saves the unwrapped key, never
  the passphrase.
- **A passphrase is a typed source** (ADR 0008): after an auto-lock it opens the library like a typed key, and
  `MEZZOTINT_KEY`, `.env` and the plain keychain entry stay unread.
- **Encrypting and rotating are one conversion engine** (milestone 18, Task 2): gallery by gallery into
  `.converting/` and swapped in, with a plain journal (`<data>/stillroom/convert.json`) that holds nothing secret,
  resumable at every step. A gallery is converted whole or not at all. While the journal exists the library can't
  be opened (`LibraryError::Converting`), so nothing acts on a half-converted library. The download archive keeps
  its own random digest key, stored sealed by the library key and sealed again by a conversion, so its digests stay
  valid and pictures removed before a conversion don't download again.
  - The engine (`crates/mezzotint-core/src/convert/`): `begin` refuses a running conversion, a wrong old key, an
    encrypted library to encrypt, a symbolic link anywhere in the galleries or among the own files it converts (the
    folders it leaves alone, such as a linked `models/`, aren't entered), anything in the thumbnails folder that
    isn't a gallery's folder of thumbnails (listed: a custom `THUMBS_DIR` may be shared), or free space under the
    largest gallery + 10 % + 100 MB; it writes `key-check-next` (read back) before the journal, then drops the
    index (the index's `looks` table with it: colours and vectors are keyed by plain picture names, so they are made
    again by the indexer rather than carried over under names that would stay plain).
    `resume` checks the new key against `key-check-next` (`KeyMismatch`), converts what is left and commits. A
    gallery's steps: build under `.converting/<n>` (its slot in the journal; pictures streamed and renamed to their content id under the
    new key, every JSON file with old picture names replaced in keys and values, other files sealed again; each file
    read back), keep the renames sealed in `stillroom/convert-names/` (for job items), move the original to
    `.converting/<n>.old`, move the build in, record, then remove the original and the thumbnail files in
    `thumbs/<g>` (only files shaped as Mezzotint's thumbnails; the folder goes when that empties it). A stop before the
    record redoes the gallery from the original (or finishes the swap if the original was already moved aside);
    after it, only the removal is left. Tests stop after every step and resume to the same library.
  - Encrypting names each gallery folder (and each `.trash/<ms>-<g>`) with a fresh 10-character id and sets
    `gallery.json` `title` to the old folder name when it has none (writing a `gallery.json` when there is none).
    Folders the library format doesn't make (`Not_A_Gallery`) are refused by an Encrypt and listed, since their
    plain names would stay.
  - Own files: everything under `<data>/stillroom/` is sealed again file by file (a file the new key opens is
    skipped after a stop) except the index, `models/`, `partial/` (emptied), `passphrase.json` (Task 3 rewraps it),
    `library-id.json` (plain on purpose, below), the journal and `sites/*.toml`. `OWN_FILES` lists the own files
    that must end up sealed (prefs, cookies, subscriptions, saved searches, `not-same.json`, jobs, favourites, site
    files): a new own file gets a row. `FOLDER_REFS` lists the fields naming gallery folders (collections'
    `galleries`, a job's `name`); subscriptions and favourites folders name addresses, so they have none. In the
    data folder `collections.json` is sealed (and renamed through `FOLDER_REFS`) and so is each `sessions/*.json`
    (a site's sign-in cookies: an Encrypt seals them, so no cookie stays readable; the reader opens either);
    `settings.json` and `profiles.json` are sealed again only when they are sealed already, as otherwise the library
    couldn't read them after a key change (they are read, never made, by Mezzotint).
  - The archive (controller ruling, 2026-12-01, over the plan's "rebuild from `gallery.json`"): its digest key is
    `archive/digest-key`, `{"v":1,"key":"<64 hex>","over":"identity"|"sha256"}` sealed with the library key. A keyed
    library without one digests under the names sub-key as before; a rotation writes that key into the file (so
    every record stays valid) or seals the file again; an encryption writes a fresh random key over SHA-256 and
    turns each plain record `d` into `HMAC(key, "archive\0" || d)`, which is what a lookup computes from then on.
- **The order of key writes** (Task 3): the new key is written where the owner chose (the keychain, the `.env` it
  came from, the passphrase file's `next`) and a sealed `key-check-next` is on disk before the first file changes;
  the old key stops being needed only at the commit, when the last file is converted and `key-check-next` replaces
  `key-check`. The `.env` rewrite touches only the `MEZZOTINT_KEY` and `MEZZOTINT_NEXT_KEY` lines, and leaves the
  file readable by its owner only (0600). The journal stays until every chosen place holds the new key: a place that
  won't take it (a full disk, a refused keychain) leaves the Converting screen on its failure with Carry on, which
  moves the key again; only then does `finish_commit` remove the journal. Until it does, start-up comes back to the
  Converting screen, which reads the next-key places, so the new key is never left only in a place Mezzotint stops
  reading.
- **Keychain entries are per library:** `stillroom://library-key/<library id>` and
  `stillroom://library-key-next/<library id>`, the id from `<data>/stillroom/library-id.json` (32 random hex
  digits, made the first time a key is saved there or a backup is made). The id is plain even in an encrypted
  library: it is no secret, and the entry is read before any key is known. So a conversion, a Save in keychain or a
  start-up tidy of one library never reads, replaces or deletes another library's key. With no journal, start-up
  removes what a Start left without beginning (an orphaned `key-check-next`, the passphrase's `next`, this
  library's next-key entry); the `.env`'s `MEZZOTINT_NEXT_KEY` line only when that file's `MEZZOTINT_KEY` opens this
  library. A key kept in the keychain is replaced there by a rotation: its box can't be unticked.
  Resuming after a stop or a crash asks for the new key first and the old one only if the new key doesn't open
  `key-check` yet (the commit not having happened): asked the other way round, an owner whose crash came after the
  commit was asked for an old key that opens nothing. `crash_matrix_*` holds it for every owner setup, both kinds
  and every crash point. At start, a key in the shell that no longer opens the library (it was rotated, and the
  shell can't be rewritten) doesn't hide the keychain's key that does; a shell key that opens it still wins.
- **Backups are sealed copies with a sealed manifest** (Task 4): the sealed files as stored, never decrypted, plus a
  manifest of sizes and SHA-256 digests sealed with the key; checked after copying, unchanged files skipped by size
  and time, nothing ever deleted at the destination. `passphrase.json` is never copied: a backup opens with the key
  only, so a lost drive is never an offline guess at a passphrase away from the key, and a removed or changed
  passphrase doesn't live on there. Restore adds galleries under free names, never over one; one that fails partway
  still reports (and offers to undo) the galleries already back.
- **A Move import** removes an original only after its copy read back as itself and the whole gallery (its pictures,
  `gallery.json`, the folder entries) is synced to disk.
- **Export warns every time for an encrypted library** (Task 5): it is the one place plain pictures leave the
  library on purpose, so each export says "This copy is not encrypted. Anyone who can open the folder can see these
  pictures." with **Export anyway**. A plain library's export never asks.

## Consequences

- One more file in the data folder can open the library, as strong as the passphrase chosen; Argon2id makes each
  guess cost 64 MiB and three passes. Removing the passphrase deletes the file; the key still works. Remove is
  refused while no other key here opens the library (the environment, a `.env`, the keychain): the dialog says "The
  passphrase is the only way into this library on this computer." and offers Save in keychain and Show the key.
  Settings › Security holds the library weakly, so nothing it starts writes after an auto-lock.
- Changing the key renames every picture (names are content ids under the key) and drops caches (the index with
  its looks, thumbnails, partial downloads), which are built again: with Search by look on, the indexer looks at
  every picture again.
- A place that keeps refusing the new key (a keychain that reads but won't write) keeps the library closed on the
  Converting screen until it takes it: safe (nothing is lost, and Carry on tries again), but there is no way to
  drop that place from there yet.
- The id in `library-id.json` is tied to its folder (a digest of the data folder's real path, never the path;
  salted with the id and left off backups since ADR 0019): a
  copied or moved folder makes an id of its own, remembers the earlier ones (`was`), and finds its key under them
  or under the one shared `stillroom://library-key` entry that Mezzotint used before entries were per library, each
  only when it opens this folder's `key-check`, then copies it into its own entry. The shared and earlier entries
  are never changed or removed. A backup made under an earlier id is still this library's. The start-up tidy
  removes a next-key entry only when its key opens nothing here, and never while a Start is writing its places.
- The Converting screen holds the old and the new key while it runs and has no auto-lock (no library is open to
  lock); quitting lets them go, and the run carries on next time.
- A `MEZZOTINT_KEY` in the shell that a rotation retired stays where it is (the shell can't be rewritten): the
  window passes over it when the keychain's key opens the library, but anything reading keys in `find_key`'s order
  (a future command-line tool) still takes it first.
- Tests run Argon2 with tiny parameters (`m 64, t 1, p 1`) except one at the real cost; `argon2` and `blake2` are
  optimised in debug builds so that one stays fast.
- Left out, each easy to add later: a strength meter, hardware-key unlock, scheduled backups, pruning a backup.
