# Send to Mezzotint

A browser extension (Firefox and Chrome, Manifest V3) that sends the page you are on, or a link you right-click, to
[Mezzotint](../README.md) on the same computer. What it sends waits in Mezzotint's arrivals panel on Downloads:
nothing downloads until you press Download there.

## What it does

- **The toolbar button** sends what the bookmarklet would: the page on a gallery or list page, else every same-site
  link that looks like a gallery (the default pattern in `gallery.js`, which is generated from the app's own and kept
  in step by a test; your own pattern from Settings isn't known to it), else the page.
- **Right-click a link**: Send link to Mezzotint. **Right-click a page**: Send page to Mezzotint.
- The button's badge shows how many addresses were sent, for 3 seconds, at most 1000.

The addresses go to Mezzotint through its native-messaging host (the `mezzotint` program itself, registered by
**Connect browsers** in Settings › Desktop, `mezzotint --install-desktop` or `--install-app`). Without it, or when
Mezzotint isn't running, the extension opens the `mezzotint://send?urls=` link in the tab, which the browser asks about
first and which starts Mezzotint.

## Permissions

| Permission | Why |
| --- | --- |
| `activeTab` | read the links of the page you pressed the button on, and only then |
| `scripting` | run the small picking function in that page |
| `contextMenus` | the two right-click entries |
| `nativeMessaging` | talk to the Mezzotint program on this computer |

No host permissions, no `tabs`, no `cookies`: it never sees your cookies, history or other tabs.

## Privacy

It collects nothing and sends addresses only to Mezzotint on this computer. It makes no request of its own, has no
account, no analytics and no remote code (`tests/extension.rs`, `no_remote_code`).

## Try it unpacked

- Firefox: run `mise run extension`, open `about:debugging#/runtime/this-firefox`, **Load Temporary Add-on…** and pick
  `target/extension/firefox/manifest.json`.
- Chrome: run `mise run extension`, open `chrome://extensions`, turn on Developer mode, **Load unpacked** and pick
  `target/extension/chrome`. Chrome gives an unpacked extension an id of its own, which Mezzotint's host manifest
  doesn't list until the store's id is pinned, so it uses the link fallback.

Then press **Connect browsers** in Mezzotint (Firefox's temporary add-on keeps the id in its manifest, so it reaches
the host).

## Publishing

`mise run extension` writes `target/extension/mezzotint-firefox-<version>.zip` and `mezzotint-chrome-<version>.zip`.
Uploading them to Firefox Add-ons and the Chrome Web Store, and pinning the Chrome store's key (`install::CHROME_EXTENSION_ID`
and a `key` in `manifest.chrome.json`), are the owner's steps (the M48 plan's Owner steps).
