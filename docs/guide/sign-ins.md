# Sign-ins

Some sites show their full galleries only to people signed in. Mezzotint never signs in by itself: it can use the
sign-in you have in your browser, from that site's cookies.

1. Sign in to the site in your browser.
2. Export its cookies as a cookies.txt file with a browser extension (Firefox, Chrome, Edge and Brave have them).
   Export only the sites you want Mezzotint to use.
3. On the Sign-ins page of Settings, press **Import cookies.txt…** and pick the file.

## From a failed download

A download that needs a sign-in, or ran into a bot check, says so on Downloads and carries **Set up sign-in…**.
It opens a card, "Use your sign-in", with the three steps above: sign in in your browser, export its cookies as a
cookies.txt file (Firefox and Chrome both have add-ons that do it; search their add-on store for "cookies.txt"), and
import the file. **Import cookies.txt…** on the card is the same picker as on the Sign-ins page; when the file's
cookies are in, the card closes and says how many came in. **Learn more** opens this page. Esc closes the card.
The card never names the site, so it is the same for a gallery hidden from view.

When the site already has a sign-in here whose time has passed, the row says "Your sign-in may have expired" and
Needs attention counts it: sign in again in your browser and import a new file.

Mezzotint says how many sites and cookies came in. Each site's row shows how many cookies it holds and when the
soonest expires; when one expires, sign in again and import a new file. **Forget**, asked twice, forgets a site's
cookies (your browser keeps its own).

The **Expired cookies** row counts the cookies whose time has passed, across every site. **Forget all expired**
asks in the row, then forgets them all, and a site left with none leaves the list. There is no undo. A cookie
that lasts until the browser closes never counts as expired.

Mezzotint keeps only the cookies, in the library (sealed when it is encrypted). Each goes only to its own site. A
cookie is never shown, logged or given to a plugin. The file you picked is read once and never kept.

Signed in, a site sees Mezzotint's downloads as your account's: keep to its rules.
