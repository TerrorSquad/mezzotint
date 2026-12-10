# The Mezzotint website

Plain HTML, one stylesheet (`style.css`), no scripts. Everything the pages load is in this folder.

`guide/*.html` and `whats-new.html` are made by `tools/site.py` (`mise run site`, Python's standard library only)
from `docs/guide/*.md` and `CHANGELOG.md`. The guide's pages are committed (edit the Markdown, run it, commit both;
`mise run check` fails when they are stale); `whats-new.html` isn't, since release-please changes the changelog, and
the `pages` workflow makes it before it uploads. The rest is written by hand.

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
the `<head>` of `index.html`, `privacy.html` and `faq.html` use the base `https://terrorsquad.github.io/mezzotint/`.
Those head tags are the only place it appears (static HTML has no variables). To move the site, replace the base in
all three files at once:

```sh
sed -i 's#https://terrorsquad.github.io/mezzotint/#https://example.org/#g' site/*.html
```

## Files

- `icon.svg`: the logo and favicon. Every page points at this one file, so a new icon is a file replacement.
- `og.png`: the 1280x640 social preview, made from `og.html`. To remake it, serve the folder as above and run
  `google-chrome --headless --hide-scrollbars --window-size=1280,640 --screenshot=site/og.png http://localhost:8000/og.html`.
  GitHub's own social preview is separate: the owner uploads `og.png` in Settings > General > Social preview.

## Screenshots

`tools/shots.sh` (`mise run shots`) takes them from the demo library (public-domain artworks, see
`docs/screenshots/CREDITS.md`) and writes these files, keeping the names.

| Screen | Files | Used for |
|---|---|---|
| Galleries grid | `img/galleries-{light,dark}.webp`, `img/galleries-{light,dark}@2x.webp` | hero (cropped at the bottom with a fade) |
| Viewer | `img/viewer-{light,dark}[@2x].webp` | feature card |
| A gallery's pictures | `img/gallery-{light,dark}[@2x].webp` | feature card |
| Slideshow | `img/slideshow-{light,dark}[@2x].webp` | feature card |
| Settings | `img/settings-{light,dark}[@2x].webp` | feature card |

- Size: the 1x file is 1280x875 and the `@2x` file 2560x1750 (the window at 1280x875, shot at scale 2). Another
  aspect ratio works too: then update the `width`/`height` attributes on that `<img>`.
- WebP, about quality 82 (`magick in.png -quality 82 -define webp:method=6 out.webp`), each under about 250 KB
  (`tools/shots.sh` lowers the quality of a busy shot until it fits).
- `-light` is the app in the Light theme and `-dark` in Dark; visitors get the one matching their system. The
  viewer and slideshow are always dark, so their two files may be the same picture.
- Use the same demo library in every shot, real pictures rather than test patterns, and no titles that identify
  anyone. Downloads, Watching and Find shots are in `docs/screenshots/`, not on the site yet.
