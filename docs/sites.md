# Writing a site definition

A site definition is a small text file that tells Stillroom how to read one site's galleries: which addresses it
handles, where the gallery's pictures are listed, where each picture's full size is, and how the list goes on from
page to page. With one, Stillroom can download from a site without a new release.

Stillroom already knows the gallery software many sites run (WordPress, Lychee and Piwigo galleries, and a
listing page of galleries). Those built-in families are definitions too, written in the same format and read by the same rules as yours.

Download only what you have the right to save.

## Where definitions live

On the Downloads screen, open **Sites** and press **Open folder**. That makes (if needed) and opens the `sites`
folder inside Stillroom's own folder in your library: `<data>/stillroom/sites/`. Every `.toml` file there is a
definition. Press **Reload** after adding or changing one.

- At most 200 files are read, each at most 64 KiB, plain files only (a link that points outside the folder is
  skipped).
- A file that has a problem is skipped and shown at the top of Sites with what is wrong; the others still load.
- Each definition has an on/off switch in the list. Built-in families can be switched off too.
- Definition files are plain text, even in an encrypted library: you write and edit them by hand, and they name
  sites, not pictures. Sites says so. Keep that in mind before writing one for a site you'd rather not have named on
  disk. Stillroom's own record of which site uses which family (`prefs.json`) is sealed with the rest of the library.
- Stillroom never writes a definition file itself.

## A first definition

```toml
format = 1
id = "example-photos"
name = "Example photos"
kind = "site"
hosts = ["photos.example.org"]
paths = ['^/album/(?<album>\d+)$']

[list]
url = "{origin}/api/album/{album}?page={page}"
json = ["photos[*]"]
full = ["file_url"]
```

For an address like `https://photos.example.org/album/12`, this reads
`https://photos.example.org/api/album/12?page=1`, then `?page=2` and so on, takes each item of the answer's
`photos` list, and downloads its `file_url`. It stops at the first page with no pictures.

Two complete examples for public, safe-for-work sources are in [`docs/sites/examples/`](sites/examples/): The
Met's collection search (`met-open-access-search.toml`) and a Wikimedia Commons category
(`wikimedia-commons-category.toml`).

## Every key

TOML puts every key that follows a `[table]` line inside that table, so keys that aren't in a table (`fallback`
among them) must come before the first `[table]`. A `fallback` written under `[pace]` is read as a pace key and
refused as an unknown key.

At the top:

- `format`: always `1`.
- `id`: 2 to 40 characters of a-z, 0-9 and `-`, different from every other definition (a built-in keeps its id).
- `name`: what Sites and the job notes call it.
- `kind`: `"site"` (for the hosts it names) or `"family"` (software any site may run; a family names no hosts).
- `hosts`: for a site, 1 to 20 host names, like `"photos.example.org"`; `"*.example.org"` covers every host
  under it, not `example.org` itself.
- `paths`: regular expressions, at least one, matched against the address' path and query (`/album/12?x=1`).
  Named groups like `(?<album>\d+)` become variables.
- `auto`: for a family only: `true` lets Stillroom try it by itself on a matching address, with `[detect]`.
- `fallback`: the id of a definition to read the pages with when the first API page refuses guests (see
  [fallback](#post-listing-fallback-detect-and-auto)).
- `[vars]`: more variables, one per key (see [variables](#variables-and-templates)).
- `[gallery]`: `title`, the gallery's title; `tags` and `artist`, the tags its page lists.
- `[list]`: the gallery's pictures. A definition has `[list]` or `[listing]`, never both.
- `[post]`: a picture's own page, where its full size is.
- `[listing]`: a page listing galleries, read by **Find its galleries**.
- `[pace]`: hints that slow requests down.
- `[detect]`: how a family recognises its software.

In `[vars]`, each variable is a table:

- `query`: the name of a query parameter of the address; its value, as the address has it.
- `page`: a CSS selector; the value is read from the first element it matches on a page.
- `url`: the page `page` reads (a template); without it, the address itself.
- `attr`: the attribute to take (else the element's text).
- `regex`: a regular expression the value must match; its first group is kept (else the whole match).

`query` or `page`, exactly one.

In `[gallery]`:

- `title`: a template like `"{tags}"`; or one read, `{ css = "h1" }`, `{ json = "album.title", url = "…" }` (a read
  takes `css` or `json`, an `attr` for CSS, and a `url` for another page than the address); or a list of reads,
  tried in turn until one gives words. Without a title, the first item's `item_title` is used, then a name made from
  the address.
- `tags`: the tags the gallery's page lists, one read or a list of reads like `title`'s (`{ css = "a.tag" }`,
  `{ json = "post.tags[*]" }`). Every match of every read is kept, cleaned as a tag you type is (lower case, one
  space between words, at most 64 characters), at most 200. A read takes no `url`: tags are read only from the
  address' own page, and only when the walk reads it anyway (as the first list page, a variable's page or the
  title's), never with a request of their own.
- `artist`: who made it, read the same way; each value is an ordinary tag beside `tags`.

The tags are added to the gallery only when its site's **Save the source's tags** switch is on (Downloads, Sites,
under Sites you download from; off by default). They are added to the gallery's own tags when its download ends,
never replacing or removing one, and only to the gallery, never to single pictures.

In `[list]`:

- `url`: the template of each list page.
- `first`: the template of the first list page, when it differs (a cursor API that doesn't want an empty cursor).
- `paging`: `"number"` (the default), `"offset"`, `"cursor"`, `"next"` or `"none"` (see
  [paging](#the-four-paging-modes)).
- `page_start`: the first page number for `"number"` paging, 1 if not given (at most 1 000 000).
- `per_page`: how many pictures a full page holds, 1 to 1000. Offset paging needs it. A page with fewer ends the
  walk, so leave it out when a site may hold fewer to a page than asked for.
- `cursor`: for cursor paging, the JSON path of the next page's cursor in each answer.
- `next_css`: for next paging, the CSS selector of the next page's link.
- `max_pages`: read at most this many list pages, 1 to 200.
- `end_status`: statuses that mean "past the last page" after the first page: only 400, 404 and 410.
- `json`: for a JSON answer, one or more JSON paths to the list of items; the first that finds items is used.
- `css`: for an HTML page, the CSS selector of each item. `json` or `css`, exactly one.
- `attr`: for HTML items, the attribute holding the item's own page (used by `[post]` when `page_url` isn't set).
- `full`: JSON paths, in order, to each item's full-size address. Every one found is tried, first first.
- `full_match`: a regular expression each full-size address must match, else it isn't one (a link to an
  attachment page, not to a file).
- `full_base`: the JSON path of an item field that `full` values are resolved against, rather than the list page
  (a file name that sits beside another of the item's files).
- `thumb`: one JSON path or a list: the item's thumbnail, kept beside the picture, never asked for.
- `page_url`: the template of each item's own page, which can name `{item}` or `{item.<path>}`.
- `item_title`: the JSON path of an item's title (the gallery's title when nothing else gives one).

`[list]` needs `full` or `[post]`.

In `[post]`: `css` (with `attr`, else the element's `src` or `href`) or `json`, exactly one: where the picture's
full size is on its own page.

In `[listing]`:

- `css`: the CSS selector of each gallery link; `attr` is the attribute (`href` if not given).
- `json`: a JSON path to the gallery addresses.
- `pattern`: only `"gallery"`: the page's links that match your "Gallery links look like" pattern (set under Send
  to Stillroom).
- `next_css`: the next listing page's link, followed up to 50 pages (not with `json`).

`css`, `json` or `pattern`, exactly one.

In `[pace]`: `page_delay_ms` and `image_delay_ms` (each at most 60 000), and `pictures_at_once` (1 to 4).

In `[detect]`: `url` (a template of the page to ask), and `json` (one path or a list: any one finding something is
a match) or `css` (a selector that must match).

## Variables and templates

Templates are addresses (and the title) with `{name}` in them. The variables are:

- `{origin}`: the address' scheme, host and port, like `https://photos.example.org`.
- the named groups of the `paths` pattern that matched, as the address has them (still percent-encoded);
- each `[vars]` variable: a `query` value as the address has it, a `page` value percent-encoded;
- `{page}`, `{offset}` and `{cursor}`: the walk's own, by the paging mode;
- in `page_url` only: `{item}`, the item itself when the list holds bare values (`[436524, 480725]`), and
  `{item.<path>}`, a JSON path into the item. Both are percent-encoded, so `/` becomes `%2F`: a field holding a
  whole address can't be used as `page_url` (`page_url = "{item.link}"` doesn't work). For HTML items use `attr`
  instead, and for JSON items build the address from an id.

The title template is decoded for reading (`blue+sky` reads `blue sky`).

Every page template must stay on the address' own site. It starts with `{origin}` followed by `/` or `?`, or with
`https://` and a host on the same site as one of `hosts`, with no port and no user name. A family names no hosts,
so its templates start with `{origin}`.

"The same site" means the same last two labels of the host name: `collectionapi.metmuseum.org` and
`www.metmuseum.org` are both `metmuseum.org`. Hosts under a two-label country suffix (`example.co.uk`) all count as
one site, `co.uk`: keep their templates on `{origin}`.

While a definition reads, every page it asks for (and every redirect, next link and listed gallery) must be on the
address' own site by the [public suffix list](https://publicsuffix.org/): `img.example.co.uk` is on
`www.example.co.uk`'s site, while `a.github.io` and `b.github.io` are two sites, so a definition reading one never
asks for the other's pages. The host rule above, checked when a definition loads, is looser than this one: a
definition it accepts can still be refused a page while it reads.

## The JSON path subset

- `a.b.c`: keys, one after another.
- `a[0]`: an item of a list by its place, from 0.
- `a[*]`: every item of a list (or every value of an object).
- `["a.b"]`: a key with a dot or bracket in it.
- `[*]` on its own: the answer is a list, and each of its items is an item.

A path that finds nothing gives nothing, never an error. Text values and whole numbers are read (`12.0` reads `12`);
an empty text is no value.

An HTML item (one element matched by `[list] css`) is read with the same paths. It is made into an object of its
attributes, its words under `text`, and its first `<img>`'s attributes under `img`. So for
`<a href="/photo/1" data-full="/f/1.jpg"><img src="/t/1.jpg"></a>`, `full = ["data-full"]`, `thumb = "img.src"`
and `item_title = "text"` all work.

## CSS selectors

Selectors are the ones web pages use: `a.photo`, `.gallery figure a`, `li > a[href*="/images/"]`, `#full`,
`meta[property="og:title"]`. Several can be joined with `,`. An element's value is its `attr` when one is given,
else its text (for `[post]`, its `src` or `href`).

## The four paging modes

Each mode reads list pages in turn and ends when a page has no pictures, when a page adds nothing new, when an
address comes round again, after `max_pages` (at most 200) or after 10 000 pictures. And:

- `"number"`: `{page}` counts from `page_start` (1 if not given). It also ends on a short page (fewer than
  `per_page`) or on an `end_status`.
- `"offset"`: `{offset}` counts 0, `per_page`, 2 × `per_page`… It ends on a short page or an `end_status`.
- `"cursor"`: `{cursor}` is empty for the first page (or use `first`), then the value at the `cursor` path of the
  page before. It ends when an answer has no cursor.
- `"next"`: the first page is `url`, then the link `next_css` finds. It ends when there is no next link. A next
  link to another site ends the walk too: what was read stands, and the job says why.

`"none"` reads one page: the gallery shows every picture at once.

## `[post]`, `[listing]`, `fallback`, `[detect]` and `auto`

**`[post]`**: when the list shows only links to each picture's own page, `[post]` says where the full size is on
it. These pages are read one at a time and only for pictures not saved yet, so checking a gallery again doesn't
read them all again.

**`[listing]`**: for a page that lists galleries rather than pictures. **Find its galleries** under the Downloads
box reads it, pages only, and puts what it found in the panel above, ticked, waiting for Download. Only links on
the page's own site count, each once. A broad selector (`css = "a"`) picks up the site's menus and footer links
too: point it at the gallery links themselves (`.album-list a.album`), or use `pattern = "gallery"`. Pasting a
listing's address in the box to download it says: "That's a listing of galleries, not a gallery: press Find its
galleries to pick them".

**`fallback`**: when the first list page is a JSON API page and it answers a plain 401 or 403 (no captcha, no bot
check, not a redirect to a login page), the walk is done once more with the definition `fallback` names, usually
one that reads the site's HTML pages. The job notes "`<site>` refused its API to guests, so its pages were read
with “`<name>`” instead." Nothing else falls back: a captcha holds the site as a bot check, a login page fails the
job, and an API that answers 200 with an error message in it is read as it is (and finds no pictures).

**`[detect]` and `auto`**: a family with `auto = true` is tried by itself on an address its `paths` match and no
site definition claims. At most two families are asked per address shape, with one request each (two families
asking the same address share that one request), and one site is probed by one download at a time. Each family's
answer is remembered for the site, so it isn't asked again there; a family that didn't answer doesn't keep another
family, of another address shape, from being asked when such an address comes. "Not here" is remembered only when
the families answered clearly (a page without their mark, or a 404); a server error or a refusal decides nothing,
and the next download asks again. Choosing **Use for a site…** on a family's row replaces what was remembered, and
removing that choice lets the families be asked anew. A family found or chosen for a site reads only the addresses
its `paths` match: any other page of that site stays with the general page reader. A family without
`auto` (WordPress, Lychee, the listing page) is used only for the sites you give it.

Which definition reads an address, first first:

1. the definition or plugin site you chose for its site (**Use for a site…**), when its `paths` match the address;
2. your own site definition whose `hosts` and `paths` match;
3. a site an installed plugin reads (on, granted Reading sites), whose `hosts` and `paths` match;
4. a `profiles.json` selector profile for its site;
5. a built-in site definition;
6. the families that match, asked as above;
7. else the general page reader, as without any definition.

Switched-off definitions and plugin sites are skipped. A plugin site obeys the same rules as a definition: Stillroom
makes every request itself, pages only on the address' own site, pictures at full size only (see
[plugins](plugins.md#site-plugins)). Which definition reads a download is decided when it is added, and again
each time it is added again (pasting its address once more, or a watched gallery's check) while it isn't running.
A Retry keeps what it has, except that a download the page reader started is taken over at its next run by a family
found or chosen for its site since. When a download switches readers, the pictures the first one listed stay
beside the new one's, so the same picture can be listed twice; remove the download and add it again for a clean
list.

## Pace hints (only slower)

`[pace]` can only slow a site down. The wait between pages is the longest of your settings, the site's own pace
and `page_delay_ms`; pictures at once is the smallest of them. Every request still goes through the same polite
lanes as any download: robots.txt and its Crawl-delay, Retry-After, one page at a time per site.
The hints hold while something reads with the definition (a download, **Find its galleries**, a listing's check, a
Test); when two reads of one site hold different hints, the slower of each applies until each ends.

## What is refused, and why

**Credentials.** A definition is a file people share, so it can never hold a password, key, token or session. Any
key, variable or query parameter named like one is refused, compared without case, `-` and `_`: `api_key`,
`apikey`, `key`, `token`, `access_token`, `password`, `pass`, `pass_hash`, `passwd`, `login`, `user_id`,
`username`, `session`, `sid`, `auth`, `authorization`, `cookie`, `secret`, `signature`, and any name with
`apikey`, `accesskey`, `token`, `secret`, `passw`, `session`, `sessid`, `cookie` or `signature` in it
(`client_secret`, `x-api-key`). A site you are logged in to still works: Stillroom uses your own browser session
(`cookies.txt`, or **Solve the check**), which a definition can't see.

```text
bad.toml line 12: `api_key` looks like a credential, and a definition can't carry passwords, keys, tokens or sessions (Stillroom uses your own browser session for a site instead)
bad.toml: the query parameter `api_key` looks like a credential, and a definition can't carry passwords, keys, tokens or sessions (Stillroom uses your own browser session for a site instead)
bad.toml: `https://photos.example.org/api/album/{album}?page=…` has a user name or password in it, and a definition can't carry credentials
```

**Headers.** A definition can't set request headers, since they could carry a login. The only header added is
`Accept: application/json` for JSON pages.

```text
bad.toml line 13: unknown key `headers`: a definition can't set request headers, since they could carry a login (Stillroom uses your own browser session for a site instead)
```

**POST, forms and logins.** Every request is a GET. There is no key for a method, a form or a login step.

```text
bad.toml line 5: unknown key `method`
```

**Other sites' pages.** Pages and API answers come only from the address' own site, so a definition can't make
Stillroom crawl a third site; pictures may come from anywhere public, since sites keep them on other hosts.

```text
bad.toml: `https://other.example.net/api/album/{album}?page=…` must start with {origin} or an address on the site's own hosts
bad.toml: `{origin}.example.net/api/album/{album}?page=…` must go on from {origin} with / or ?
bad.toml: `http://photos.example.org/api/album/{album}?page=…` must use https:// or {origin}, so a page is never asked for less safely than the address
bad.toml: `https://photos.example.org:8443/api/album/{album}?page=…` names a port: use {origin} for the address' own, or the site's usual one
```

While downloading, a page that redirects to another site isn't followed ("… sent a page on to another site …"),
and a cursor or link that leaves the site stops there.

**Samples as full size.** Only `full` (or `[post]`) is ever downloaded as the picture. `thumb` is kept beside it
and never asked for. An item with no full size fails with "The site doesn't show this picture's full size to
guests", never with a smaller copy saved in its place. Fetched pictures still go through the usual size checks.

**Other mistakes** say what is wrong. Some of them:

```text
bad.toml line 4: unknown key `pasword`
bad.toml line 10: unknown key `fallback`
bad.toml: `{albm}` in `{origin}/api/album/{albm}/photos?page=…` isn't a known variable
bad.toml: `{item.id}` in `{origin}/api/album/{item.id}?page=…`: item fields can only be used in `page_url`
bad.toml: [list] needs `full` (where each picture's full size is) or [post]
bad.toml: offset paging needs `{offset}` in `url` and `per_page`
bad.toml: cursor paging needs `cursor` (the JSON path of the next cursor) and `{cursor}` in `url`
bad.toml: `end_status` can only name 400, 404 and 410
bad.toml: `per_page` must be 1 to 1000
bad.toml: `max_pages` must be 1 to 200
bad.toml: `pictures_at_once` must be 1 to 4
bad.toml: a delay can be at most 60000 ms
bad.toml: `fallback` names `nothing-here`, which isn't a definition
bad.toml: a family works on any host, so it lists no `hosts`
bad.toml: a definition has [list] (pictures) or [listing] (galleries), not both
bad.toml: the CSS selector `a[[` doesn't parse
bad.toml: the file is 71 KiB, and a definition can be at most 64 KiB
```

The `fallback` on line 10 above was written under `[pace]`: move it above the tables.

Errors and Test results show addresses without their query values (`?page=…`), so nothing you paste ends up on
screen in full.

## Testing with the Test button

In Sites, paste an address in **Try an address** and press **Test**. Stillroom finds the definition that would
read it, asks at most three pages (a redirect within one page counts as that page; never a picture or a
thumbnail), and says in one line what it found: the
definition's name, the title, how many pictures the first list page holds, the first full size's address (folder
only), and how many have no full size for guests. "No definition: the general reader is used" means nothing
claims the address; "Your profiles.json settings for `<site>` are used" means a selector profile reads it. A Test
only reports: it remembers nothing for the site, so a family it finds is used by downloads only once one finds it
too or you choose it with **Use for a site…**. Its pages are read at the definition's pace hints.

## Writing one in the window

**New definition** in Sites opens the definition editor on a starting text; **Edit** on one of your files opens it,
and **Edit a copy** on a built-in starts from its text under a new id. Paste an address the definition reads and
press **Test**: it reads at most three pages, as the Test above does. As you type, the text is checked again with the
same rules as a file in the folder (credentials included) and re-read over the pages the last Test fetched, so
typing never asks the site for anything. Nothing is written until **Save**, which writes a plain `<id>.toml` in the
sites folder (an edited file keeps its own name) and asks before replacing another file.

**Import…** picks a `.toml` file someone shared and shows its id, name, kind, the hosts and addresses it reads, what
it would replace and its problems, reading only the file. **Add** saves it (never while it has problems), and asks
before replacing your own file of that id.

## Seeing which sites work

Under **Sites you download from**, each site you downloaded from shows when a download last worked and how many of
the last ten downloads, watched checks and Find reads failed. When three or more failed it names the likely cause
(robots.txt, a bot check or login page, galleries gone, only small copies, refused or rate limited, too slow, or a
changed site); when a definition could fix it, the row links to how to write one. It keeps the last twenty results
for each of up to 300 sites in `site-health.json`, sealed with a key, never an address, a picture or a cookie.

**Repair**, in a gallery's menu, runs an ordinary download of each of the gallery's sources into it: pictures that
failed or waited for their full size are tried again and pictures lost on disk are fetched again, at the site's
pace. A picture you set aside stays away, and so does one the Trash purged (its entry in `deleted.json` stays, marked
purged, so Repair can tell it from one lost on disk).

## Speed and hours

Settings › Downloads has a **Speed limit** (whole KB/s, for every download and watched check together; empty for
none) and **Download only between** (whole hours by the computer's clock). Both can only slow or hold downloads:
neither ever asks a site sooner than its pace, robots.txt or Retry-After allows. Outside the hours no download or
watched check starts its next request; a Test in the editor and Find its galleries still run when you ask.

## Sharing definitions

- Write and share definitions only for sites you may download from.
- Never put anything secret in a definition: Stillroom refuses it anyway, but keep cookies, keys and passwords out
  of comments too.
- Keep shared examples safe for work. The examples in this repository use public, open-access sources only.
- Say in a comment at the top which public documentation or pages the definition follows, as the examples and the
  built-ins do.
