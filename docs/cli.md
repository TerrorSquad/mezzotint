# The command line: `stillroom-cli`

`stillroom-cli` reads and changes your library from a terminal or a script, with plain lines or JSON out.

```text
stillroom-cli [--data DIR] [--json] [--key-stdin] <command>
```

- **The library** is `--data DIR`, else `STILLROOM_DATA_DIR` (or `DATA_DIR`), else the folder the Stillroom window
  opened last.
- **The key** of an encrypted library (its recovery key, as the window calls it) comes from `STILLROOM_KEY`, the
  file `STILLROOM_ENV_FILE` names, or a `.env` beside the library folder, as the window finds it. With
  `--key-stdin`, the first line of stdin is read instead: the recovery key itself, or the library's passphrase if it
  has one. Typed at a terminal it isn't shown. A line of 4 KiB or more is refused as too long. A key is never an
  argument (other users can read a program's arguments) and is never printed, logged or put in an error. A wrong
  key or none opens nothing and writes nothing.

  ```sh
  secret-tool lookup stillroom key | stillroom-cli --key-stdin ls
  ```

- **A gallery** is named by its folder name or its title.
- **What shows** is the window's usual view: hidden pictures and hidden galleries are left out. A hidden gallery
  isn't listed or searched, and named, it answers "no gallery" as a missing one does; there is no way to reveal
  hidden galleries here. Safe mode is the window's display switch and doesn't apply. When the list of hidden
  galleries can't be read, no gallery shows (as in the window) and a note on stderr says so.
- **Beside a running Stillroom:** `ls`, `show`, `search`, `tags` and `export` only read the library, so they work
  while the window has it open. `tag` and a download run here change it, so they refuse (exit 4) while a Stillroom
  holds the library.
- Text output is tab-separated lines, one per gallery, picture or tag. Errors go to stderr.

## Commands

### `ls`

Every gallery, newest first: title, picture count and size.

JSON: `{"galleries": [{"name", "title", "pictures", "bytes"}]}`. `name` is the folder name, `pictures` the count of
pictures (hidden pictures left out), `bytes` the size on disk.

### `show <gallery>`

The gallery's pictures in gallery order, hidden pictures left out: file, width x height, size, and whether it is
starred.

JSON: `{"gallery", "pictures": [{"file", "width", "height", "bytes", "starred"}]}`. `width` and `height` are `null`
when not known.

### `search <query>... [--pictures]`

The galleries a search matches, in the search syntax of Stillroom's search box (Help › Searching lists the fields:
`tag:beach`, `starred`, `-tag:sea`, `site:example.org`). The words join into one query, so quotes are needed only
around a phrase. With `--pictures`, the pictures it matches across the library instead.

JSON: `{"galleries": [...]}` as `ls` has them, or with `--pictures` `{"pictures": [{"gallery", "file"}]}`. A query
that doesn't parse is a usage error (exit 2).

### `tags <gallery>`

The gallery's tags, one per line.

JSON: `{"gallery", "tags": ["..."]}`.

### `tag <gallery>... [--add a,b] [--remove c]`

Adds and removes gallery tags, written the way the window's tag editor writes them (cleaned as it cleans them,
sealed with the key, entries another tool wrote kept). Tags are separated by commas. Refused while Stillroom has
the library open (exit 4): change tags there instead.

JSON: `{"tagged": [{"gallery", "tags"}]}`, each gallery's tags afterwards.

### `export <gallery>... --to DIR`

Copies each gallery's pictures out, plain, into a new folder named after its title under `DIR`, numbered in
gallery order (`0001.jpg`), as the window's Export does. It never overwrites, and a folder inside the library is
refused. For an encrypted library these copies are not encrypted.

JSON: `{"exported": [{"gallery", "files"}]}`, `files` the number of pictures written.

### `download <address>...`

- **With Stillroom running**, the addresses are handed to it and wait in its arrivals panel on the Downloads screen,
  like addresses from the "Send to Stillroom" bookmarklet: nothing downloads until you click there. They go to the
  running Stillroom whatever `--data` names, and download into the library it has open; no library folder or key is
  needed here. JSON: `{"handedOff", "ignored"}`, how many addresses were handed over and how many were dropped
  (one hand-off carries at most 1 MiB of addresses; the rest are counted as dropped).
- **With none running**, `stillroom-cli` downloads them itself, with your Settings (speeds, download hours, sites),
  holding the library so no window opens it meanwhile, and ends when they are done. It runs Stillroom's download
  engine as the window does, so it also carries on downloads already queued in the library and checks
  subscriptions that fall due while it runs; only the addresses given are reported. If Pause everything is on, it
  downloads nothing (exit 3). A big download that asks for a yes in the window stops at the question here
  (`confirm`). A download held behind a bot check on its site doesn't keep it waiting: it ends with that row
  `waiting`. JSON: `{"jobs": [{"address", "status", "pictures", "failed", "reason"}], "ignored"}`, `status` one of
  `done`, `failed`, `stopped`, `confirm` or `waiting`, `pictures` the pictures saved, `failed` those that failed and
  `reason` why a download isn't done (`null` when it is).

Only `http` and `https` addresses are kept (at most 1000); everything else is dropped and counted in `ignored`,
never shown.

## JSON fields

Field names are stable; a later version may add fields, never rename or remove one.

| Field | In | Meaning |
| --- | --- | --- |
| `galleries` | `ls`, `search` | The galleries, newest first. |
| `name` | `ls`, `search` | The gallery's folder name. |
| `title` | `ls`, `search` | Its title (the folder name when it has none). |
| `pictures` | `ls`, `search`, `show`, `download` | A count of pictures; in `show` and `search --pictures` the list of them. |
| `bytes` | `ls`, `search`, `show` | Size on disk, in bytes (sealed size in an encrypted library). |
| `gallery` | `show`, `search`, `tags`, `tag`, `export` | A gallery's folder name. |
| `file` | `show`, `search` | A picture's file name in its gallery folder. |
| `width`, `height` | `show` | In pixels, `null` when not known. |
| `starred` | `show` | Whether the picture is starred. |
| `tags` | `tags`, `tag` | The gallery's tags. |
| `tagged` | `tag` | Each gallery changed, with its tags afterwards. |
| `exported` | `export` | Each gallery exported. |
| `files` | `export` | The pictures written. |
| `handedOff` | `download` | Addresses handed to the running Stillroom. |
| `ignored` | `download` | Arguments dropped: not an `http` or `https` address, or over the limit. |
| `jobs` | `download` | One per address, when downloading here. |
| `address` | `download` | The address, as Stillroom wrote it out. |
| `status` | `download` | `done`, `failed`, `stopped`, `confirm` or `waiting`. |
| `failed` | `download` | Pictures that failed. |
| `reason` | `download` | Why the download isn't done, in words; `null` when it is. |
| `error` | every command | Present instead of the output when the command didn't work. |
| `kind` | `error` | `usage`, `failed`, `paused` or `busy`, as the exit code below. |
| `message` | `error` | What went wrong, in words. |

## Errors and exit codes

With `--json`, an error is printed on stdout as `{"error": {"kind", "message"}}`, and the exit code says which:

| Exit | `kind` | Meaning |
| --- | --- | --- |
| 0 | | Done. |
| 1 | `failed` | It didn't work: no such gallery, a wrong key, a download not done (its row says why). |
| 2 | `usage` | The command line is wrong: an unknown command or option, a missing argument, a search that doesn't parse. |
| 3 | `paused` | Pause everything is on, so nothing was downloaded. |
| 4 | `busy` | Another Stillroom (the app, or `stillroom-cli` downloading) has this library open, and the command would change it. |
