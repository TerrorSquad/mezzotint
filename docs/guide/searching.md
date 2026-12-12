<!-- shot: filter | Galleries narrowed by filter chips for shape, type, width and starred only: six covers with their
star ratings, picture counts and sizes. -->

# Finding and searching

**Galleries** shows every gallery as a card; click one to open it. The sort orders them: **Newest**, **Largest**,
**Most pictures** or **Name**. **Surprise me**, in the More menu (the … button), opens a gallery picked for you,
more likely one you haven't looked at yet.

## The search box

Type in **Search galleries** (Ctrl+F) to show only the galleries whose title, tags, sources or note hold those
words. A gallery, **Starred** and a search across the library have the same box. **Show pictures**, in the More
menu on Galleries, shows every picture the search matches.

Write conditions one after another; only what matches all of them shows. A minus turns one around (`-starred`), and
quotes keep words together. For example `site:example.org -starred w>2000 shape:portrait`.

| Field | Write it | Shows |
| --- | --- | --- |
| words | `word`, `"two words"` | Title, tags, sources or note contain it, in any case. |
| site | `site:example.org` | From that site; sub-domains count as the same site. |
| width | `w>2000`, `width<=N` | Pictures that many pixels wide. |
| height | `h<800`, `height>=N` | Pictures that many pixels tall. |
| size | `size>2mb`, `size<500kb` | Size on disk, 1024-based. |
| count | `count>=100` | Galleries with that many pictures. |
| type | `type:png`, `type:jxl`, `type:video` | Pictures of that file type. |
| added | `added>=2026-11-01`, `added:7d`, `added:2w` | Saved on or around that date, or in the last days or weeks. |
| starred | `starred:yes` | Starred galleries; in a gallery or on Starred, the pictures of starred galleries. |
| starred | `starred` | Starred pictures. |
| shape | `shape:portrait`, `landscape`, `square`, `panorama` | Taller, wider, square within 10 %, or at least twice as long one way. |
| tag | `tag:cats`, `tag:"red car"` | Tagged so: a picture or its gallery. |
| note | `note:summer` | A gallery whose note contains it. |
| rating | `rating>=4`, `rating:0` | Rated so (0 is unrated). |
| label | `label:red` | The gallery's colour label. |
| unseen | `unseen` | A gallery never opened, a picture never shown. |
| has | `has:note` | The gallery has a note. |

On Galleries a picture condition means the gallery has such a picture. In a gallery or on Starred a gallery
condition asks about the picture's gallery. While a search has a mistake, the line under the box says what and
where, and the grid keeps what it showed. **Save** keeps the search in the sidebar as a
[smart folder](smart-folders.md).

## The filter bar

**Filter**, beside the search, opens a bar of choices: Shape, Type, Size, Width, Added and Site, then **Starred
only** and **Clear**. A choice writes its condition into the search box, as if typed, so the box always says what
shows. What you type shows on the bar too; a condition it can't show reads Custom. **Clear** takes out every
condition and keeps your words.

## Where I was

Mezzotint remembers the picture a gallery's viewer last showed, and whether you read it as a spread or a strip.
Open the gallery again and its grid scrolls there. **Continue where I was**, in a gallery's right-click menu and the
palette, opens the viewer right there. It is viewing history: never in a backup, dropped by quick-hide's cover and
a lock, and forgotten by **Clear what I've seen**.
