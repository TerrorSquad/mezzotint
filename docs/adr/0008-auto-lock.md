# 0008. Auto-lock is a full close; after a lock only a typed key or a presence-checked keychain item opens it

- Date: 2026-11-29
- Status: Accepted

## Context

An encrypted library should lock itself after some idle minutes and when the computer goes to sleep (both off by
default, `prefs.json` `autoLock`). Locking has to mean something: the key and what was decrypted with it must
leave the process, and opening it again must take more than sitting down at the desk.

## Decision

- **What a lock protects:** the key and the decrypted pictures in this process's memory, and the screen. The lock
  is a full close, not a cover: every `Arc<OpenLibrary>` is dropped (grids, viewer, thumbnail caches, GPU atlas
  images, Find views) and the download engine is shut down, so `Key`'s `ZeroizeOnDrop` runs and the SQLCipher
  connection closes. `engine_shutdown_releases_library` (mezzotint-core) pins that nothing of the engine keeps a
  handle after `Downloads::shutdown()` and drop, with a finished Find read, a running job and an archive flush.
- **What it doesn't protect:** a key the owner put in the environment (`MEZZOTINT_KEY`) or a `.env` stays readable
  there; a memory dump taken while unlocked; anything another program copied out.
- **Kept in memory across a lock, on purpose:** `mezzotint://` arrivals still waiting to be confirmed go back to the
  in-memory inbox (addresses only, never written to disk), so they show again after unlock. If the owner opens
  another folder instead, they land in that library's Downloads panel, still waiting for a click. The app's own
  `prefs.json` settings stay loaded too (appearance, the auto-lock settings, the gallery-name pattern): they hold no
  key and nothing decrypted from the library.
- **SQLCipher (4.20.0, the bundled `sqlcipher.c`):** closing the connection runs `sqlcipher_codec_ctx_free`, which
  frees the read and write cipher contexts through `sqlcipher_cipher_ctx_free`. That frees `key`, `hmac_key` and
  `pass` with `sqlcipher_free`, which overwrites each block with random bytes (`xoshiro_randomness`) before
  releasing it, on the private heap and on the fallback path alike (the build doesn't set `SQLCIPHER_OMIT_MALLOC`).
  So the derived keys don't outlive the connection. `cipher_memory_security` (wiping every page buffer SQLite
  frees) stays off: it costs speed on every query and the page cache goes with the connection anyway.
- **Unlocking after a lock** never reads `MEZZOTINT_KEY`, `.env` or the plain keychain entry again (`lock::unlock_sources`):
  they would open it for whoever sits at the desk. Only a typed key, or a keychain item the OS reads after checking
  the person.
  - **Linux:** the typed key only. The Secret Service checks nobody at read time, so `unlock::available()` is false.
  - **macOS:** the route in order of preference, all through security-framework 3.7's safe API (no `unsafe`, no
    LocalAuthentication bindings, never the `security` command with the key on its command line):
    1. a generic password (`mezzotint-unlock` / `MEZZOTINT_KEY`) with `USER_PRESENCE` access control, so every read asks
       for Touch ID or the login password;
    2. if macOS refuses that for the ad-hoc-signed bundle (`errSecMissingEntitlement`, -34018: the data-protection
       keychain wants a signing team), a legacy item trusting no application. security-framework 3.7 has no safe
       API for an item's access list, so this route isn't open;
    3. otherwise the typed key.
  - **The spike's outcome:** no Mac was at hand when this was written, so route 3 ships: `unlock::available()` is
    false on macOS too. Route 1 is written (`unlock::save` / `read`, macOS only) with a by-hand test
    (`unlock_round_trip`, ignored) to run from `mezzotint --install-app`'s bundle and from the bare binary. If it
    works from both, `available()` turns true on macOS in a follow-up that records it here.
- **Triggers:** GPUI (gpui-pre 0.3.14) exposes system sleep (`App::on_system_sleep`: macOS
  `NSWorkspaceWillSleepNotification`, Linux logind `PrepareForSleep`) but not screen lock. Sleep locks (when on);
  screen lock is covered by the idle timer. Listening to logind's `Lock` on Linux, or a distributed-notification
  observer on macOS (which needs `unsafe`), is left for later.
- **Idle maths** (`lock::idle_left`) is pure, on GPUI's executor clock. A slideshow playing in the active window
  holds the idle lock off, as a video player holds off the screen saver; with the window inactive the clock runs.

## Consequences

- A lock costs a reopen (index, thumbnails warmed again) on unlock; downloads pause at the lock and carry on after.
- On macOS, until route 1 is confirmed on a Mac, unlocking after a lock means typing the key.
- Locking writes nothing beyond the engine's ordinary shutdown saves (jobs, cookie jar, archive segment). One
  exception in timing, not in kind: a lock that comes while the index sync after an open is still running (a sleep
  right after unlocking) lets that sync finish writing the index before its handle, and so the key, is let go. The
  sync's result is ignored, and the library is locked meanwhile. The engine's own background work lets go at once:
  the first-run archive import stops between two galleries (and isn't marked done, so the next start imports
  again; `shutdown_cuts_long_import_short`), and a listing check's waiting thread sees the shutdown within a second.
- `lock::unlock_sources` is the one policy: opening reads the environment, `.env` and the plain keychain entry only
  when it allows them, and Unlock with an empty field falls back on the presence-checked item only when it allows
  that. The app remembers a lock until the library opens again, so a problem screen in between (another Mezzotint
  holding the library, another folder chosen) still takes no key from them.
