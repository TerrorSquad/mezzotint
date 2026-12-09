# Downloading galleries


Open **Downloads**, paste a gallery address and choose **Download**. Several at once, any text with addresses in
it, or a text file opened with **Open a list of addresses…**, are listed above the box to pick from first. Each address becomes
a job with progress and Stop, Resume, Retry and Remove; jobs survive a restart and pick up where they left off.

- **Full size only.** A thumbnail is never saved in place of a picture: one that only has a thumbnail waits and is
  tried again in the night window.
- **Polite.** Requests go one page at a time per site, with jittered gaps, robots.txt and its Crawl-delay,
  Retry-After, and a User-Agent that names Mezzotint. Private-network addresses are refused unless
  `MEZZOTINT_ALLOW_PRIVATE_NETWORK=1`.
- **Your settings.** `settings.json` is honoured as it is: `pageDelayMs`, `imageDelayMs`, per-site pace in `sites`,
  `galleriesAtOnce`, `minFreeMB`, the ask-first sizes, `maxVideoMB`, `autoRetry` (the night window), `convertTo:
  "webp"`, `stripExif`, `skipSimilar` (near-copies skipped, or the smaller one set aside) and `autoSlowDown`. Per-site
  selectors and paging come from `profiles.json`. Mezzotint reads these files and never writes them.
- **Gallery software and your own sites.** Mezzotint knows the software many gallery sites run (WordPress,
  Lychee, Piwigo) and reads its public API or pages; **Sites** on the Downloads screen lists them, with
  an on/off switch and a Test button. A small TOML file in `<data>/stillroom/sites/` teaches it another site:
  see [docs/sites.md](sites.md). Definitions can't carry passwords or keys, ask only the site's own pages, and
  save only full-size pictures. Use them for content you have the right to save.
- **Speed and hours.** Settings › Downloads caps the download rate (KB/s) and keeps downloads and watched checks
  to the hours you choose. Both only slow downloads down; Find and a Test still run when you ask.
- **Cookies.** A site's saved session in `sessions/`, and a `cookies.txt` (Netscape format) in the folder Mezzotint
  starts from, or the file `MEZZOTINT_COOKIES` names, are sent with that site's requests. `cookies.txt` is read again when
  it changes. Cookies a site sets are kept in `<data>/stillroom/cookies.json` (mode 0600, sealed in an encrypted
  library); cookie values are never shown, logged or written into a job.
- **Encrypted libraries stay encrypted.** Pictures, `gallery.json`, jobs and partial downloads are sealed, and new
  gallery folders get a random name with the title inside `gallery.json`. Site definitions you write in
  `<data>/stillroom/sites/` are plain text (they name sites, not pictures); which site uses which family is kept in
  the sealed `prefs.json`.

## Send to Mezzotint

A bookmark that sends the page you're on to Mezzotint: the gallery it is, every gallery a page of galleries links to,
or a favourites folder or organizer to find its galleries in. To make it:

1. [Install the desktop app](install.md#installing-as-a-desktop-app) once, so the browser knows where `mezzotint://` links go.
2. In **Downloads**, open **Send to Mezzotint**. If your galleries' addresses don't look like `/gallery/{id}`, set
   **Gallery links look like** first. Choose **Copy bookmarklet**.
3. In the browser, add a bookmark (to the bookmarks bar, say), name it "Send to Mezzotint" and paste the copied text
   as its address.

Click it on a page (the browser may ask whether to open Mezzotint). The addresses appear at the top of
**Downloads**, ticked; nothing is requested, let alone downloaded, until you choose **Download** (or **Find its
galleries** for a list page). A second launch of Mezzotint, from the bookmark or the command line, hands its
addresses to the window already open.
