# 0018. Sites you can fix yourself: an editor that never fetches as you type, plain files, health, repair and limits

- Date: 2026-11-30
- Status: Accepted

## Context

ADR 0011 gave Mezzotint site definitions: TOML files the owner drops in `<data>/mezzotint/sites/`, read by the one
interpreter and validator the built-in families use. Writing one meant an editor outside Mezzotint, a restart of
the Sites list and a Test press per try. Milestone 20 brings the writing into the window (an editor with a live
test, importing a file someone shared), shows which sites work and why the others don't, repairs a gallery with
missing pictures, keeps the tags a site lists, and lets the owner cap the download rate and choose its hours.
Each is a new way to ask a site for too much, to write where Mezzotint shouldn't, or to leak a secret.

## Decision

- **One checker.** Text in the editor and an imported file go through the same `parse` + `validate` as a file in
  the sites folder (`sites/edit.rs` `check`), credentials included: no second rule set. The validator's errors get
  the line of the key, table or value they name, where the text has one.
- **Live means over pages already fetched.** Typing re-runs the walk (`walk::test` with a budget of 0) over the
  pages a Test kept, and never makes a request: a page it would need ends it with "Press Test to read <address>"
  (redacted). Only the **Test** button fetches, at most the Test's three pages per press, through `Net` at the
  site's pace (its robots.txt, Retry-After and the definition's pace hints), and every page it reads is kept.
  `walk::test` takes the pages in and gives them back; the editor keeps at most 8 pages and 8 MiB for its session,
  in memory only (`TestPages`), oldest out first.
- **Files written plain, like the owner's.** The editor and an import write only `<data>/mezzotint/sites/<id>.toml`,
  plain (the owner may open and edit it, as with files written by hand), atomically (a dot-temp beside it, then a
  rename), never through a symlink (the file or the folder), never over another file unless it is the one being
  edited or the owner confirmed replacing it, and never past `MAX_USER_DEFS`. No `.bak` copies: a plain file under
  `sites/` that isn't `.toml` would trip the own files' sealing rule.
- **Import is a file only.** An address is never fetched for a definition (ADR 0011). The preview (`preview_file`)
  reads the file with `MAX_FILE`, checks it, and names its id, kind, hosts, paths, problems and the owner's file it
  would replace; nothing is written before **Add**.
- **Site health** is one sealed `<data>/mezzotint/site-health.json` (an `OWN_FILES` row, in backups, written through
  `update_own_json`): one record per job, check or read, never per picture, the last 20 per site, 300 sites. The
  likely cause is the most common of the engine's existing error kinds among the last 10 when 3 or more failed. It
  names sites, not folders (no `FOLDER_REFS` row), never a cookie value, and is drawn only with a library open.
  Each outcome comes from what the engine already has (`download/health.rs`): a job's end as its snapshot says (a
  bot check or login wall, robots.txt, a refusal or rate limit, a 404 or 410, a timeout; a finished job whose
  pictures all failed `Missing` is "not found", all waiting for their full size "only thumbnails"; anything saved
  is a success), a Find read's and a listing read's error. A job stopped, queued again or ended on the library (an
  unplugged folder, a full disk) records nothing. A gallery page answering 401/403 is the engine's bot-check path,
  so it counts as a bot check there; a read's "refused access" counts as a refusal. A subscription's gallery check
  is its job, recorded once.
- **Repair** is an ordinary job per source into the same gallery: what is there is settled, set-aside pictures stay
  away through the archive, and only pictures recorded but lost on disk bypass it (`AddOptions::refetch`). A picture
  the 30-day purge deleted leaves a tombstone, its `deleted.json` entry kept as `{ "purged": ms }` with no file
  (ADR 0013), so Repair never counts it lost; tombstones are sealed and converted with the rest of the file, ignored
  by restore and the Trash screen, and kept only while `gallery.json` records the picture and no live copy is back.
  A purge before tombstones (or a tombstone an older build dropped) looks lost, so Repair's notice says how many lost
  pictures it fetches. A stopped, failed or part-done Repair keeps them (`refetch`) until a run finishes it.
- **Paste many** reuses `send.rs`'s address rules and caps (`parse_text`) and the arrivals panel's click to confirm:
  a paste of more than one address (or text with addresses in it) into the Downloads box, and **Open a list of
  addresses…** (a text file, at most `MAX_TEXT`), list their addresses there; those a definition or the page reader
  recognises (`Downloads::recognised`) come ticked, nothing is requested until Download. A paste is one edit of two
  or more characters, so typing never takes this route.
- **Source tags** are gallery level: `[gallery] tags` / `artist` reads, a format feature any definition can use,
  read only from pages the walk already reads (no `url`, no extra request). The engine writes them through
  `organise.rs`'s union under the index lock (ADR 0014's rules), behind a per-site switch that is off by default.
  Per-picture tags are left out: a big site would write thousands.
- **The rate limit** is one token bucket in `Response::chunk`, the one place every body is read, so no lane can go
  round it, paid after the bytes come (the idle clock never counts it). robots.txt never pays it: it is politeness,
  not bandwidth, and a limit must never time it out into "no rules"; a robots.txt cut off mid-body fails that page
  and isn't kept, so the next page asks again. **The hours gate** holds the queue
  (downloads, subscription checks, night retries), never the owner's own clicks: a job's and a check's `Stop` is
  `held_to_hours`, and `Net::polite` waits for the hours before each request (robots.txt included) while one under
  way finishes. The hours are whole hours by the local clock; the wait is `next_in_window`'s, so DST moves it as it
  moves the night window, and the clock is looked at again at least each minute. Both are Mezzotint-only settings in `prefs.json`; `settings.json` is never written.
- **The public suffix list** (vendored, read with `include_str!`; MPL-2.0, compatible with GPL-3.0-or-later) is used
  for the walk's same-site rule only. Every stored key that names a site keeps `site_of`, so nothing stored changes
  and no index step is needed.
  - Where: `crates/mezzotint-core/src/download/sites/psl.dat`, the file as published at
    <https://publicsuffix.org/list/public_suffix_list.dat>, byte for byte (its first lines keep its licence notice,
    `VERSION: 2026-11-29_08-21-45_UTC` and `COMMIT: a41d76414645d0089818616ea680f45238f35c83`), fetched 2026-11-30.
    SHA-256 `ea32cc08a4ce51c987b1f52d548ebb2c331c168c001b2a406b89104eebb66c19`, pinned by `psl.rs`'s test: a
    refresh replaces the file whole and changes the checksum, the version above and this line in one commit. Nothing
    is downloaded at run time.
  - Licence: MPL-2.0 is file-level copyleft. Section 3.3 lets a "Larger Work" combine it with code under the GNU
    GPL ("Secondary Licenses"), and the list carries no "Incompatible With Secondary Licenses" notice, so shipping it
    inside a GPL-3.0-or-later program is allowed. The file itself stays under MPL-2.0, unchanged, with its notice;
    its source form is this repository (MPL 3.2), and the README's third-party list names it.
  - The rule (`psl::same_site`): two addresses are one site when their registrable domains (the longest matching
    rule of the ICANN and private sections, wildcards and exceptions, plus one label) are equal; with none (an IP
    address, `localhost`, a bare public suffix) only the same host is. Pages a definition asks for, the hops of their
    redirects, the gallery links a listing keeps and the pages a Test kept are held to it, so `a.github.io` never
    reads `b.github.io`'s pages, and `img.example.co.uk` is `www.example.co.uk`'s site. It is "the same registrable
    domain", not merely stricter than `site_of`: subdomains under a domain the list doesn't split (`zdf.de`,
    `bit.ly`) are one site, and a top-level domain the list doesn't know takes its default rule `*`, so
    `a.example.zz` and `b.example.zz` are one site too. Exceptions (`!www.ck`) win over every other rule, as the
    list's algorithm says.
  - Release archives carry the list's MPL-2.0 notice in `THIRD-PARTY-NOTICES.md` (`dist-workspace.toml`
    `include`), beside the README and LICENSE.

## Consequences

- A definition can be written and tried in the window without asking the site for more than a Test does: the
  pace rules hold however fast the owner types.
- Definitions saved from the window look like hand-written ones and stay owner-editable; with a key loaded they
  are still plain (the Sites section says so).
- Left out, each easy to add later: per-picture source tags, a health history chart, a schedule per weekday,
  per-site speed limits, testing against several addresses at once, importing from an address.
