<!-- shot: downloads | The Downloads screen: the address box with its Download button, recent jobs with Resume, Open,
Watch and Show log, and two watched pages below, each with how often it is checked. -->

# Downloading

Go to **Downloads**, paste a gallery address in the box and press **Download**. Ctrl+L puts the cursor in the box.
Download only what you have the right to save.

Pasting several addresses, or text with addresses in it, lists them above the box to pick from: those Mezzotint
recognises as galleries come ticked. Untick what you don't want and press **Download**. **Open a list of
addresses…**, under **Options** below the box, does the same with a text file (up to 1 MB, 1000 addresses).

## Your downloads

Each download gets a row under **Recent** with its progress and buttons to stop, resume, retry or remove it; a
finished one's **Open** shows its gallery. The pills list **All**, **Active**, **Failed** or **Done**, and **Clear
finished** takes the done and failed ones off the list (their galleries stay). Downloads carry on after a restart.

A new download doesn't wait for the whole gallery to be read: its pictures start arriving from the first page while
the later ones are read, so the total may grow as it goes.

When pictures don't arrive, the row says why in plain words ("3 not found on the site", "kept out by the site's
robots.txt", "too small"). **Details** lists each with its reason, and **Retry** tries them again. A strip above
the list says what needs you, one line per cause (below), plus a full disk or a big download waiting for your yes,
and the sidebar's Downloads row counts them. Each cause's **Show** lists only its downloads; **Retry all** tries
every failed download again, except those waiting on a sign-in or bot check. How Mezzotint reads each site, and how
each site's downloads went, is on [Sites](sites.md).

## When a download fails

A download that fails says why in plain words, with the one button that helps:

- "Needs a sign-in": the site sent Mezzotint to its sign-in page, or refused it. **Set up sign-in…** opens a card
  that walks you through bringing your browser's sign-in to Mezzotint (see [Sign-ins](sign-ins.md)).
- "The site showed a bot check": a captcha or a check page. **Set up sign-in…** too: a browser's cookies get past
  most checks.
- "The site asked us to slow down": **Retry** tries again; when it is already set to try again at night, the row
  says "Tries again tonight" and offers nothing.
- "Found no pictures: the site may have changed": the page showed none, or a site plugin failed reading it. **Test
  on Sites** opens [Sites](sites.md) with the address in its Test box; nothing is asked of the site until you press
  **Test**.
- "Gone from the site": the gallery isn't there any more. **Remove** takes it off the list.
- "The site's robots.txt asks programs to stay out": Mezzotint keeps to it, so there is nothing to press.
- A full disk, a missing library folder or anything else keeps its own words and **Retry**.

A row that reads Hidden gallery says its cause too, but never the address, and offers no **Test on Sites**.

### Report this site…

When a site that worked stops working ("Found no pictures", or a failure in its own words), the row also offers
**Report this site…**. It shows what a new issue on Mezzotint's GitHub would be filled in with: the version, what
the download said, and what Mezzotint did, from its log, with every address and the site's name replaced by
placeholders (site-1, p1). On a long log the earliest steps are left out so it fits. **Open on GitHub** opens that
issue in your browser; nothing is sent until you submit it there, and you can change anything first. If you know
which gallery software the site runs (WordPress, Piwigo, Lychee…), add its name: Mezzotint reads sites by their
software, so that's what gets fixed. A row that reads Hidden gallery never offers it, and the preview closes when
the window is covered or locked.

## Addresses

Right-click a row that shows a web address to open it or copy it: **Open in browser** opens the page in your
browser, **Copy address** puts the address on the clipboard as text. It works on your downloads, the addresses
waiting above the box, **Watching**, **Read before**, the panel finding a folder's galleries, **History**, the
log's lines and a picture's **Source** in the viewer's details. A plain click opens nothing. Only web addresses
(http and https) open, one per click, and nothing opens or copies under the cover or while Mezzotint is locked. A
row that reads Hidden gallery offers neither.

Copied addresses can also be pasted on Galleries or a gallery with Ctrl+V (**Paste**): they wait in the same panel
above the box for **Download**, as if you had pasted them there.

## Full size only

Mezzotint downloads every picture at full size, never a thumbnail in its place: a picture whose full size isn't
there yet waits and is tried again at night.

## The pace

Mezzotint asks each site politely, so the site doesn't slow you down or block you: one page at a time per site, a
few pictures at once at most, with a pause between requests. It follows robots.txt and its crawl delay, and when a
site says "too many requests" it waits as long as asked. What didn't finish is tried again at night, between 01:00
and 06:00, once an hour, up to ten times. All of this can be slowed further in
[Download settings](download-settings.md), never made faster.

## Send to Mezzotint

On Downloads, press **Browser button…**, then **Copy bookmarklet**, and paste it as a bookmark's address. On a
gallery the bookmark sends that gallery; on a page of galleries, every gallery link that looks like **Gallery links
look like**; on a favourites folder, the folder. What arrives waits on Downloads with a tick beside each address:
nothing downloads until you press **Download**. The [browser extension](browser-extension.md) does the same from a
toolbar button and the right-click menu.

## Pictures you deleted before

Mezzotint remembers every picture it saved, so one you deleted isn't downloaded again. To fetch them anyway, open
**Options** under the box and tick **Fetch pictures I deleted before**: it counts for that one download.

## Repair

**Repair**, in a gallery's right-click menu, downloads what the gallery is missing from the pages it came from:
pictures that failed or waited, and pictures lost on disk. A picture you moved to the Trash stays away.

## Pause everything

**Pause everything**, the switch at the foot of the sidebar (also in the Downloads menu, the tray and the palette),
holds every download, Find read and watched check, and is remembered after a restart. Pictures under way finish;
nothing new starts. While it is on, the sidebar, the tray and Downloads say **Everything paused**, and waiting
downloads say Paused. **Resume** lets them go: on Downloads it is on the banner (the sidebar's switch stays, on),
elsewhere at the foot of the sidebar.
