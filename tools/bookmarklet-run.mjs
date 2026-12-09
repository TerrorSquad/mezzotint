// Runs a bookmarklet against a fake page and prints the address it sends the browser to (bookmarklet.rs's tests).
//   node tools/bookmarklet-run.mjs <code> <here> '<hrefs JSON>'
const [code, here, hrefsJson] = process.argv.slice(2)
const hrefs = JSON.parse(hrefsJson)
const loc = new URL(here)
const location = { href: loc.href, origin: loc.origin, pathname: loc.pathname, search: loc.search }
const document = { querySelectorAll: () => hrefs.map((h) => ({ href: new URL(h, here).href })) }
new Function('location', 'document', decodeURIComponent(code.slice('javascript:'.length)))(location, document)
process.stdout.write(location.href)
