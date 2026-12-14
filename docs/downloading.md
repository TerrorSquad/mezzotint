# Downloading galleries


Open **Downloads**, paste a gallery address and choose **Download**. Several at once, any text with addresses in
it, or a text file opened with **Open a list of addresses…**, are listed above the box to pick from first. Each address becomes
a job with progress and Stop, Resume, Retry and Remove; jobs survive a restart and pick up where they left off.

- **Full size only.** A thumbnail is never saved in place of a picture: one that only has a thumbnail waits and is
  tried again in the night window.
- **Polite.** Requests go one page at a time per site, with jittered gaps, robots.txt and its Crawl-delay,
  Retry-After, and a User-Agent that names Mezzotint. Private-network addresses are refused unless
  `MEZZOTINT_ALLOW_PRIVATE_NETWORK=1`.
- **Gallery software and your own sites.** Mezzotint knows the software many gallery sites run (WordPress,
  Lychee, Piwigo) and reads its public API or pages; **Sites** on the Downloads screen lists them, with
  an on/off switch and a Test button. A small TOML file in `<data>/mezzotint/sites/` teaches it another site:
  see [docs/sites.md](sites.md). Definitions can't carry passwords or keys, ask only the site's own pages, and
  save only full-size pictures. Use them for content you have the right to save.
- **Settings › Downloads.** The download rate (KB/s) and the hours downloads and watched checks keep to; galleries at
  once and from one site at once; the smallest picture worth keeping; convert to WebP and remove camera and location
  data; skip similar pictures; ask first for big downloads; the largest video; free space to keep; retrying failed
  downloads at night; and title words to skip or require for found galleries. Pace settings only slow Mezzotint
  down: none goes under a site's own pace, robots.txt or Retry-After.
- **Sign-ins.** Settings › Sign-ins imports a cookies.txt your browser exports and files each cookie under its own
  site; **Forget** removes a site's. The cookies live in `<data>/mezzotint/cookies.json` (mode 0600, sealed in an
  encrypted library), go only to their own site, and their values are never shown, logged or written into a job.
- **When something goes wrong.** A **Needs attention** strip on Downloads counts what needs you (a sign-in, a bot
  check, a site asking to slow down, a download that found no pictures, a gallery gone from the site, failed
  pictures, a full disk) with a **Show** for each cause, and each failed row names its cause with the one button that
  deals with it; **Retry all** tries every failed download again, leaving the ones a site's check holds. **Log**
  shows each download's requests and answers step by step (a row's **Show log** for one), and **Copy for a bug
  report** copies them with every address replaced.
- **History.** Every address you downloaded, found galleries in or watched, with what came of it, kept after its
  gallery is gone and sealed in an encrypted library; **Download again** or **Find again** from its row, **Clear
  history…** to forget it.
- **Encrypted libraries stay encrypted.** Pictures, `gallery.json`, jobs and partial downloads are sealed, and new
  gallery folders get a random name with the title inside `gallery.json`. Site definitions you write in
  `<data>/mezzotint/sites/` are plain text (they name sites, not pictures); which site uses which family is kept in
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
