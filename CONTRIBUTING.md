# Contributing to Mezzotint

Thank you for helping. This page is for people; [CLAUDE.md](CLAUDE.md) is the longer guide written for coding
agents, and it holds every rule in detail. Where the two seem to disagree, ask in the pull request.

## Building

- Install [mise](https://mise.jdx.dev) and run `mise install` in the repository: it installs the pinned Rust
  toolchain and every dev tool (`mise.toml`).
- Install forge (`brew install terrorsquad/tap/forge-git`), then run `forge install` and `git lfs install --local
  --skip-repo`: forge runs every git hook (`forge.toml`), the approved screenshots' upload included, and Git LFS only
  reads and writes them.
- On Debian or Ubuntu: `sudo apt install libfontconfig-dev libxkbcommon-x11-dev libxcb1-dev` (and
  `mesa-vulkan-drivers` if the machine has no Vulkan driver).
- `mise run app` opens the window (release build); `mise run dev` runs `mezzotint-cli` ([docs/cli.md](docs/cli.md)).

## Checking your change

- `mise run check` before every commit: formatting, `typos`, clippy with warnings as errors, unused and denied
  dependencies, and every test. It must be green.
- `mise run quick` while you iterate: only the crates you changed and those depending on them.
- `mise run test` runs the tests alone; `mise run smoke` and `mise run screens` check the real window and its
  approved screenshots ([CLAUDE.md](CLAUDE.md), Commands).
- Integration tests are one binary per crate, `tests/it.rs`: a new test file is a `mod` there, never a new binary.

## Development


```sh
mise run check      # fmt, clippy (-D warnings), cargo-machete, cargo-deny, tests
mise run test       # tests only (cargo-nextest)
mise run smoke      # the real window under Xvfb, screenshots in target/smoke/ (xvfb, xdotool, imagemagick)
mise run install-smoke  # the desktop install under Xvfb: a mezzotint:// link reaches the one window (xdg-utils too)
mise run extension  # pack the browser extension (extension/) into target/extension/ for Firefox and Chrome
```

The test suite also renders each screen offscreen into `target/smoke/` (`tests/smoke.rs`; it skips with a note when
there's no Vulkan driver). The 50k bench is ignored by default: point it at a big library (about 300 galleries and
50,000 pictures) and run it in release:

```sh
MEZZOTINT_BENCH_DATA=~/big-library cargo nextest run -p mezzotint-app --test bench --run-ignored only --release --no-capture
```

The workspace has four crates of its own, plus a test-only fake gallery site (`crates/mezzotint-fake-site`; `cargo
run -p mezzotint-fake-site --example serve` prints its address):

- **`mezzotint-core`**: everything that touches the library: keys, sealed files, galleries, stars, thumbnails, the
  index and the download engine (`download/`). No GUI dependency, so it's tested headless.
- **`mezzotint-sites`**: what Mezzotint knows about gallery sites: reading pages, picture and gallery addresses,
  names, cookies, robots.txt, retries and dHash. Pure functions, no network or disk.
- **`mezzotint-plugins`**: the plugin host: a WASM sandbox (wasmtime, no WASI), permissions and the hooks; writing
  a plugin is in [docs/plugins.md](docs/plugins.md).
- **`mezzotint-app`**: the GPUI window, built on [gpui-kit](https://github.com/longbridge/gpui-kit).

The library format is Mezzotint's own ([ADR 0010](docs/adr/0010-mezzotint-owns-its-library-format.md)); fixtures
and snapshots in the tests pin it. Design decisions are recorded in [`docs/adr`](docs/adr).

Every workflow starts only by hand. A release: run **Release Please** (Actions), merge the pull request it opens, then
run it again; that run tags the version and starts `release.yml`, in which
[dist](https://opensource.axo.dev/cargo-dist/) builds the Linux archive with its sums, the SBOM and attestations.
Once that release is out, run Release extras by hand (Actions, with the tag): `release-extras.yml` adds the AppImage, the macOS app (built on a macOS runner by `tools/macos-release.sh`,
which uploads its zip and pushes the cask to the Homebrew tap with the `TAP_DEPLOY_KEY` deploy key) and the release notes.
If that job can't run, `tools/macos-release.sh <tag>` does the same by hand on a Mac. `release.yml` is generated from `dist-workspace.toml`: run `dist generate` after changing
it (`mise run check` runs `tools/check-dist.sh`, which fails when they disagree).

## Rules a change keeps

- **The library format is a promise** ([ADR 0010](docs/adr/0010-mezzotint-owns-its-library-format.md)): a change
  that would stop an existing library opening needs a migration and a test that opens the old shape.
- **Commits** follow [Conventional Commits](https://www.conventionalcommits.org/) (`feat(core): …`, `fix(app): …`).
- **Significant decisions** are recorded as an ADR in [docs/adr/](docs/adr/README.md).
- **Every behaviour gets a test.** Comments say why, in plain English.
- **Every visible change** updates its page of the guide, in Markdown under `docs/guide/` (`mise run site` builds
  it); the changelog is What's new.
- **The window's QA rules** (CLAUDE.md, "QA (M32)"): a clickable control goes through a `chrome` helper; a new
  screen, Settings page or dialog action is a route in the crawler; a new user task gets a `.walk` script and a click
  budget; labels follow the copy lint's lists.
- **Dependencies** must be under a licence on `deny.toml`'s list (checked by `cargo deny` in `mise run check`). One
  that isn't is refused; the list is not widened to let it in.
- **No secrets or personal paths** in code, tests, docs or commit messages: test addresses use `example.org` and
  the fake site.

## Adding a site family

Site families are TOML definitions read by one interpreter ([docs/sites.md](docs/sites.md),
[ADR 0011](docs/adr/0011-site-families-and-definitions.md)).

- A family names **software** (a gallery program, a blog's gallery), never a site: no host names in `builtin/`.
- Families are for general gallery software. Software built for adult content isn't taken as a built-in family.
- A definition never carries credentials: no headers, no POST, nothing named like a key or token.
- Full size only: a thumbnail is never requested or saved as the picture.
- No code, patterns, regexes or test data from gallery-dl or any other GPL-2.0-only downloader. Cite the software's
  own public docs, source or guest pages in the TOML header.
- Examples in the repository are safe for work (museum open access, Wikimedia Commons).
- Test it against the fake site's `start_as` (`crates/mezzotint-fake-site`), and keep
  `crates/mezzotint-core/tests/sites_docs.rs` green.

## Plugins

Plugins are WebAssembly components built against the WIT in `crates/mezzotint-plugins/wit/`; see
[docs/plugins.md](docs/plugins.md). Third-party plugins live in their own repositories; only first-party examples
live here, under `plugins/`.

## AI-assisted contributions

Allowed. You answer for every line you submit as if you had typed it: read it, test it, and be ready to explain it.

## Licence

Mezzotint is under the GNU General Public License, version 3 or later ([LICENSE](LICENSE)). Every file in this
repository is GPL-3.0-or-later unless it says otherwise; files under another licence are listed in
[THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md). By contributing you agree your contribution is under the same
licence. There are no per-file licence headers.

## Conduct and security

Everyone taking part follows the [code of conduct](CODE_OF_CONDUCT.md). Report a security problem privately as
[SECURITY.md](SECURITY.md) says, never in a public issue.
