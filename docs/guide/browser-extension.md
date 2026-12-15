# The browser extension

The Mezzotint extension for Firefox and Chrome sends the page you are on, or a link you right-click, to Mezzotint with
one click. The addresses wait in the arrivals panel on Downloads like any others: nothing downloads until you press
**Download** there. The extension sees only the page you click it on, and nothing of your cookies or history. It
collects nothing and sends addresses only to Mezzotint on this computer.

## Install it

The extension isn't in the Firefox Add-ons site or the Chrome Web Store yet: it is coming soon. Until then you can load
it unpacked to try it: run `mise run extension` in a copy of the source, then in Firefox open
`about:debugging#/runtime/this-firefox` and load `target/extension/firefox/manifest.json` as a temporary add-on, or in
Chrome open `chrome://extensions`, turn on Developer mode and load `target/extension/chrome`. Once it is in a store, you
install it there like any extension. The `extension/` folder's README says what each permission is for.

## Connect browsers

For the extension to reach Mezzotint, Mezzotint registers itself with the browsers on this computer: press **Connect
browsers** on the Desktop page of Settings. `mezzotint --install-desktop` and `mezzotint --install-app` do the same.
**Disconnect browsers** takes that away again. It writes only for Firefox, Chrome and Chromium, and only when that
browser is already installed on this computer, one small file each under your home folder.

## Three ways to send

- The toolbar button sends what the bookmarklet does (see [Downloading](downloading.md)): the page, when it is a
  gallery or a page of a favourites folder; on a page of galleries, every gallery link on it that looks like the
  default gallery pattern; on any other page, the page itself. It doesn't know the pattern you set under **Gallery
  links look like**; for your own, use the bookmarklet.
- Right-click a link, then "Send link to Mezzotint".
- Right-click a page, then "Send page to Mezzotint".

The button shows how many addresses it sent, for three seconds. At most 1000 go at once.

## Where they land

The addresses wait in the arrivals panel on Downloads, each with a tick, and nothing downloads until you press
**Download** or **Find its galleries** there. If Mezzotint isn't open, the extension opens the link described below, which starts it. If Mezzotint is open
but doesn't answer, the button shows an exclamation mark: close it and try again.

## Without the connection

When the browsers aren't connected, or Mezzotint isn't running, the extension opens the same `mezzotint://` link the
bookmarklet uses, in the tab. The browser asks you before it hands the link to Mezzotint, and Mezzotint starts if it
wasn't running. Browsers installed as a Flatpak or a Snap can't reach the connection and always use that link, as do
Brave, Edge, Vivaldi and Safari. Until the extension is in the Chrome Web Store, Chrome loaded unpacked always uses
that link too.
