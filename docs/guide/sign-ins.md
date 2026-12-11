# Sign-ins

Some sites show their full galleries only to people signed in. Mezzotint never signs in by itself: it can use the
sign-in you have in your browser, from that site's cookies.

1. Sign in to the site in your browser.
2. Export its cookies as a cookies.txt file with a browser extension (Firefox, Chrome, Edge and Brave have them).
   Export only the sites you want Mezzotint to use.
3. On the Sign-ins page of Settings, press **Import cookies.txt…** and pick the file.

Mezzotint says how many sites and cookies came in. Each site's row shows how many cookies it holds and when the
soonest expires; when one expires, sign in again and import a new file. **Forget**, asked twice, forgets a site's
cookies (your browser keeps its own).

The **Expired cookies** row counts the cookies whose time has passed, across every site. **Forget all expired**
asks in the row, then forgets them all, and a site left with none leaves the list. There is no undo. A cookie
that lasts until the browser closes never counts as expired.

Mezzotint keeps only the cookies, in the library (sealed when it is encrypted). Each goes only to its own site. A
cookie is never shown, logged or given to a plugin. The file you picked is read once and never kept.

Signed in, a site sees Mezzotint's downloads as your account's: keep to its rules.
