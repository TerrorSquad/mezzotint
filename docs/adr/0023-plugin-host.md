# 0023. The plugin host: a WASM sandbox, permissions, picture actions, importers and exporters

- Date: 2026-12-14
- Status: Accepted (M24 Task 2 measured the size and build time below; implemented through Task 10, the authoring guide is docs/plugins.md)

## Context

Milestone 24 lets the owner install a plugin (one `.wasm` file), see what it asks for, grant or refuse each
permission, and get its picture actions in the menus and palette and its importers and exporters under **Import
from** / **Export to**. A plugin is code the owner didn't write running beside an encrypted library, so the host has
to bound what it can reach (no filesystem, no network, no key, no hidden gallery, nothing while locked or covered),
how long it runs and how much memory it takes. Plan: `drafting-table/stillroom/plans/2026-12-14-m24-plugin-host.md`.

## Decision

### 1. Runtime: wasmtime with the component model, WIT versioned per hook

- `wasmtime` directly (default features off; runtime, cranelift, component-model, parallel-compilation, std), one
  WIT package `stillroom:plugin@0.1.0` (`crates/stillroom-plugins/wit/`). The hooks `picture-action`, `importer`
  and `exporter` are separate interfaces, so each can move to a new version alone; the host links the past versions
  it still supports, and a plugin asking for a version it doesn't know is refused at install: "made for a newer
  Stillroom".
- Not Extism: it runs on wasmtime anyway, with an untyped byte ABI and WASI on by default, and stands between us and
  the controls below. Typed WIT gives per-hook versions and lets the install check read exactly what a plugin
  imports.
- No WASI at all. Plugins are built for `wasm32-unknown-unknown` and made components with `wasm-tools component
  new`; the linker defines only our interfaces, so a component importing anything else (`wasi:filesystem`,
  `wasi:sockets`, ...) fails to instantiate and is refused at install, named in the message.
- Sandbox: epoch interruption (not fuel, which costs 10-30 % on hot loops) with a ticker every 50 ms while a call
  runs; 30 s per picture action, 10 min per importer or exporter; `StoreLimits` of **512 MiB** linear memory per call
  (owner answer), 10 000 table elements, one memory (instances and tables: see below); a 1 MiB wasm stack; one fresh `Store` and
  instance per call, so nothing survives between calls. The compiled component is kept in memory per open library
  only: `Component::deserialize` is `unsafe` (forbidden here) and a compiled cache would be a plain file in a sealed
  library. Calls run off the UI thread, one at a time per library.
- Licence: wasmtime and cranelift are Apache-2.0 WITH LLVM-exception, which is GPL-3 compatible (Apache-2.0 is, and
  the exception only adds permissions). `deny.toml` allows the expression for the whole tree (owner answer).
- Cargo feature `plugins` on `stillroom-app`, **on by default** (owner answer; M29's size budget counts it). The
  estimate was 9-14 MB; measured (M24 Task 2, macOS arm64, `cargo build --release -p stillroom-app --bin stillroom`
  with and without the feature, a small `main` hook so the runtime was actually linked, then `strip`):
  **69 093 752 bytes without, 79 435 656 with: +10.3 MB (+15 %)** (unstripped 92.5 MB and 106.9 MB). Under the
  15 MB line, so cranelift stays and `pulley` remains only the noted fallback for M29. Build cost: with every other
  crate already built in release, the feature's build (wasmtime, cranelift and their family, then the app) took
  3 min 33 s against 35 s for the app alone: about **+3 min** of a cold release build on this machine, paid once
  (incremental builds don't recompile them). `cargo bloat` wasn't installed; the stripped delta is the number.
- The sandbox's measured shape (`src/runtime.rs`): the deadline is checked by an epoch callback on every 50 ms tick
  against real time and a stop generation, so `stop_all` is "bump the generation, bump the epoch"; the memory cap
  ends the call with a clear reason (the limiter returns an error) instead of a failed `memory.grow` the plugin
  could ignore. A component from `wasm-tools component new` carries small shim and fixup modules besides its own
  for imports that pass lists, so a call may hold up to 8 core instances and 4 tables (one memory), not one each.

### 2. Permissions

A plugin declares permissions in its manifest; at install every interface the component imports must belong to a
declared one (`Manifest::imports_allowed`), else it is refused. The owner grants each separately; nothing is
granted by default. A call into an ungranted capability returns `error::denied`, never a trap.

| Permission | Opens | Never gives |
|---|---|---|
| `library.read` | `library`: titles, tags, ratings, colour labels, notes, sizes, kinds, a source's site name | folder names, paths, hidden, set-aside or trashed items, seen history, places, the archive, jobs, cookies |
| `pictures.read` | `pictures.read`: plain bytes of a handed or listed picture (128 MiB each, 2 GiB a call) | sealed bytes, thumbnails, a picture not reached through a handle |
| `library.write` | `write` (organising writes, `add-picture`, `new-gallery` for importers) and an importer's `import` source | deletes of any kind |
| `ui.menu` | the plugin's actions in the right-click menus and the palette | drawing anything |
| `files.export` | `export.write` into the folder picked in the Export dialog | the path, reading there, overwriting, names with a separator, `..` or a leading dot |

- **No `net` in M24** (owner answer): no network interface exists in the WIT, `net` isn't a permission and
  `net-hosts` isn't a manifest key. It comes with M25's site plugins, through the download lanes.
  *Amended by ADR 0025 (M25):* `net` is now a permission opening `stillroom:plugin/net@0.1.0` (one `get`, GET
  only, pages and JSON, at most 8 MiB), with `net-hosts` in the manifest and the granted subset as `netHosts` (and
  the asked list as `askedHosts`) in `plugins.json`; every request goes through `Net::plugin_get`. Two more
  permissions gate exports and open no interface: `sites.read` (the `site` hook, a site plugin's `sites`) and
  `decode` (the `decoder` hook, a decoder plugin's `decoders`); each needs its manifest list and the list needs it.
- Galleries and pictures reach a plugin as opaque `u64` handles minted per call, never names, content ids or paths.
- Every `library` call lists through `OpenLibrary`'s listings with `Shown::Usual` (or safe only in Safe mode),
  whatever the window shows: a reveal is never passed on.
- **Stopping:** `PluginHost::stop_all()` sets every running store's deadline to now and drops its collected writes;
  the lock, quick-hide's cover, the panic key, a narrowing view, closing the library and quit call it. A call is
  refused while locked, covered, converting or while Safe mode changes.

### 3. Where plugins and grants live: per library, sealed

`<data>/stillroom/plugins/<id>.wasm` (the component as picked, sealed with a key) and `plugins.json` (id, version,
SHA-256 of the plain wasm, on, the permissions the manifest asks for (`asked`, so a grant or an update is checked
without compiling), granted permissions, installed time; sealed with a key; unknown keys kept; no `netHosts` until
M25's `net`). Install checks the size (at most 32 MiB), the manifest and every import before writing anything, and
replaces a plugin under the same id only when the owner confirms the update; remove takes only `plugins/<id>.wasm`
and its entry. Per
library because what may be read differs per library, a keyed library's list is sealed with its key and travels in
its backup, and another library sees none of it. Both get `OWN_FILES` rows; backups include them; restore and import
never bring plugins in. A digest mismatch shows "Damaged, reinstall" and is never compiled. Unsigned plugins from a
file install with a clear warning (owner answer); the grants still bound them, and signatures come with M25's
directory. *Amended by ADR 0025 (M25):* `plugins.json` also keeps `askedHosts` and `netHosts` (decision 1 there)
and `source`, `file` or `directory` (missing reads as `file`); a plugin from the signed directory installs through
the same card and the same `grants::install` checks, its file first matched to the list's size and SHA-256 and its
manifest to the entry. Unsigned installs from a file stay allowed beside it, with the warning (owner answer 6).

### 4. New pictures, importers and exporters

- A call's writes are collected and, only when it returns ok, applied as one `Edit::Batch` through
  `StillroomApp::apply_edit`, so one Undo takes back the whole call. A new picture (`add-picture`) is checked (128
  MiB, a kind the library accepts, its dimensions) and written as an import writes one, as `Edit::AddPictures`,
  undone by setting it aside. A trap or error applies nothing.
- Importers see the owner's pick only through `import` (relative names, symlinks skipped, at most 10 000 entries,
  128 MiB a read) and return galleries the host writes under free names (`Edit::Imported`, undone by trashing). No
  source file is moved or removed, and no source path is recorded.
- Exporters run inside M18's Export dialog (inside-the-library folders refused, the "not encrypted" warning first)
  and write through `export.write`, atomically, into the picked folder only.

### 5. Manifest

TOML in the component's `stillroom-plugin` custom section (`id`, `name`, `version`, `description`, `permissions`,
`actions = [{ id, label, applies-to }]`, `importers`, `exporters`), appended by the host crate's `embed-manifest`
tool, so a plugin is one file. `deny_unknown_fields`; ids `[a-z0-9-]{1,40}`, unique across actions, importers and
exporters; names and labels at most 60 characters; at most 20 of each; actions need `ui.menu`, importers
`library.write`, exporters `files.export`; at most 64 KiB. The sample (`plugins/sample/`) and the sandbox's bad
citizens (`plugins/misbehave/`) are separate Cargo projects outside the workspace, prebuilt into the crate's test
fixtures with a checksum test.

### 6. Actions and ids

Registry rows `app.plugins`, `plugins.install`, `plugins.remove`, `plugins.toggle`, `plugins.cancel`,
`library.import_from`, `library.export_to`, and one slot `plugins.actions` that the menus expand into the on
plugins' actions. Plugin actions aren't keybindable in M24 (owner answer).

## Consequences

- stillroom-core and the CLI stay wasmtime-free: only `stillroom-plugins` (and the app behind `plugins`) depend on it.
- The release grows by the measured size (Task 2); a clean build pays cranelift's compile once.
- A plugin can do only what a WIT interface offers and the owner granted; a new capability is a new interface, a
  `permission::IMPORTS` row and a permission in the grant dialog.
