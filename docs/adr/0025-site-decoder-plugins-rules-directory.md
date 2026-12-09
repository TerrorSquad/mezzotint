# 0025. Site plugins, decoder plugins, rules and the plugin directory

- Date: 2026-12-16
- Status: Accepted

## Context

M25 lets a plugin read gallery sites, decode picture formats Stillroom doesn't know, act on arrivals through rules,
and come from a signed directory. Each of these reaches further than M24's plugins (ADR 0023), which had no network
at all. A plugin is code the owner didn't write: what it may reach, and through which door, has to be settled before
any of it ships. Plan: `drafting-table/stillroom/plans/2026-12-16-m25-site-plugins-rules.md`; its owner answers (provisional, taken
from the recommended defaults) are recorded there.

## Decision

### 1. The `net` permission: GETs only, through the polite lanes, only to granted hosts

- **One interface, `stillroom:plugin/net@0.1.0`** (`wit/net.wit`): `get(url, kind) -> result<page, net-error>`,
  `kind` page or json. A page is the final address, the status, the content type and the body, at most 8 MiB (the
  definition Test's cap; more is `too-large`). No headers in or out, no method, no body: GET only by its shape. No
  pictures: a site plugin returns addresses and the engine fetches them (decision 2), so the full-size and
  thumbnail rules, the archive and `skipSimilar` stay in one place.
- **One path.** `caps/net.rs` calls `Downloads::plugin_get`, which runs `Net::plugin_get` on the engine's runtime:
  `polite` with `Kind::Page`, so the same lane, gap, robots.txt, Crawl-delay, Retry-After, speed limit and
  private-network guard (every hop, DNS and IP literals) as any page. The host is checked against the grants before
  anything is sent, and again on every redirect hop: a hop to an ungranted host is `denied`, not followed.
  stillroom-plugins names no network crate (`plugins_name_no_network_crate`).
- **No cookie jar, no session.** A plugin's request is sent with `download::UA` and no `Cookie`, and nothing it is
  answered with lands in the jar. A plugin seeing what a logged-in page shows would leak the owner's session through
  the body; a site that needs a login stays a TOML definition's job (owner answer 2).
- **Pause and hours.** A call from a download job runs under the job's `Stop::held_to_hours` (hours and Pause
  everything hold it, as a walk). A call the owner set off now (a picture action, a rule's plugin action) runs
  under `Stop::held_to_pause`: Pause everything holds it, the hours don't. Either way nothing waits past the
  plugin's call deadline, and `PluginHost::stop_all` stops a request in flight.
- **Grants of hosts.** The manifest's `net-hosts` lists at most 16 hosts, each a registrable domain or `*.` and one
  (no IP literal, port, bare `*` or public suffix: the public suffix list `site_of` uses decides); `net` without
  hosts, or hosts without `net`, is refused. The owner grants any subset: `plugins.json` keeps `askedHosts` (the
  manifest's) and `netHosts` (ticked), sealed with a key like the rest; an update carries over the hosts it still
  asks for and a new one starts unticked; each host can be revoked. A file written by M24 (no host keys) opens as
  before, unknown keys kept.

### 2. Site plugins: the hook returns pages and picture addresses; the engine fetches

- **The `site` hook** (`wit/site.wit`, an export): `read(site, address, pages) -> result<site-answer, string>`.
  The first call gets no pages; an answer is `fetch` (pages for the engine to fetch, at most 8), `gallery` (title,
  tags, pictures as `full` / `thumb` / `name`, and the next list page) or `listing` (gallery addresses for Find,
  at most 1 000). The engine hands back each page it was asked for, or why it wasn't fetched; a gallery's `next`
  page is fetched and handed to the next call, its pictures added to the ones before. Each call is one plugin call
  (a fresh store, 30 s, 512 MiB) that reaches nothing in the library: only `net`, when granted, under the job's
  own stop. `pages` is a list where the plan said `option<page>`, so one call gets every page its answer asked for.
- **Every request is the engine's.** Pages go through `Net::get_page(.., same_site: true)` on the job's lanes; a
  page on another site than the address' is never asked for (the plugin gets an error for it), and a next page
  off the site ends the read with what was read and a warning. Pictures go through `fetch.rs` as a definition's:
  the run carries a site definition with no list and no `[post]`, so a picture with no full size fails (`GUESTS`)
  and nothing is guessed from a thumbnail or a page read again. A `full` that `is_thumbnail_address` calls a
  thumbnail is dropped before it is a candidate: never requested.
- **Caps** (`download/sites/hook.rs`): 32 calls per address, 64 pages per read and 8 per answer (past any: the job
  fails, "The plugin asked for too many pages"), 10 000 pictures (the rest left out, said in a warning, as a
  definition's), 200 tags. A Test reads at most three pages and writes nothing.
- **The manifest's `sites`** (at most 8, each an id, a name, hosts as `net-hosts`' rules and paths as a site
  definition's regular expressions), behind the new `sites.read` permission, which opens no interface (it gates
  the export, as `ui.menu` gates the menus). `sites` without `sites.read`, or the other way round, is refused.
- **`resolve`'s order:** assigned (a definition or a plugin site, `plugin:<plugin>/<site>`, when its paths match)
  → the owner's TOML site definition → a plugin site → profile → built-in site definition → family probe →
  scraper. Plugin sites switch on and off on `siteDefinitions` like definitions. Core holds only the `SiteHook`
  port (`Downloads::set_site_hook`); the app sets the plugin host's (`PluginSites`) at open, the CLI none, so the
  CLI never runs a plugin. A plugin off, gone, damaged or without `sites.read` offers no site.
- **Site health:** two new causes, `plugin-error` (the plugin's error, a trap, or the plugin gone) and
  `plugin-limit` (a cap, its deadline, its memory), carried on the job as `FailReason::Plugin` / `PluginLimit`.
  A job's error starts "Read by plugin <name> <version>" so a broken site points at the plugin.
- **A stopped call** (the plugin host's `stop_all` at a lock, the cover or the panic key) holds the job as
  Stopped, never failed and never an outcome on the site's health.

### 3. Decoder plugins: bytes to RGBA within the caps

- **The `decoder` hook** (`wit/decoder.wit`, an export, behind `decode`): `probe(format, head)` (the first 64 KiB;
  a plugin declines a variant) and `decode(format, bytes, max-side) -> result<image, string>`, `image` eight-bit
  RGBA. `max-side` asks for a smaller decode for a thumbnail (960, twice the tile). No metadata comes back.
- **Routing** (core `decoders.rs`, the `Decoders` port on `OpenLibrary::set_decoders`): the manifest's `decoders`
  (at most 8, each with extensions and magic patterns within the first 64 bytes); magic first, then extension. A
  format Stillroom reads itself is never routed to a plugin. Two claims of one format: the first installed wins and
  the Plugins screen shows the other as "also claimed by" (owner answer 5).
- **Caps before any image is built:** `width * height <= MAX_PIXELS`, `rgba.len() == w * h * 4` and `<= MAX_ALLOC`;
  anything else is a decode error, never a panic or a partial image. Input at most `import::MAX_PICTURE_BYTES`; the
  call's 512 MiB and 30 s bound the plugin.
- **Where it is used:** thumbnails (no decoder, no thumbnail written, so turning one on later makes it), the viewer
  (its details say "Read by plugin <name>"), and import (an extension an on decoder claims is taken; the bytes are
  stored as they came). Downloads store such files as they came. A decode is refused while covered, locked or
  converting; the bytes reach the plugin only in memory and its pixels live in the ordinary caches, dropped by
  their rules. The CLI decodes nothing a plugin reads.

### 4. Automation rules

- **Store:** `<data>/stillroom/rules.json` (`rules/mod.rs`), sealed with a key, unknown keys kept, at most 100 rules
  of 16 actions; an `OWN_FILES` row; in backups, never brought in by restore or import. Changed only through
  `Edit::Rules`, so making, changing or deleting a rule undoes. A file that won't open is an error: rules don't run.
- **Events** (`rules/events.rs`): `GalleryAdded { how: download | import | plugin }`, `DownloadDone`,
  `SubscriptionFound`, published by the engine and the import to a bounded bus (1 000; past it the oldest goes and
  is counted as missed) that only the window gives the library: the CLI publishes nothing and runs no rules (owner
  answer 8). No event says a gallery changed, so a rule's writes can't set another rule off.
- **Matching** is query text through the one evaluator (`galleries_matching` with `id:` the gallery), in the usual
  view: a hidden gallery is never matched; in Safe mode only safe ones are.
- **Actions:** tag, add to a collection, rate, colour label, hide, mark safe, and a plugin's action (only while
  that plugin is on and granted `ui.menu`). Nothing deletes, sets aside or trashes (owner answer 3).
- **One edit per event:** every on rule that matches folds into one `Edit::Batch` through `apply_edit`, one Undo;
  a plugin action's edit follows as its own. A gallery is acted on at most once per rule a session, and an event a
  rule's own plugin action caused carries a depth; past 1 it is dropped.
- **Never under the cover, a lock, a conversion or a panic:** events wait in memory and run when the window is
  clear; a lock or close drops the bus. **Run now** applies a rule to its current matches as one batch.
- **The Rules screen** from Galleries' More menu and the palette (owner answer 4): **When**, **Match** (the filter
  bar's box), **Then**, a preview count and **Run now**.

### 5. The plugin directory

- **Pinned source:** `directory::INDEX_URL` and `SIG_URL` (the public repository
  `TerrorSquad/stillroom-plugins-directory`, owner answer 1), `ALLOWED_HOSTS` for plugin files and the ed25519
  `PUBLIC_KEY`, all in the binary. Not a pref: changing source is a release. The owner signs `index.json` offline
  with `tools/directory-sign.sh`; the key in the source is a placeholder that verifies nothing until then.
- **Ships switched off:** `directory::ENABLED` is false until the repository is public; the Plugins screen's
  **Directory** tab then says "The plugin directory isn't open yet" and nothing is ever asked. Tests reach the code
  path through `TEST_SOURCE` / `Source::for_tests`, behind the dev-only `test-directory` feature
  (`directory_url_knob_test_only`).
- **Fetched only on a click** (**Check the directory**, then **Refresh**; `prefs.json` `directory.on` remembers the
  first press, it never fetches by itself): two GETs on the engine's lanes (`Downloads::directory_index`), no
  cookie, `download::UA`, private networks refused, nothing about the owner or what is installed. The list is held
  in memory until the library locks or closes, never written.
- **Checked before read:** the signature over the index's exact bytes, with the pinned key, before parsing
  (`deny_unknown_fields`, at most 500 entries and 1 MiB, plugin files `https` on an allowed host); a bad or missing
  one says "The directory's list didn't check out". A plugin's file is fetched in memory (at most 32 MiB), its size
  and SHA-256 matched to the entry, then loaded by `grants::install` and its manifest's id, version and permissions
  matched to the entry; any mismatch refuses before the card shows.
- **The same card:** a listed plugin installs through M24's install card, nothing ticked, which says "From the
  Stillroom plugin directory, checked" instead of the unsigned warning; `plugins.json` records `source:
  "directory"` and the digest. Checksums in a signed list make each file as trusted as the list; the signature
  means a compromised file host alone can't swap both.
- **Updates:** after a **Refresh**, a plugin installed from the directory with a newer entry says **Update
  available**; updating is the card again (**Update…**, then confirm). Nothing updates by itself. A plugin of the
  same id installed from a file isn't offered the directory's.

## Consequences

- A plugin can read only the sites the owner ticked, at the pace and under the rules every download keeps, and
  never as the owner.
- A site that needs a login can't be a plugin in M25.
- A site plugin can't download anything the engine wouldn't: its pages stay on the address' own site, its
  pictures obey full size only, the archive and `skipSimilar`, and a misbehaving one runs out of rounds or pages.
- A listing a plugin reads feeds Find; a subscription watching it isn't in M25.
- A lying decoder can't allocate past the caps or panic the thumbnailer; without the plugin its pictures stay in the
  library, unthumbnailed, until a decoder is on.
- Rules act like the owner's clicks, through the same edits and the same view, so they inherit undo and M19's
  hiding; they can't loop and never run unseen under the cover.
- The directory code ships dormant: turning it on is a release that flips `ENABLED` and pins the real key, once the
  repository is public.
