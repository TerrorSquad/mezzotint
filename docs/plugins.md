# Writing a Mezzotint plugin

A Mezzotint plugin is one `.wasm` file: a WebAssembly component built for `wasm32-unknown-unknown` (no WASI), with a
small manifest inside it. The owner installs it from **Plugins › Install from file…** (or, once it opens, from the
plugin directory: see below), sees what it asks for with nothing ticked, and grants each permission separately. A
plugin can offer five kinds of hook:

- **Picture actions**: rows in the right-click menus (pictures in a gallery, the viewer, or galleries) and the
  palette, run on what the owner picked.
- **Importers**: rows under **Import from…**, run on a folder or file the owner picks.
- **Exporters**: rows under **Export to…**, writing files into a folder the owner picks.
- **Sites** (M25): galleries of a site the [site-definition format](sites.md) can't describe, read for downloads;
  Mezzotint makes every request.
- **Decoders** (M25): picture formats Mezzotint doesn't read (camera RAW, Photoshop), turned into pixels when a
  picture is shown or thumbnailed.

A rule (the Rules screen) can also run a plugin's picture action on each arriving gallery it matches, as if the
owner clicked it.

The design and its reasons are in [ADR 0023](adr/0023-plugin-host.md) and, for the network, sites, decoders and
the directory, [ADR 0025](adr/0025-site-decoder-plugins-rules-directory.md). Working plugins to start from:

- `plugins/sample/`: the plugin every host test runs. Two actions (Tag as landscape, Mirror copy), an importer of a
  `list.txt` folder and an exporter writing an `index.html` page. The best place to start.
- `plugins/examples/crop/`: Crop to square and Trim borders, each adding a new picture.
- `plugins/examples/contact-sheet/`: one picture tiling a gallery's pictures.
- `plugins/examples/cbz-import/`: each `.cbz` or `.zip` comic archive in the pick as one gallery.
- `plugins/examples/psd/`: a decoder showing Photoshop files by the flattened picture saved inside them.

The sample also reads a toy format (PPM) and the fake test site's album pages, so the decoder and site hooks have a
small working example.

Each example has a README with its permissions and its pure logic tested natively (`cargo test` in its folder).

## The sandbox

A plugin runs only for the length of one call, in a fresh instance: nothing it keeps in memory survives to the
next call. It has no filesystem, no network of its own (only `net.get`, below), no clock and no randomness beyond what the host passes in; a component
that imports anything Mezzotint doesn't offer (WASI included) is refused at install. Each call is bounded:

| Limit | Value |
|---|---|
| Memory | 512 MiB per call |
| Stack | 1 MiB |
| Time | 30 s for a picture action, 10 minutes for an importer or exporter |
| Picture read | 128 MiB each, 2 GiB per call |
| New pictures | 128 MiB each, 2 GiB per call |
| Import source | 10 000 entries, 128 MiB per read |
| Exported file | 128 MiB each, 10 000 per call |
| The plugin file | 32 MiB |

A call over a limit, one that traps, and one the owner stops (**Stop** on the banner, a lock, quick-hide, the panic
key, hidden galleries hidden again) ends with nothing applied.

## Handles, not names

Galleries and pictures reach a plugin as opaque `u64` handles minted for the call: never a folder name, a file name
or a path. A handle kept from an earlier call means nothing now. A plugin never sees a hidden gallery (not even
while the owner has them revealed), a set-aside picture, a cookie, the library's key or a sealed byte.

## Permissions

| Permission | What it lets a plugin call |
|---|---|
| `library.read` | `library.galleries`, `describe-gallery`, `describe-picture`, `pictures`: titles, tags, ratings, colour labels, notes, picture sizes and kinds, a source's site name |
| `pictures.read` | `pictures.read`: the plain bytes of a picture it was handed or listed |
| `library.write` | `write.*`: tags, picture tags, notes, titles, collections, ratings, `add-picture`, and for importers `new-gallery`; never a delete |
| `ui.menu` | its actions in the right-click menus and the palette |
| `files.export` | `export.write`: a file into the folder the owner picked in the Export dialog |
| `net` | `net.get`: one page (HTML or JSON, at most 8 MiB) from a host in `net-hosts` the owner ticked, through Mezzotint's polite downloader; no cookies, no headers, never a picture |
| `decode` | the `decoder` hook: the bytes of one picture in a format the manifest's `decoders` claim, in memory, to turn into RGBA |
| `sites.read` | the `site` hook: reading the manifest's `sites` for downloads; Mezzotint fetches every page (on the address' own site) and every picture itself |

A call into a permission the owner didn't grant returns `error::denied`; it never traps, so a plugin can carry on
with less. Every write a call makes is collected and applied after it returns `ok`, as one edit the owner can undo
in one step. **Import from…** lists an importer only with `library.write` granted; **Export to…** lists an exporter
only with `files.export`, `pictures.read` and `library.read`.

`net` needs `net-hosts` in the manifest: at most 16, each a registrable domain (`example.org`) or `*.` and one
(`*.example.org`, its subdomains); no IP address, port, bare `*` or public suffix. The owner ticks which of them the
plugin may reach. A request to any other host, or a redirect to one, returns `net-error::denied` and is never sent.
Every request waits its turn in the site's lane like a download's, obeys robots.txt and Retry-After, never reaches a
private network, and carries no cookie and no session.

## The interfaces

The WIT lives in `crates/mezzotint-plugins/wit/`, package `mezzotint:plugin@0.1.0`; each interface carries its own
version. A picture action exports:

```wit
interface picture-action {
  use types.{gallery, picture};

  variant target {
    pictures(list<picture>),
    galleries(list<gallery>),
  }

  run: func(action: string, target: target) -> result<_, string>;
}
```

`action` is one of the manifest's action ids; `target` is what the owner picked. Returning `err` shows its text in
the window (never in a log) and applies nothing. What a gallery and its pictures say comes from `library`:

```wit
  /// Galleries matching a search query (Mezzotint's own syntax); hidden galleries are never listed.
  galleries: func(query: string) -> result<list<gallery-info>, error>;
  describe-gallery: func(handle: gallery) -> result<gallery-info, error>;
  describe-picture: func(handle: picture) -> result<picture-info, error>;
  pictures: func(handle: gallery) -> result<list<picture-info>, error>;
```

And writes go through `write` (collected, then applied as one undoable edit):

```wit
  set-tags: func(handle: gallery, tags: list<string>) -> result<_, error>;
  set-picture-tags: func(handle: picture, tags: list<string>) -> result<_, error>;
  set-note: func(handle: gallery, note: string) -> result<_, error>;
  set-title: func(handle: gallery, title: string) -> result<_, error>;
  add-to-collection: func(handle: gallery, collection: string) -> result<_, error>;
  rate: func(handle: picture, stars: u8) -> result<_, error>;
```

An importer reads the pick through `import` (names relative to it, no path above it, links skipped) and returns
the galleries to make; an exporter gets the chosen galleries as handles and writes through `export`:

```wit
interface %export {
  use types.{error};

  write: func(name: string, bytes: list<u8>) -> result<_, error>;
}
```

A file name is one plain name: no separator, no `..`, no leading dot. A taken name gets " (2)", never an overwrite.

### `net`

```wit
  get: func(url: string, kind: fetch-kind) -> result<page, net-error>;
```

One GET, waiting its turn on the site's lane. The answer is whatever the site said (a 404 is a page with status
404); `net-error` is `denied` (not a ticked host, or `net` not granted), `refused` (a private address, or
robots.txt), `too-large` (over 8 MiB), `timeout`, `stopped` (a lock, quick-hide, Stop, the call's deadline) or
`failed`. A call from a download job is held by Pause everything and the download hours like the job; one the owner
set off now is held only by Pause everything.

### Site plugins

A site plugin exports `site` and needs `sites.read`; the manifest's `sites` say which addresses it reads (`hosts`
with `net-hosts`' rules, `paths` as a site definition's regular expressions, at most 8 sites). Mezzotint calls
`read(site, address, pages)` with no pages first; the plugin answers with what it needs next:

```wit
  variant site-answer {
    /// Pages to fetch and hand back in the next call (at most 8; at most 32 calls and 64 pages per address).
    fetch(list<page-request>),
    gallery(gallery-answer),
    /// Gallery addresses, for Find its galleries (at most 1 000).
    listing(list<string>),
  }
```

Mezzotint fetches every page itself, through its polite downloader, and only on the address' own site: a page
elsewhere comes back as an error and is never asked for. It fetches the pictures too, at full size only: `thumb` is
kept, never requested, and a `full` that looks like a thumbnail address is dropped. Limits per address: 32 calls,
64 pages (8 per answer), 10 000 pictures, 200 tags; past the page and call limits the download fails with "The
plugin asked for too many pages". A plugin's error or trap shows on the site's health under **Sites**, its job's
error starting "Read by plugin". The owner's own site definition for a site beats a plugin; a plugin beats the
built-in definitions (see [sites](sites.md)). No cookies are ever sent for a plugin site: a site that needs a login
stays a definition's job.

### Decoders

```wit
  probe: func(format: string, head: list<u8>) -> bool;
```

`format` is the manifest's decoder id. `probe` sees the first 64 KiB and may decline a variant the plugin can't
read. `decode` gets the whole picture (at most 128 MiB) in memory and returns 8-bit RGBA, `width * height * 4`
bytes; `max-side` (960 for a thumbnail) is a hint for a smaller decode, such as an embedded preview. An answer over
Mezzotint's pixel or memory caps, or whose length doesn't match its size, is refused before anything is built.
Without an on decoder those pictures stay in the library unthumbnailed, and **Import** takes their extension only
while one is on.

## The manifest

`manifest.toml` beside the plugin's `Cargo.toml`, embedded into the component as its `mezzotint-plugin` custom
section. Unknown keys are refused; ids are `[a-z0-9-]`, at most 40 characters; labels at most 60; at most 20
actions. The sample's:

```toml
id = "sample"
name = "Sample"
version = "0.1.0"
description = "Tags landscapes, mirrors a picture, reads a page, imports a list, exports an index, reads PPM and albums."
permissions = [
  "library.read",
  "pictures.read",
  "library.write",
  "ui.menu",
  "files.export",
  "net",
  "decode",
  "sites.read",
]
net-hosts = ["example.org"]
actions = [
  { id = "tag-landscape", label = "Tag as landscape", applies-to = "pictures" },
  { id = "mirror-copy", label = "Mirror copy", applies-to = "pictures" },
  { id = "fetch-page", label = "Fetch example.org", applies-to = "galleries" },
]
importers = [{ id = "list-txt", label = "A list.txt folder" }]
exporters = [{ id = "index-html", label = "An index.html page" }]
decoders = [{ id = "ppm", name = "PPM", extensions = ["ppm"], magic = [{ offset = 0, hex = "5036" }] }]
sites = [{ id = "albums", name = "Album pages", hosts = ["example.org"], paths = ['^/album/\d+$', '^/albums$'] }]
```

A decoder (M25, `decode`) claims a format by `extensions` (three or four lower-case letters, what the library names
a picture by) and `magic` (hex bytes at an offset within the first 64): at most 8 decoders, 16 extensions and 8
patterns of at most 16 bytes each. Magic is matched first, then the extension; a format Mezzotint reads itself (JPEG,
PNG, GIF, WebP, TIFF, JPEG XL) never reaches a plugin, and when two plugins claim one format the first installed
wins. What `decode` returns is checked against Mezzotint's pixel and memory caps before anything is built from it.

Ask only for what the plugin uses: at install, an interface the component imports without its permission declared
is refused.

## Writing one in Rust

A `cdylib` crate with `wit-bindgen` (the version pinned in the sample's `Cargo.toml`), generated from the host's
WIT:

```rust
wit_bindgen::generate!({
    path: "../../crates/mezzotint-plugins/wit",
    world: "plugin",
});

struct Sample;

impl picture_action::Guest for Sample {
    fn run(action: String, target: Target) -> Result<(), String> {
        let pictures = match target {
            Target::Pictures(p) => p,
            Target::Galleries(_) => return Err("this action works on pictures".into()),
        };
        match action.as_str() {
            "tag-landscape" => tag_landscape(&pictures),
            _ => Err(format!("no action {action}")),
        }
    }
}

/// Adds "landscape" to every picture wider than tall, keeping its other tags.
fn tag_landscape(pictures: &[u64]) -> Result<(), String> {
    for &p in pictures {
        let info = library::describe_picture(p).map_err(why)?;
        if info.width > info.height && !info.tags.iter().any(|t| t == "landscape") {
            let mut tags = info.tags;
            tags.push("landscape".into());
            write::set_picture_tags(p, &tags).map_err(why)?;
        }
    }
    Ok(())
}
```

A plugin that offers only some hooks still exports the world's three; the others return an error. `plugins/sample/
src/lib.rs` has the whole file, importer and exporter included.

## Building

With the toolchain pinned in `mise.toml` (`mise install`: Rust with the `wasm32-unknown-unknown` target, and
`wasm-tools`):

```sh
cargo build --release --target wasm32-unknown-unknown            # the core module
wasm-tools component new target/wasm32-unknown-unknown/release/my_plugin.wasm -o component.wasm
cargo run -p mezzotint-plugins --bin embed-manifest -- component.wasm manifest.toml my-plugin.wasm
```

`embed-manifest` (in this repository) appends the manifest as the component's custom section; `my-plugin.wasm` is
the one file to install. `mise run plugin-examples` builds the examples this way into `plugins/examples/dist/`, and
`mise run plugin-fixture` the sample and misbehave fixtures; both remap paths so the bytes are the same on every
machine, and tests rebuild and compare them.

## Plugins from a file are unsigned

Mezzotint installs any plugin file the owner picks, with a warning that it isn't signed. The permissions are the
guard: grant only what a plugin needs, and only to plugins from somewhere you trust.

## The plugin directory

The **Directory** tab on **Plugins** lists plugins from a public repository, `TerrorSquad/mezzotint-plugins-directory`:
one `index.json` and its ed25519 signature `index.json.sig`. The addresses, the hosts plugin files may come from
and the public key are pinned in Mezzotint (`crates/mezzotint-core/src/directory.rs`). The directory ships switched
off (`directory::ENABLED` is false) until that repository is public; until then the Plugins screen shows no Directory tab
and nothing is asked.

Mezzotint asks for the list only when the owner presses **Check the directory** or **Refresh**, checks its signature
before reading it, and keeps it in memory until the library locks or closes. **Install…** fetches the plugin's file,
compares its size and SHA-256 with the entry, loads it as a picked file is loaded, and compares its manifest's id,
version and permissions with the entry; only then does the usual install card show, saying the file was checked.
A newer listed version of a plugin installed from the directory shows **Update available**; nothing updates by
itself.

To list a plugin, add an entry to `index.json` (`deny_unknown_fields`; at most 500 entries and 1 MiB):

```json
{
  "format": 1,
  "updated": "2026-12-16",
  "plugins": [{
    "id": "psd", "name": "Photoshop files", "version": "0.1.0",
    "description": "Shows .psd files by the flattened picture saved inside them.",
    "author": "Mezzotint", "homepage": "https://github.com/TerrorSquad/mezzotint-plugins-directory",
    "permissions": ["decode"], "netHosts": [],
    "url": "https://github.com/TerrorSquad/mezzotint-plugins-directory/releases/download/psd-0.1.0/psd.wasm",
    "sha256": "<lower-case hex SHA-256 of the file>", "size": 123456, "minMezzotint": "0.25"
  }]
}
```

`url` is `https` on `raw.githubusercontent.com` or `github.com` (the repository's raw files and release assets);
`id`, `version` and `permissions` must be the manifest's. Then sign the exact bytes you publish with the owner's
offline key, `tools/directory-sign.sh sign <key.pem> index.json`, and commit both files. The script's header says
how the key is made and kept; the public half goes into `directory::PUBLIC_KEY` in the release that turns the
directory on.
