# The browser extension

The Mezzotint extension for Firefox and Chrome sends the page you are on, or a link you right-click, to Mezzotint with
one click. The addresses wait in the arrivals panel on Downloads like any others: nothing downloads until you press
Download there. The extension sees only the page you click it on, and nothing of your cookies or history.

For the extension to reach Mezzotint, Mezzotint registers itself with the browsers on this computer: press **Connect
browsers** on the Desktop page of Settings. `mezzotint --install-desktop` and `mezzotint --install-app` do the same.
**Disconnect browsers** takes that away again. Without it the extension still works, through a `mezzotint://` link the
browser asks you about first.

The extension isn't in the browsers' stores yet.
