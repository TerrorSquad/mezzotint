# Mezzotint's threat model

This is the long form of the guide's [Encryption](../guide/encryption.md) page, which is the short version on
Mezzotint's website; this page says the same things in more detail, for people reading the repository. Where the two
disagree, one of them is wrong: `threat_model_matches_guide` checks the facts they share.

Every defence below names the tests that hold it ("Held by"), so you can check the claim yourself.
`threat_model_tests_exist` fails when one of those tests is renamed or removed. A claim with no test is not made here.

To report a weakness, see [SECURITY.md](../../SECURITY.md). Never in a public issue.

## What Mezzotint keeps

In the library's data folder (the format is Mezzotint's own, [ADR 0010](../adr/0010-mezzotint-owns-its-library-format.md)):

- pictures and their thumbnails;
- the files beside them in each gallery: stars, the order, notes, tags, covers, set-aside pictures;
- the index (an SQLite database) and what Search by look notes of each picture;
- Mezzotint's own files: settings, downloads and their jobs, cookies and site sign-ins, subscriptions, the
  download archive, saved searches, labels, smart folders, rules, imported themes and installed plugins.

Outside it: the key, wherever you keep it (the system keychain, a `.env` file, the `MEZZOTINT_KEY` setting, or
your head), and, when you set one, a passphrase file that opens the key.

## How a library is sealed

An encrypted library is sealed with a key: a long random string only you hold.

- Every file Mezzotint seals is AES-256-GCM, in chunks, each file starting `MZTSEAL1`. A changed, cut or reordered
  chunk fails to open; a wrong key opens nothing. The index is an SQLCipher database under a key derived from
  yours. Gallery folder names become random ids.
  Held by: `flipped_byte_fails`, `truncated_fails`, `swapped_chunks_fail`, `wrong_key_fails`,
  `sub_keys_are_fixed`, `existing_seals_open`, `own_json_is_sealed_and_named_safely`.
- No key, or a wrong one: Mezzotint opens nothing and writes nothing.
  Held by: `wrong_key_writes_nothing`, `open_locked_writes_nothing`, `wrong_key_opens_nothing_writes_nothing`.
- Encrypting a plain library, or changing the key, seals every file again, gallery by gallery, and can stop and
  carry on; no readable file of the library is left in its folder when it ends
  ([ADR 0016](../adr/0016-passphrase-key-rotation-and-backups.md)).
  Held by: `nothing_plain_left`.
- A passphrase wraps the key with AES-256-GCM under Argon2id (m 64 MiB, t 3, p 4), in a file only you can read.
  It opens the library instead of the key; the key still works without it.
  Held by: `passphrase_roundtrip` (the file is 0600), `new_wraps_use_the_real_cost`, `wrong_passphrase`, `params_bounded`,
  `oversized_file_is_damaged_without_reading_it_whole`.
- **Try the recovery key…** reads `key-check` and `passphrase.json` only, and writes nothing but when to ask again
  (`prefs.json`'s `security.recoveryCheck`); what was typed is let go after the one try.
  Held by: `wrong_text_says_so_and_changes_nothing`, `try_text_reads_only`, `field_cleared_after_try`.
- The keychain keeps each library's key under that library's own id; nothing done for one library reads, replaces
  or removes another's.
  Held by: `another_library_never_touches_this_ones_keychain`, `library_id_tied_to_its_folder`.
- The download archive remembers digests of picture addresses, never the addresses, in sealed segments
  ([ADR 0009](../adr/0009-subscriptions-and-archive.md)).
  Held by: `segments_sealed_no_addresses`.
- Cookie values never reach a log, an error or `Debug` output, and `cookies.json` is sealed and readable only by you.
  Held by: `jar_debug_hides_values`, `cookies_json_sealed_0600`.

## Whom it guards against

### Someone with the disk, or a backup, while the library is locked

The sealing above. A lock is a full close: the key is let go, the index closed, and after a lock no key is taken
from the environment or a `.env` again, only a typed one (or Touch ID on a Mac)
([ADR 0008](../adr/0008-auto-lock.md)).
Held by: `lock_drops_every_library_handle`, `unlock_ignores_env_after_lock`, `unlock_sources_after_lock`,
`problem_after_lock_never_reads_env`, `key_field_made_anew`, `locked_screen_shows_nothing_of_the_library`.

A backup carries the passphrase file, so it opens with the passphrase alone
([ADR 0016](../adr/0016-passphrase-key-rotation-and-backups.md), amended 2026-12-22). Whoever holds the backup can
try passphrases against it, offline, each guess slowed by Argon2id (m 64 MiB, t 3, p 4). So a new passphrase is at
least 12 characters, and a shorter one never opens the library. A restore brings the passphrase back only
to a library under the same key that has none, never over one it has, and the backup's check reads the file.
Held by: `backup_carries_passphrase`, `backup_check_reads_passphrase`, `strong_enough_is_twelve_characters`,
`restore_opens_with_passphrase_only`, `restore_keeps_existing_passphrase`.

The command-line tool takes a key only from the environment, a `.env` file or standard input, never from an
argument, and never prints it.
Held by: `cli_key_stdin`, `cli_key_never_in_output`, `cli_key_not_left_in_memory`.

### Another user on the same computer

The socket a second launch hands addresses to lives in a folder only you can open, and is refused when that folder
isn't yours; nothing listens on the network.
Held by: `runtime_dir_modes`, `foreign_fallback_dir_refused`, `open_runtime_dir_refused`, `no_web_server`,
`oversized_and_slow_messages_dropped`.

### A web page that opens a `mezzotint://` link

Any page can open one, so an arriving address never acts alone: nothing is downloaded or requested until you click
in the arrivals panel, and arrivals wait behind quick-hide's cover
([ADR 0022](../adr/0022-on-the-desktop.md)).
Held by: `arrival_requests_nothing`, `list_page_waits_for_click`, `arrivals_wait_behind_cover`.

A link or a paste can never open a file on your computer: a `file://` address inside either is dropped and counted.
Only a picture handed to Mezzotint by your desktop's Open with opens, and only in the plain viewer
([ADR 0042](../adr/0042-ways-in.md)).
Held by: `scheme_link_never_opens_a_file`, `paste_never_opens_a_file`.

### The browser extension's host

A browser starts Mezzotint as the extension's native host only with its own two launch shapes (Chrome's caller
origin, Firefox's extension id), and the host's manifest allows only Mezzotint's extension. It reads one message of at
most 1 MiB, keeps only `http` and `https` addresses, hands them over the same socket a second launch uses (where they
wait for a click like any arrival) and exits: never a local file, never a window, and nothing on its output but the
answer. No cookie reaches it.
Held by: `never_hands_a_file`, `launched_by_browser_shapes`, `oversized_frame_refused`, `writes_nothing_but_frames`.

### A hostile file you import

The files beside imported pictures (XMP sidecars, Hydrus and gallery-dl text and JSON files, an Eagle library's JSON)
are untrusted input, read with size caps: an XMP file with a document type declaration is refused, one over its cap
isn't read, an Eagle item whose name reaches outside its folder is refused, and tags and folders are capped.
Held by: `xmp_dtd_refused`, `xmp_over_cap_refused`, `eagle_item_path_refused`, `eagle_folders_are_capped`,
`fuzz_corpus_replays`.

### A hostile site

Every request goes through one network path that refuses private and local addresses at every hop, obeys
robots.txt and Retry-After, and never requests a thumbnail address. Site definitions carry no credentials and read
pages only on the address' own site.
Held by: `only_net_names_reqwest`, `private_redirect_refused`, `private_literal_refused`,
`resolver_refuses_private`, `robots_blocks_pages`, `thumbnail_never_requested`, `credential_names_refused`,
`off_site_page_refused`.

A search box's words reach the index only as bound parameters, never as SQL text.
Held by: `sql_has_no_user_text`.

### A hostile plugin

Plugins run in a WebAssembly sandbox with no WASI, capped memory and time, and nothing kept between calls; nothing
is granted by default; a call outside its grants is denied; it never sees a hidden gallery; its network reads go
through the same path, only to hosts you ticked ([ADR 0023](../adr/0023-plugin-host.md),
[ADR 0025](../adr/0025-site-decoder-plugins-rules-directory.md)).
Held by: `wasi_import_refused`, `memory_is_capped`, `spin_is_interrupted`, `no_state_between_calls`,
`install_dialog_grants_nothing_by_default`, `ungranted_call_denied`, `plugin_never_lists_hidden`,
`reveal_not_passed_to_plugins`, `plugin_get_only_granted_hosts`, `plugin_get_private_refused`,
`plugins_name_no_network_crate`, `trap_applies_nothing`.

### Someone looking over your shoulder, or a screen share

Quick-hide covers the window; the title is always "Mezzotint"; hidden galleries show nowhere until revealed, and a
reveal ends at a lock, the cover, the panic key or closing the window
([ADR 0019](../adr/0019-out-of-sight.md)). The tray and the dock carry counts only, never a name.
Held by: `quick_hide_covers_window`, `title_is_always_mezzotint`, `no_recent_documents`, `every_listing_classified`,
`hidden_nowhere_on_screen`, `detach_drops_the_reveal`, `cover_drops_reveal`, `panic_order`,
`tray_menu_has_no_names`, `launcher_entry_signal`.

### Requests you didn't ask for

The update check, the plugin directory and the Search by look model are fetched only on your setting or click, from
pinned hosts, carrying nothing personal; the directory's list is checked against its signature before it is read,
and the model against pinned digests ([ADR 0026](../adr/0026-install-anywhere.md)).
Held by: `pinned_host_only`, `request_carries_nothing_personal`, `update_check_never_requests_in_tests`,
`signature_checked_before_parse`, `fetch_sends_no_cookie_and_nothing_else`, `download_checks_digest`.

Help opens the guide in your browser, only on Mezzotint's own website, and only on a click: never under the cover
or while locked.
Held by: `site_prefix_pinned`, `guide_not_opened_under_cover`.

## What it does not protect against

- **Malware running as you while the library is open.** It can read what Mezzotint can read.
- **A keylogger,** which sees the key or passphrase as you type it.
- **Copies your computer makes outside the library:** swap, the system's own caches, and anything you export or
  another program saves.
- **What the files themselves show:** that a library is there, roughly how big it is, how many files it holds and
  when they changed. Site definition files you write stay plain text, and the library's id is plain.
- **Old copies on the disk.** Encrypting removes the readable files from the library folder, but a disk may keep
  old copies where nobody can see them, SSDs especially, and so do backups made before. When that matters, start a
  new encrypted library and download into it instead.
- **Someone with the key.** Hiding a gallery keeps it off the screen, not out of reach: anyone with the key can
  open the library and read it.
- **A lost key.** If you lose the key, nobody can open the library: there is no reset and no back door. A forgotten
  passphrase can't be recovered either; the key still opens the library, so keep a copy of it somewhere safe.
