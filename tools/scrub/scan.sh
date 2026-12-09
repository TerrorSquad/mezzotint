#!/bin/sh
# The history scan (ADR 0027, `mise run scrub`): every commit of every ref, read only. Writes target/scrub/:
#   gitleaks.json     secrets (gitleaks' rules plus tools/scrub/gitleaks.toml), values redacted
#   blobs.tsv         personal paths, host names and emails found in any blob, with the paths that held it
#   big.tsv           every blob over 1 MiB, and images.tsv every image, with whether HEAD still has it
#   identities.txt    commit authors and committers; trailers.txt the Claude attribution lines per kind
#   summary.txt       counts per category (what drafting-table/stillroom/qa/scrub-*.md copies; never the values)
# The report may quote what it found: it stays in target/, never committed. Nothing here rewrites anything.
set -eu
cd "$(git rev-parse --show-toplevel)"
out=target/scrub
mkdir -p "$out"

# scrub_rules_parse: gitleaks loads the config (and what it extends) before anything is scanned
printf '' | gitleaks stdin --no-banner --config tools/scrub/gitleaks.toml >/dev/null ||
	{ echo "scrub: tools/scrub/gitleaks.toml doesn't load" >&2; exit 1; }

gitleaks git --no-banner --redact --config tools/scrub/gitleaks.toml --log-opts="--all" \
	--report-format json --report-path "$out/gitleaks.json" --exit-code 0 . 2>"$out/gitleaks.log"

git log --all --format='author    %an <%ae>%ncommitter %cn <%ce>' | sort | uniq -c | sort -rn >"$out/identities.txt"
{
	printf 'commits with Co-Authored-By: Claude  %s\n' "$(git log --all --format=%B%x00 | tr '\0' '\n' | grep -ci '^Co-Authored-By: Claude' || true)"
	printf 'commits with Claude-Session:         %s\n' "$(git log --all --format=%B%x00 | tr '\0' '\n' | grep -c '^Claude-Session:' || true)"
	printf 'commits with Generated with Claude   %s\n' "$(git log --all --format=%B%x00 | tr '\0' '\n' | grep -ci 'Generated with \[Claude Code\]' || true)"
} >"$out/trailers.txt"

# Every blob once, with every path it was seen under; then its content through one cat-file --batch.
git rev-list --all --objects | python3 -I tools/scrub/blobs.py "$out"

python3 -I tools/scrub/summary.py "$out"
