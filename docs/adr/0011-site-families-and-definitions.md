# 0011. Site families are built-in TOML definitions, read by the one interpreter that reads the owner's own

- Date: 2026-11-29
- Status: Accepted (amended 2026-12-09: the image-board families were removed; Mezzotint ships only the gallery
  families below)

## Context

Mezzotint's page reader works for sites that show their pictures in plain pages, and `profiles.json` tunes it per
site. Many sites instead run the same gallery software (WordPress, Lychee, Piwigo), which answers a
public API or regular markup, and some show only samples to the page reader while the API names the original.
Owners also want to teach Mezzotint a new site without waiting for a release. Every new way to read a site is a new
way to be impolite, to save a sample as the full size, or to carry a secret in a file someone shares.

## Decision

- **Built-ins are definitions.** Each family is a TOML file in `crates/mezzotint-core/src/download/sites/builtin/`,
  embedded with `include_str!` and read by the same parser, validator and interpreter (`sites/def.rs`,
  `sites/walk.rs`) as the owner's files in `<data>/mezzotint/sites/`. A family's special needs became format
  features any definition can use: `[detect]` and `auto` (recognising the software), `fallback` (an API closed to
  guests), title reads, `full_match`, `full_base`, `paging = "none"`, `[listing]`. One walker means one set of
  politeness, same-site and full-size rules to keep, rather than a module per family. A built-in that doesn't
  validate fails a test, never a run. Families name software, never a site: no host names in `builtin/`.
- **TOML, not JSON.** People write these by hand, comments help (every built-in and example opens with its
  sources), and `toml` was already in the lock file. JSON isn't accepted as a second syntax.
- **The resolve order.** The definition the owner chose for the site (or a family found there) when its paths
  match the address, then the owner's own site definition, then a
  `profiles.json` profile, then a built-in site definition, then the families whose paths match (probed), else the
  page reader. A profile beats a family because it is the owner's own setting for that site; choosing a family for
  the site beats the profile. A family never reads an address its paths don't match, even on its own site: a
  family given a page that isn't one of its galleries would otherwise walk it with empty variables. A download is
  resolved when it is added and again whenever it is added again while not running.
- **Probing.** Only a family with `auto = true` is probed: at most 2 candidates per address shape, one page
  request each on the ordinary page lane, and one in all when they ask the same address;
  one download probes a site at a time. Each candidate's answer is remembered per family in `prefs.json`
  `sites.<site>.families` (with `detected`, and the first family found as `sites.<site>.definition`), so a "not
  here" for one address shape doesn't stop another family being asked at its own. "Not here" is remembered only
  when the candidates answered clearly (a 2xx without the mark, or a 404); a server error or a refusal without a
  fallback decides nothing and the next download asks again. A bot check, a rate limit or a network error is
  passed up and decides nothing. The owner's choice replaces what was remembered; a Test only reports and writes
  nothing. WordPress, Lychee and the generic listing are assignment only: almost any address could be one of them.
- **GET only, no credentials.** A definition can't carry a header, a POST body, a form or a login step. Keys,
  template variables and query parameters named like credentials are refused (an exact list plus stems, compared
  without case, `-`, `_` and percent-encoding), and so are addresses with user-info. The owner's own browser
  session still applies through the cookie jar, so a site the owner is logged in to works without a secret in a
  shareable file. A site that needs an API key for guests is out of scope.
- **The same site.** Every page a definition asks for (templates, cursors, next links, `[post]` pages, `[vars]`
  pages, an assigned definition's pages) must be on the address' own site, checked when it is asked for; a redirect
  off the site isn't followed. Absolute templates must be https without a port. Pictures may be anywhere public.
- **Full size or nothing.** Only `full` or `[post]` values are ever pictures. `thumb` is kept, never asked for. An
  item with no full size fails ("The site doesn't show this picture's full size to guests"), never with a sample.
- **Pace hints only slow down**: the gap is the largest of `settings.json`, the own pace and the hint; pictures at
  once the smallest.
- **Caps.** A definition file is at most 64 KiB and at most 200 are read; a gallery reads at most 200 list pages and
  10 000 pictures; a listing read follows at most 50 pages; `per_page` is 1 to 1000, `page_start` at most
  1 000 000, `end_status` only 400, 404 or 410.
- **No gallery-dl code.** gallery-dl is GPL-2.0-only, which can't be combined with Mezzotint's GPL-3.0-or-later,
  and nothing was taken from it or any other GPL downloader: no code, no extractor patterns, no regular
  expressions, no test data. Running it as an external tool was rejected too: it would bring its own network path
  past the polite lanes and the full-size rule. Each family was written from the software's own public
  documentation and source, the pages it serves to guests, and the fake site. Reading an MIT, Apache, BSD or GPL
  project's own docs or source to learn its API is fine; nothing was copied into this repository.

### Public sources per family (all checked 2026-11-29)

Copied from each built-in's header comment.

- **WordPress** (`wordpress`, `wordpress-html`): the REST API handbook,
  https://developer.wordpress.org/rest-api/reference/media/; https://github.com/WordPress/wordpress-develop
  (`class-wp-rest-posts-controller.php`, `class-wp-rest-attachments-controller.php`); and the gallery block's saved
  markup in https://github.com/WordPress/gutenberg (`packages/block-library/src/gallery/save.js`,
  `image/save.js`).
- **Lychee** (`lychee`): https://github.com/LycheeOrg/Lychee as of version 7.13.1 (`routes/web_v2.php`,
  `routes/api_v2.php`, `GetAlbumPhotosRequest.php`, `PaginatedPhotosResource.php`, `SizeVariantsResouce.php`,
  `SizeVariantResource.php`, `HeadAlbumResource.php`).
- **Piwigo** (`piwigo`): https://github.com/Piwigo/Piwigo (`include/ws_functions/pwg.categories.php`,
  `include/ws_functions.inc.php`).
- **IIIF manifest** (`iiif`, added 2026-12-20): the Presentation API 2.1 and 3.0 and the Image API,
  https://iiif.io/api/. Found by itself: the probe asks for the manifest. Only a whole picture counts as the full
  size, so a manifest that names reduced copies, or only an image service, fails clearly.
- **Omeka S** (`omeka-s`, added 2026-12-20): https://github.com/omeka/omeka-s (`routes.config.php`,
  `MediaAdapter.php`, `AbstractEntityAdapter.php`, `MediaRepresentation.php`). Found by itself.
- **Listing page** (`listing`): plain links matched by the owner's own "Gallery links look like" pattern; no
  software's documentation needed.
- **The docs' examples** (`docs/sites/examples/`): The Met Collection API documentation, https://metmuseum.github.io/;
  the pages Wikimedia Commons serves to guests, and its robots.txt.

### Where the real world differed from the plan

- **API definitions have no `per_page`**: an install may hold fewer to a page than asked for, and a short page would
  end the walk early. They end on an empty page, or on 410, 404 or 400 (WordPress past its last page).
- **The Met** retired its one-answer `/v1/search` on 2026-10-01; the example uses the paged `/v1.1/search`
  (offset paging). Its search answers bare object ids, so `{item}` (the item itself) was added for `page_url`.
- **Wikimedia Commons'** robots.txt asks every robot to stay out of `/w/`, which holds `api.php` and the category
  pages' next links. Mezzotint keeps robots.txt for pages, so the planned MediaWiki API example (cursor paging on
  `continue.gcmcontinue`) would be refused at its first page. The example reads the category page and each file's
  page instead (`paging = "none"`, a category's first 200 files). Cursor paging stays covered by the fake site's
  tests.
- **WordPress** `media?parent=` lists only pictures attached to the post: a gallery that borrows images from another
  post misses them. The full size is `media_details.original_image` (the upload behind a `-scaled` or `-rotated`
  copy), then `source_url`.

### Lychee

Kept. Lychee's v2 API reads an album by GET (`/api/v2/Album::photos`, `/api/v2/Album::head`), checked against
7.13.1. Older Lychee listed albums only by POST, which a definition can't do: the family doesn't read those
installs, and without it the page reader does what it can.

### Plugin sites (ADR 0025)

A site plugin takes its place in `Registry::resolve` after the owner's own site definitions and before profiles,
built-ins and probes, and obeys the same request rules: pages only on the address' own site through `get_page`,
full size only, no thumbnail ever requested.

## Consequences

- One walker, one validator and one set of rules for every family and every owner file. A new family is a TOML file
  plus a fake-site shape and its tests.
- Known limits:
  - a closed API that answers 200 with an error body never falls back: the fallback is only for a plain 401/403
    from a JSON API page, so that install reads nothing until the owner chooses the HTML definition for it;
  - a fork with markup a definition doesn't match fails clearly (no pictures, or no full size) rather than falling
    to the page reader;
  - a download that switches readers (added again after a site definition was written, or taken over by a family
    found for its site) keeps the first reader's pictures beside the new one's, so one picture can be listed
    twice: remove and add it again for a clean list;
  - a `[post]` page is read for a picture saved and deleted since, before the archive can hold it back: the
    picture's address, which the archive knows, is on that page;
  - `site_of` is a two-label heuristic, not the public suffix list: hosts under `co.uk` and the like all count as
    one site, so such a definition should keep its templates on `{origin}`;
  - `{item.…}` values are percent-encoded, so a JSON field holding a whole page address can't be `page_url`;
  - a broad `[listing] css` (`a`) also lists a site's navigation links; the docs say to aim it.
- Definition files stay plain text in an encrypted library: the owner edits them by hand, and they name sites, not
  pictures. So an encrypted library is not "every file encrypted" once the owner writes one: the README, the
  privacy page and Sites say so. The engine's own record of which site uses which family is in `prefs.json`,
  sealed with the rest.
- Left out, each easy to add later: a definition editor in the window, importing definitions from a URL, JSON
  definitions, POST APIs, per-definition subscription minimums, more families (Coppermine, Zenphoto, Flickr-style
  APIs), a public-suffix list.
