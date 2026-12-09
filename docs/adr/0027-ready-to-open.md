# 0027. Ready to open: licence, history scrub, community files and the threat model

- Date: 2026-12-19
- Status: Accepted

## Context

The repository is private and will go public after M27 and M28. Before then it needs to be licensed throughout,
scanned for secrets, personal paths and pictures of unknown origin, and given the files contributors and security
reporters look for: CONTRIBUTING, a code of conduct, a security policy, issue forms and a threat model. None of it
is runtime code, but it sets rules every later change keeps (what may be committed, who may rewrite history, where
a security report goes). Plan: `drafting-table/mezzotint/plans/2026-12-19-m27-ready-to-open.md`; the owner's answers (2026-12-19) are
recorded there.

## Decision

### 1. Licence

- **GPL-3.0-or-later stays** (`LICENSE`, `license.workspace`, cargo-deny's allow list, README). Owner ruling
  2026-11-29.
- **No per-file licence headers.** `license.workspace` and one line in CONTRIBUTING ("every file is
  GPL-3.0-or-later unless it says otherwise") carry it; headers on ~400 files are churn for no legal gain. Files
  under another licence already say so (`THIRD-PARTY-NOTICES.md`, vendored assets).
- **Every `Cargo.toml` in the tree is checked, not only the workspace's:** `plugins/*` and `fuzz/` sit outside it
  and are published with the repo (`every_manifest_is_gpl3_or_later`).
- **New dependencies stay compatible through `cargo deny check licenses`** in `mise run check`. A dependency whose
  licence isn't on `deny.toml`'s list is refused, never added to the list.
- **Bundled assets are audited once:** fonts, icons, `assets/theme.json`, the test pictures, the demo library
  manifest. Each third-party asset gets a row in `THIRD-PARTY-NOTICES.md` with its licence and source; one with no
  known licence is replaced or removed (`fixture_pictures_have_a_notice`). The CLIP model is downloaded, never in
  the repo.

### 2. History scrub: agents scan, the owner rewrites

- **No agent rewrites history, force-pushes or deletes a ref.** Agents scan and prepare the recipe; the owner runs
  it.
- **The scan (`tools/scrub/scan.sh`, `mise run scrub`) covers every commit of every ref:** secrets (gitleaks' rules
  plus Mezzotint's: `MEZZOTINT_KEY=` with a value, key texts, `passphrase.json`, cookies and sessions, `.env`
  files, private keys, the directory signing key, tokens), personal paths and host names, emails other than the
  commit identities, real site hosts in tests, every blob over 1 MiB and every image (traced to a licence or
  flagged), commit identities, and the largest blobs. Known false positives (fixture keys, fuzz seeds) are in
  `tools/scrub/allow.toml`, each with a reason; a key-shaped string outside the fixtures is never silenced
  (`fixture_keys_are_allow_listed`).
- **The full report stays in `target/scrub/`, never committed** (it may quote what it found). A summary of counts
  and categories only goes into `drafting-table/mezzotint/qa/scrub-2026-12-19.md` and the PR.
- **Findings in `HEAD` are fixed in M27 as ordinary commits.** Findings only in history go into the owner's
  recipe (`git filter-repo` with `--invert-paths`, `--replace-text`, `--mailmap`), written down, not run.
- **One rewrite, before going public, after the parked M26 branches merge** (owner answer 2026-12-19). It drops
  the Claude attribution trailers (`Co-Authored-By: Claude…`, `Claude-Session:`) and whatever the scan finds, in
  the same pass, on a fresh mirror clone; then every branch and tag is force-pushed and every worktree re-cloned.
  One pass because each rewrite changes every hash (commit references in `docs/plans`, open branches). No commit
  or PR carries Claude attribution from here on, so the rewrite has nothing new to drop.
- **A leaked secret is rotated whatever the rewrite does:** a rewrite doesn't un-leak a clone. The report names
  the secret and where to rotate it, never its value.
- **Guards against new leaks:** `gitleaks git --pre-commit --staged` in the pre-commit hook (`forge.toml`, beside
  `cargo fmt`) and `gitleaks dir` over the tree in `mise run check`, both with `tools/scrub/gitleaks.toml`.
  `gitleaks` is pinned in `mise.toml`.
- **Commit identities:** a `.mailmap` maps the second address to the main one for display; the raw history keeps
  it unless the rewrite maps it too (owner's choice in the recipe).

### 3. CONTRIBUTING

- **One short `CONTRIBUTING.md` at the root, linking out rather than copying:** building, `mise run check` /
  `quick`, the test layout, the library-format promise (ADR 0010), conventional commits, ADRs, the QA rules new
  code keeps, Help and `WHATS_NEW` for visible changes, the licence line, and AI-assisted contributions (allowed;
  the contributor answers for every line).
- **"Adding a site family":** `docs/sites.md`'s format and ADR 0011's rules (software, never a site; no
  credentials; full size only; no GPL-2.0-only downloader code, patterns or test data; SFW examples), tested with
  the fake site's `start_as` and `tests/sites_docs.rs`.
- **Plugins point at `docs/plugins.md`;** third-party plugins live outside this repo.
- **CLAUDE.md is the agent guide, CONTRIBUTING the people's.** Every `mise run <task>` CONTRIBUTING names is a
  task in `mise.toml` (`contributing_commands_exist`); its relative links resolve (`contributing_links_resolve`).

### 4. Issue forms

- **Four GitHub issue forms:** `bug.yml` (version from Settings › About's **Copy details**, install kind, OS,
  steps, a required "I removed addresses, gallery names and anything private" box), `feature.yml`,
  `site-definition.yml` (a family of software with its public docs, never "support <site>"), `config.yml` (blank
  issues off; security reports link to `SECURITY.md`; no questions link while Discussions is off).
- **No form asks for a library, a key, logs with addresses or screenshots of pictures**
  (`bug_form_asks_nothing_private`). The app is about private libraries; the forms must not invite pasting them.
- **A PR template:** `mise run check` green, Help and `WHATS_NEW` for visible changes, an ADR for a significant
  decision, no secrets or personal paths.
- `issue_forms_parse` checks the forms' keys without a new dependency.

### 5. Code of conduct

- **Contributor Covenant 2.1, verbatim,** enforcement contact `CONTACT-ADDRESS-TBD` until the owner gives one. A
  recognised text invites no argument; 2.1 is stable and widely used.
- `CODE_OF_CONDUCT.md` and `SECURITY.md` carry the same contact, the placeholder or one real address
  (`contact_placeholder_or_address`); the owner's address replaces both in one commit.

### 6. Security policy

- **`SECURITY.md`: report privately, never in an issue,** through GitHub's private vulnerability reporting (turned
  on by the owner once public) or the contact address. The latest release only is supported. Acknowledgement
  within 7 days is a goal, not a promise; fix, then disclose, credit if wanted.
- **Scope:** in, the app, the CLI, the library format, the plugin sandbox and the download engine's rules; out, a
  third-party plugin acting within its granted permissions, sites' content, and an attacker holding the unlocked
  session and the key.
- **No PGP key and no bug bounty,** said plainly.

### 7. The threat model is the long form of Help's Encryption page

- **`docs/security/threat-model.md` follows Help's `encryption` topic** (M12, M18): same claims, same words; Help
  stays the short in-app version and gains no outside link. It says what Mezzotint keeps, whom it guards against
  (the disk or a backup while locked, another local user, a web page opening `mezzotint://`, a hostile site, a
  hostile plugin, a shoulder-surfer or screen share), each defence with its ADR (0008, 0009, 0010, 0016, 0019,
  0022, 0023, 0025, 0026), and what it does not protect against: malware running as the user while unlocked, a
  keylogger, the OS's swap and caches outside the library, file sizes, counts and times, a hidden gallery against
  someone with the key, a forgotten passphrase (unrecoverable).
- **Each defence names the test that holds it** (`cli_key_*`, `nothing_plain_left`, `no_outside_links`,
  `tray_menu_has_no_names`, `sql_has_no_user_text`, …); `threat_model_tests_exist` fails when a named test is
  gone.
- **`threat_model_matches_help`** (app's `tests/help.rs`) checks shared facts appear in both: Argon2id m 64 MiB
  t 3 p 4, AES-256-GCM, `STILLRM1`, a forgotten passphrase can't be recovered, no outside links. Where they
  disagree Help is corrected, with a `WHATS_NEW` line.

### 8. Verification without CI minutes

The `repo_files` guards (a module of core's `it` binary, no new binary) and `gitleaks dir` run in
`mise run check`; the history scan runs locally. Issue forms rendering, private reporting and Discussions are
checked on GitHub by the owner after going public. Nothing in M27 needs a Linux build, a container or Actions.

## Consequences

- The repository can go public once the owner gives the contact address, runs the one rewrite and turns on
  private reporting; nothing else blocks it.
- Every commit is scanned for secrets before it lands, and `check` scans the tree.
- The rewrite changes every hash once: commit references in older plans stop resolving, parked branches must merge
  first, and every clone and worktree is made again.
- The threat model and Help's Encryption page can't drift apart unnoticed, and a renamed guard test breaks the
  model's link to it.
- Contributors get one short page; agents keep CLAUDE.md. Two documents, one set of commands.

## Alternatives

- **Per-file SPDX headers:** refused, churn without legal gain.
- **No rewrite:** the plan's default; the owner chose one rewrite to drop the attribution trailers.
- **A rewrite per finding, or by an agent:** refused; each changes every hash, and history is the owner's.
- **Contributor Covenant 3.0 or our own text:** 2.1 for its stable, recognised wording.
- **A PGP key or a bug bounty:** not with one maintainer; private reporting is encrypted in transit.
