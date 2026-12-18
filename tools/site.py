#!/usr/bin/env python3
"""Builds the site's guide (docs/guide/*.md -> site/guide/*.html) and What's new (docs/whats-new.md and
CHANGELOG.md -> site/whats-new.html), in the look of site/faq.html. Python's standard library only, no framework:
the Markdown it reads is a small subset (headings, paragraphs, lists, tables, **bold**, `code`, [links](...)).

    python3 tools/site.py           write the pages
    python3 tools/site.py --check   fail when a page on disk differs from what the sources make, or a link is broken

The guide's pages are committed, so they are reviewed with their Markdown. whats-new.html isn't (site/.gitignore):
release-please changes CHANGELOG.md in its own pull request, so `pages.yml` runs this before it uploads site/.
"""

import html
import posixpath
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
GUIDE = ROOT / "docs" / "guide"
SITE = ROOT / "site"
BASE = "https://mezzotint.goranninkovic.com/"
# What's new stops at the last release under an earlier name; those names are built from parts so this file doesn't
# trip `no_old_names`
FIRST_BEFORE = "0.1.1"
OLD_NAMES = ["still" + "room", "lou" + "pe"]


def slug(text):
    return re.sub(r"[^a-z0-9]+", "-", text.lower()).strip("-")


def inline(text):
    """Escapes `text`, then turns `code`, **bold** and [links](x.md) into HTML. Code spans are left as written."""
    out = []
    # ``a ` b`` or `a`: code first, so nothing inside it is read as Markdown
    for i, part in enumerate(re.split(r"(``.+?``|`[^`]+`)", text)):
        if i % 2:
            out.append("<code>" + html.escape(part.strip("`").strip()) + "</code>")
            continue
        part = html.escape(part, quote=False)
        part = re.sub(r"\*\*(.+?)\*\*", r"<strong>\1</strong>", part)

        def link(m):
            label, href = m.group(1), m.group(2)
            href = re.sub(r"\.md(#|$)", r".html\1", href)
            return f'<a href="{html.escape(href)}">{label}</a>'

        out.append(re.sub(r"\[([^\]]+)\]\(([^)\s]+)\)", link, part))
    return "".join(out)


def markdown(text):
    """The subset's HTML and the page's title (its `# ` heading)."""
    title, blocks = None, []
    for block in re.split(r"\n\s*\n", text.strip()):
        lines = block.split("\n")
        head = re.match(r"(#{1,3}) (.+)", lines[0])
        if head and len(lines) == 1:
            level, words = len(head.group(1)), head.group(2)
            if level == 1:
                title = words
                blocks.append(f"<h1>{inline(words)}</h1>")
            else:
                blocks.append(f'<h{level} id="{slug(words)}">{inline(words)}</h{level}>')
        elif lines[0].startswith("|"):
            rows = [[c.strip() for c in line.strip().strip("|").split("|")] for line in lines]
            head_row, body = rows[0], rows[2:]
            th = "".join(f"<th>{inline(c)}</th>" for c in head_row)
            trs = "".join("<tr>" + "".join(f"<td>{inline(c)}</td>" for c in r) + "</tr>" for r in body)
            blocks.append(f"<table><thead><tr>{th}</tr></thead><tbody>{trs}</tbody></table>")
        elif re.match(r"(- |\d+\. )", lines[0]):
            tag = "ul" if lines[0].startswith("- ") else "ol"
            items = []
            for line in lines:
                m = re.match(r"(- |\d+\. )(.*)", line)
                if m:
                    items.append(m.group(2))
                else:  # a continuation line, indented
                    items[-1] += " " + line.strip()
            blocks.append(f"<{tag}>" + "".join(f"<li>{inline(i)}</li>" for i in items) + f"</{tag}>")
        else:
            blocks.append("<p>" + inline(" ".join(line.strip() for line in lines)) + "</p>")
    return title, "\n".join(blocks)


def shell(title, description, path, body, current=None, wrap="wrap narrow"):
    """A page in the site's look; `path` is its address under the site ("guide/viewer.html")."""
    up = "../" * path.count("/")
    full = f"{title} · Mezzotint" if title != "Mezzotint" else title

    def nav(href, words):
        mark = ' aria-current="page"' if words == current else ""
        return f'            <li><a href="{up}{href}"{mark}>{words}</a></li>'

    links = "\n".join(
        nav(h, w)
        for h, w in [
            ("./#features", "Features"),
            ("guide/", "Guide"),
            ("whats-new.html", "What's new"),
            ("privacy.html", "Privacy"),
            ("faq.html", "FAQ"),
            ("./#install", "Install"),
        ]
    )
    return f"""<!doctype html>
<html lang="en">
  <head>
    <meta charset="utf-8" />
    <meta name="viewport" content="width=device-width, initial-scale=1" />
    <title>{html.escape(full)}</title>
    <meta name="description" content="{html.escape(description)}" />
    <meta name="theme-color" content="#f6f3ec" media="(prefers-color-scheme: light)" />
    <meta name="theme-color" content="#0e131b" media="(prefers-color-scheme: dark)" />
    <link rel="icon" href="{up}icon.svg" type="image/svg+xml" />
    <link rel="stylesheet" href="{up}style.css" />
    <script src="{up}theme.js"></script>
    <link rel="canonical" href="{BASE}{path}" />
  </head>
  <body>
    <a class="skip" href="#main">Skip to content</a>
    <header class="site-header">
      <div class="wrap">
        <a class="brand" href="{up}./"><img src="{up}icon.svg" alt="" width="28" height="28" /><span>Mezzotint</span></a>
        <nav aria-label="Main">
          <ul>
{links}
          </ul>
        </nav>
        <fieldset class="theme" hidden>
          <legend class="vh">Theme</legend>
          <label><input type="radio" name="theme" value="system" /><span>System</span></label>
          <label><input type="radio" name="theme" value="light" /><span>Light</span></label>
          <label><input type="radio" name="theme" value="dark" /><span>Dark</span></label>
        </fieldset>
      </div>
    </header>

    <main id="main" class="page">
      <div class="{wrap}">
{body}
      </div>
    </main>

    <footer class="site-footer">
      <div class="wrap">
        <div class="footer-brand">
          <p class="footer-name">Mezzotint</p>
          <p>Free software under the <a href="https://www.gnu.org/licenses/gpl-3.0.html">GPL-3.0-or-later</a>. No account, no telemetry.</p>
        </div>
        <nav class="footer-cols" aria-label="Site">
          <div>
            <h2>Use it</h2>
            <ul>
              <li><a href="{up}./#install">Install</a></li>
              <li><a href="{up}guide/">Guide</a></li>
              <li><a href="{up}whats-new.html">What&rsquo;s new</a></li>
              <li><a href="{up}faq.html">FAQ</a></li>
            </ul>
          </div>
          <div>
            <h2>Trust</h2>
            <ul>
              <li><a href="{up}privacy.html">Privacy</a></li>
              <li><a href="https://github.com/TerrorSquad/mezzotint/blob/main/SECURITY.md">Security policy</a></li>
              <li><a href="https://github.com/TerrorSquad/mezzotint/blob/main/docs/security/threat-model.md">Threat model</a></li>
            </ul>
          </div>
          <div>
            <h2>Project</h2>
            <ul>
              <li><a href="https://github.com/TerrorSquad/mezzotint">GitHub</a></li>
              <li><a href="https://github.com/TerrorSquad/mezzotint/releases/latest">Releases</a></li>
              <li><a href="https://github.com/TerrorSquad/mezzotint/blob/main/CONTRIBUTING.md">Contributing</a></li>
              <li><a href="mailto:goran@goranninkovic.com">Contact</a></li>
            </ul>
          </div>
        </nav>
      </div>
    </footer>
  </body>
</html>
"""


def guide_groups():
    """[(group, [(stem, title)])] as docs/guide/index.md lists them: the side list's and Previous / Next's order."""
    groups = []
    for line in (GUIDE / "index.md").read_text(encoding="utf-8").splitlines():
        if line.startswith("## "):
            groups.append((line[3:], []))
        elif groups and (m := re.match(r"- \[([^\]]+)\]\(([a-z0-9-]+)\.md\)", line)):
            groups[-1][1].append((m.group(2), m.group(1)))
    return groups


def guide_list(groups, stem):
    """Every guide page under its group's name, `stem` marked as the page shown."""
    out = []
    for group, pages in groups:
        mark = {stem: ' aria-current="page"'}
        items = "".join(f'<li><a href="{s}.html"{mark.get(s, "")}>{inline(words)}</a></li>' for s, words in pages)
        out.append(f'<p class="guide-group">{inline(group)}</p>\n<ul>{items}</ul>')
    return "\n".join(out)


def shot(name, alt):
    """A screenshot from site/img in both themes, as the landing page shows them (theme.js follows the switch)."""
    for t in ("light", "dark"):
        for s in ("", "@2x"):
            if not (SITE / "img" / f"{name}-{t}{s}.webp").exists():
                sys.exit(f"site/img/{name}-{t}{s}.webp is missing: add {name} to tools/shots.sh's WebP list")
    return f"""<figure class="frame guide-shot">
  <picture>
    <source srcset="../img/{name}-dark.webp 1x, ../img/{name}-dark@2x.webp 2x" data-dark media="(prefers-color-scheme: dark)" />
    <img src="../img/{name}-light.webp" srcset="../img/{name}-light.webp 1x, ../img/{name}-light@2x.webp 2x" width="1280" height="875" alt="{html.escape(alt)}" />
  </picture>
</figure>"""


def guide_pages():
    """{site path: html} for every guide page. A page other than the index gets the side list of every page (folded
    above the text on a narrow screen), Previous and Next in index.md's order, and the screenshot its first line names,
    `<!-- shot: <name> | <alt text> -->`, after its first paragraph."""
    groups = guide_groups()
    order = [s for _, pages in groups for s, _ in pages]
    titles = dict(p for _, pages in groups for p in pages)
    pages = {}
    for md in sorted(GUIDE.glob("*.md")):
        text = md.read_text(encoding="utf-8")
        named = re.match(r"<!-- shot: ([a-z-]+) \| (.+?) -->\s*", text, re.S)
        if named:
            text = text[named.end():]
        title, body = markdown(text)
        if title is None:
            sys.exit(f"{md}: no '# ' title")
        description = f"The Mezzotint guide: {title.lower()}." if md.stem != "index" else "How to use Mezzotint."
        path = f"guide/{md.stem}.html"
        if md.stem == "index":
            pages[path] = shell(title, description, path, body, "Guide")
            continue
        if md.stem not in order:
            sys.exit(f"{md}: not listed in docs/guide/index.md")
        if named:
            figure = shot(named.group(1), " ".join(named.group(2).split()))
            head = body.index("</h1>") + len("</h1>\n")
            after = body.index("</p>", head) + len("</p>") if body.startswith("<p>", head) else head - 1
            body = body[:after] + "\n" + figure + body[after:]
        i = order.index(md.stem)
        pager = []
        if i > 0:
            pager.append(f'<a rel="prev" href="{order[i - 1]}.html"><small>Previous</small>{inline(titles[order[i - 1]])}</a>')
        if i + 1 < len(order):
            pager.append(f'<a rel="next" href="{order[i + 1]}.html"><small>Next</small>{inline(titles[order[i + 1]])}</a>')
        listed = guide_list(groups, md.stem)
        body = f"""<nav class="guide-nav" aria-label="Guide pages">
<p class="guide-home"><a href="./">The guide</a></p>
{listed}
</nav>
<div class="guide-main">
<details class="guide-toc">
<summary>All guide pages</summary>
<nav aria-label="Guide pages">
{listed}
</nav>
</details>
<p class="lede"><a href="./">Guide</a></p>
{body}
<nav class="pager" aria-label="Previous and next">
{chr(10).join(pager)}
</nav>
</div>"""
        pages[path] = shell(title, description, path, body, "Guide", "wrap guide")
    return pages


# Changelog scopes about building, testing and releasing Mezzotint rather than using it; What's new leaves their
# lines out of its list, and any line in the words of the code rather than of the window (DEV_WORDS)
INTERNAL = {"core", "ci", "build", "test", "deps", "release", "chore", "qa", "smoke", "fuzz", "scrub"}
DEV_WORDS = re.compile(
    r"release pr|metainfo|\b\w+\.(json|rs|toml)\b|, pure\b|ui thread|\btests?\b|\bci\b|\badr\b|\bapproves?\b"
)


def summaries():
    """{version: html} from docs/whats-new.md, a `## <version>` heading and a few lines for people each."""
    found = {}
    parts = re.split(r"^## (\S+)\n", (ROOT / "docs" / "whats-new.md").read_text(encoding="utf-8"), flags=re.M)
    for version, text in zip(parts[1::2], parts[2::2]):
        found[version] = markdown(text)[1]
    return found


def change_line(line):
    """A changelog line as What's new lists it, or None when it is internal: commit links and milestone tags taken
    out. Its second value is what tells near-duplicates apart, the words after the scope."""
    item = re.sub(r"\s*\(\[[0-9a-f]{7,}\]\([^)]*\)\)", "", line[2:])
    item = re.sub(r"\s*\(M\d+\)", "", item)
    m = re.match(r"\*\*([^*]+?):\*\* (.*)", item)
    scopes, words = (m.group(1), m.group(2)) if m else ("", item)
    lower = item.lower()
    if any(w in lower for w in OLD_NAMES) or DEV_WORDS.search(lower):
        return None
    if scopes and all(s.strip() in INTERNAL for s in scopes.split(",")):
        return None
    return item, re.sub(r"[\W_]+", " ", words.lower()).strip()


def whats_new(check=False):
    """site/whats-new.html from CHANGELOG.md and docs/whats-new.md: each version a heading whose id is the version
    (the app opens whats-new.html#<version>), its summary for people, then the changelog's list folded under Every
    change (internal lines, milestone tags and repeated lines left out). A version with no summary shows the list
    alone; with `check`, the newest release without one fails. It stops before FIRST_BEFORE, the last release under
    an earlier name."""
    told = summaries()
    blocks = ["<h1>What's new</h1>", '<p class="lede">What changed in each release, newest first.</p>']
    version, groups, seen = None, [], set()

    def flush():
        if version is None:
            return
        listed = "\n".join(
            f"<h3>{inline(head)}</h3>\n<ul>" + "".join(f"<li>{inline(i)}</li>" for i in items) + "</ul>"
            for head, items in groups
            if items
        )
        if version in told:
            blocks.append(told[version])
            if listed:
                blocks.append(f'<details class="changes">\n<summary>Every change</summary>\n{listed}\n</details>')
        elif listed:
            blocks.append(listed)

    for line in (ROOT / "CHANGELOG.md").read_text(encoding="utf-8").splitlines():
        heading = re.match(r"## \[?([0-9][^\]\s]*)\]?(?:\([^)]*\))? \((\d{4}-\d{2}-\d{2})\)", line)
        if heading:
            flush()
            v, date = heading.groups()
            if v == FIRST_BEFORE:
                version = None
                break
            if check and version is None and v not in told:
                sys.exit(f"docs/whats-new.md has no summary for {v}, the newest release: write one on the release PR")
            version, groups, seen = v, [], set()
            blocks.append(f'<h2 id="{v}">{v} <small>{date}</small></h2>')
        elif line.startswith("### "):
            groups.append((line[4:], []))
        elif line.startswith("* ") and groups:
            kept = change_line(line)
            if kept and kept[1] not in seen:
                seen.add(kept[1])
                groups[-1][1].append(kept[0])
    flush()
    page = shell("What's new", "What changed in each Mezzotint release.", "whats-new.html", "\n".join(blocks), "What's new")
    return {"whats-new.html": page}


def broken_links(pages):
    """Links between the built pages that lead nowhere: a missing page, or a missing #anchor on a built one."""
    problems = []
    for path, text in pages.items():
        for href in re.findall(r'<a href="([^"]+)"', text):
            if re.match(r"[a-z]+:", href):
                continue
            target, _, anchor = href.partition("#")
            resolved = posixpath.normpath(posixpath.join(posixpath.dirname(path), target)) if target else path
            if not target or target.endswith("/") or resolved in (".", "guide"):
                resolved = path if not target else posixpath.normpath(posixpath.join(resolved, "index.html"))
            if resolved in pages:
                if anchor and f'id="{anchor}"' not in pages[resolved]:
                    problems.append(f"{path}: {href} (no #{anchor})")
            elif not (SITE / resolved).exists():
                problems.append(f"{path}: {href}")
    return problems


def main():
    guide = guide_pages()
    pages = guide | whats_new("--check" in sys.argv)
    problems = broken_links(pages)
    if problems:
        sys.exit("broken links:\n  " + "\n  ".join(problems))
    if "--check" in sys.argv:
        stale = [p for p, text in guide.items() if not (SITE / p).exists() or (SITE / p).read_text() != text]
        stale += [p.relative_to(SITE).as_posix() for p in (SITE / "guide").glob("*.html")
                  if p.relative_to(SITE).as_posix() not in pages]
        if stale:
            sys.exit("stale site pages (run python3 tools/site.py): " + ", ".join(stale))
        return
    (SITE / "guide").mkdir(exist_ok=True)
    for old in (SITE / "guide").glob("*.html"):
        if f"guide/{old.name}" not in pages:
            old.unlink()
    for path, text in pages.items():
        (SITE / path).write_text(text, encoding="utf-8")


if __name__ == "__main__":
    main()
