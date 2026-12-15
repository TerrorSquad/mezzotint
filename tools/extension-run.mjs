// Runs the browser extension's pure helpers under node (tests/extension.rs).
//   node tools/extension-run.mjs pick <here> '<hrefs JSON>'   the addresses `pick` takes from a fake page, as JSON
//   node tools/extension-run.mjs fallback '<urls JSON>'       the mezzotint:// link for those addresses
//   node tools/extension-run.mjs outcome '<answer JSON or null>' <failed: 0|1>   what `outcome` makes of an answer
//   node tools/extension-run.mjs cap <count>                  how many of that many addresses are kept
import { readFileSync } from 'node:fs'
import vm from 'node:vm'
const [mode, a, b] = process.argv.slice(2)
const dir = new URL('../extension/', import.meta.url)
const loc = mode === 'pick' ? new URL(a) : new URL('https://example.org/')
const hrefs = mode === 'pick' ? JSON.parse(b) : []
const context = {
  location: { href: loc.href, origin: loc.origin, pathname: loc.pathname, search: loc.search },
  document: { querySelectorAll: () => hrefs.map((h) => ({ href: new URL(h, loc).href })) },
  URL, URLSearchParams, Set, RegExp, encodeURIComponent,
}
vm.createContext(context)
for (const f of ['gallery.js', 'background.js']) vm.runInContext(readFileSync(new URL(f, dir), 'utf8'), context, { filename: f })
const m = context.mezzotint
const { GALLERY, LISTS } = vm.runInContext('({GALLERY, LISTS})', context)
let out
if (mode === 'pick') out = m.pick(GALLERY, LISTS)
else if (mode === 'fallback') out = m.fallbackUrl(JSON.parse(a))
else if (mode === 'outcome') out = m.outcome(JSON.parse(a), b === '1')
else out = m.cap(Array.from({ length: Number(a) }, (_, i) => `https://example.org/gallery/${i}`)).length
process.stdout.write(JSON.stringify(out))
