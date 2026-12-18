# The Mezzotint website

Plain HTML, one stylesheet (`style.css`). The only script is `theme.js`, the theme switch in every page's header
(System, Light or Dark, kept in `localStorage`, set before the page paints, the screenshots following it); with
scripts off a page follows the system and the switch is hidden. A hand-written page loads it in its `<head>` and
copies the header's `<fieldset class="theme">` (`tools/site.py`'s `shell` has both). Everything the pages load is in
this folder.

The landing page also loads `motion.js`: the hero's words arriving, sections rising into view, the feature
screenshots in one sticky frame that crossfades as you read (a window 62rem or wider), the numbers counting up and
the privacy heading resolving. It adds `motion` to `<html>`, and `style.css` hides or moves nothing without that
class, so the page reads the same with scripts off, with the system's reduced motion (the class is never set) or
after the footer's **Pause motion** (kept in `localStorage`). The sticky frame's copies are `aria-hidden`; each
feature keeps its own picture and alt text, visually hidden. The hero window comes upright through CSS scroll
timelines where the browser has them and stays flat elsewhere.

`guide/*.html` and `whats-new.html` are made by `tools/site.py` (`mise run site`, Python's standard library only)
from `docs/guide/*.md` and `CHANGELOG.md`. The guide's pages are committed (edit the Markdown, run it, commit both;
`mise run check` fails when they are stale); `whats-new.html` isn't, since release-please changes the changelog, and
the `pages` workflow makes it before it uploads. The rest is written by hand.

What's new shows each version's summary for people from `docs/whats-new.md` (a `## <version>` heading and a few
lines), then the changelog's list folded under **Every change**, without the internal lines (scopes such as `core`,
`ci` or `release`, file names, milestone tags) and near-repeats. Write the summary on the release pull request,
before it merges: `--check` fails while the newest release in `CHANGELOG.md` has none.

A guide page lists every page beside its text (folded under **All guide pages** on a narrow screen), grouped and
ordered as `docs/guide/index.md` lists them, with Previous and Next in that order; a page missing from the index
fails the build. A page's first line may name a screenshot, `<!-- shot: viewer | alt text -->`, shown after its first
paragraph from `img/<name>-{light,dark}[@2x].webp`; a name with no files fails the build.

Published by the `pages` workflow (started by hand).

## Preview

From the repository root:

```sh
python3 -m http.server -d site
```

Then open http://localhost:8000.

## Deploy

- **GitHub Pages:** in the repository's Settings > Pages, set Source to "GitHub Actions", then run the `pages`
  workflow from the Actions tab (`.github/workflows/pages.yml`). It only runs when started by hand.
- **Cloudflare Pages:** connect the repository, leave the build command empty, and set the output directory to
  `site`.

## The site's address

Link previews and search engines need absolute URLs, so `canonical`, `og:url`, `og:image` and `twitter:image` in
the `<head>` of `index.html`, `privacy.html` and `faq.html` use the base `https://mezzotint.goranninkovic.com/`.
Those head tags are the only place it appears (static HTML has no variables). To move the site, replace the base in
all three files at once:

```sh
sed -i 's#https://mezzotint.goranninkovic.com/#https://example.org/#g' site/*.html
```

## Files

- `icon.svg`: the logo and favicon. Every page points at this one file, so a new icon is a file replacement.
- `og.png`: the 1280x640 social preview, made from `og.html`. To remake it, serve the folder as above and run
  `google-chrome --headless --hide-scrollbars --window-size=1280,640 --screenshot=site/og.png http://localhost:8000/og.html`.
  GitHub's own social preview is separate: the owner uploads `og.png` in Settings > General > Social preview.

## Screenshots

`tools/shots.sh` (`mise run shots`; on a Mac `tools/smoke/linux.sh shots`, in a Linux container) takes them from the demo library (public-domain artworks, see
`docs/screenshots/CREDITS.md`) and writes these files, keeping the names.

| Screen | Files | Used for |
|---|---|---|
| Galleries grid | `img/galleries-{light,dark}.webp`, `img/galleries-{light,dark}@2x.webp` | hero (cropped at the bottom with a fade); guide: getting-started |
| Home | `img/home-{light,dark}[@2x].webp` | Browse; guide: home |
| Viewer | `img/viewer-{light,dark}[@2x].webp` | View and play slideshows; guide: viewer |
| Downloads | `img/downloads-{light,dark}[@2x].webp` | Download and watch; guide: downloading |
| Find galleries | `img/find-{light,dark}[@2x].webp` | Find a page's galleries; guide: find-galleries |
| Trash | `img/trash-{light,dark}[@2x].webp` | Tidy up; guide: trash-and-undo |
| Galleries filtered | `img/filter-{light,dark}[@2x].webp` | Organise and find again; guide: searching |
| Library overview | `img/overview-{light,dark}[@2x].webp` | See where your library came from; guide: library-overview |
| Collages | `img/collages-{light,dark}[@2x].webp` | Make collages; guide: collages |
| Settings › Security | `img/security-{light,dark}[@2x].webp` | Keep it private |
| A gallery's pictures, Slideshow, Settings | `img/gallery-…`, `img/slideshow-…`, `img/settings-…` | made, not on the landing page now |

- Size: the 1x file is 1280x875 and the `@2x` file 2560x1750 (the window at 1280x875, shot at scale 2). Another
  aspect ratio works too: then update the `width`/`height` attributes on that `<img>`.
- WebP, about quality 82 (`magick in.png -quality 82 -define webp:method=6 out.webp`), each under about 250 KB
  (`tools/shots.sh` lowers the quality of a busy shot until it fits).
- `-light` is the app in the Light theme and `-dark` in Dark; visitors get the one matching their system. The
  viewer and slideshow are always dark, so their two files may be the same picture.
- Use the same demo library in every shot, real pictures rather than test patterns, and no titles that identify
  anyone.
