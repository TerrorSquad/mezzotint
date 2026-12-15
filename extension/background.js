// Send to Mezzotint. It makes no request of its own and loads no remote code: the addresses go to Mezzotint on this
// computer through the browser's native-messaging host, or through a mezzotint:// link the browser asks about first.
// Chrome runs this as a service worker and loads gallery.js here; Firefox lists both files in its manifest.
if (typeof importScripts === "function") importScripts("gallery.js");

const HOST = "io.github.terrorsquad.mezzotint";
const TARGET = "mezzotint://send?urls=";
const MAX_URLS = 1000;
const BADGE_MS = 3000;
const NO_ANSWER = "Mezzotint didn't answer; close it and try again.";

// Runs inside the page (executeScript serialises it), so it names nothing outside itself. The bookmarklet's logic: the
// page on a gallery or list page, else every same-site link matching the gallery pattern, in page order, else the page.
function pick(gallery, lists) {
  const re = new RegExp(gallery);
  const at = (u) => u.pathname + u.search;
  const origin = location.origin;
  const query = new URLSearchParams(location.search);
  let found = [];
  const here =
    re.test(at(location)) ||
    lists.some(([p, needs]) => new RegExp(p, "i").test(location.pathname) && needs.every((k) => query.get(k)));
  if (!here) {
    found = [
      ...new Set(
        [...document.querySelectorAll("a[href]")]
          .map((a) => {
            try {
              const u = new URL(a.href);
              return u.origin === origin && re.test(at(u)) ? u.origin + at(u) : "";
            } catch (e) {
              return "";
            }
          })
          .filter(Boolean),
      ),
    ];
  }
  return found.length ? found : [location.href];
}

function cap(urls) {
  return urls.slice(0, MAX_URLS);
}

// What the bookmarklet opens: the browser asks before it hands the link to Mezzotint.
function fallbackUrl(urls) {
  return TARGET + encodeURIComponent(urls.join(" "));
}

// What the host's answer (or a missing one) means: a badge (the count, or "!" with its title), the fallback link, or
// nothing (it sent no address: a page with nothing usable).
function outcome(answer, failed) {
  if (failed || !answer) return { kind: "fallback" };
  if (answer.ok) return answer.sent > 0 ? { kind: "badge", text: String(answer.sent) } : { kind: "none" };
  if (answer.why === "no-answer") return { kind: "badge", text: "!", title: NO_ANSWER };
  return { kind: "fallback" };
}

function badge(tabId, text, title) {
  chrome.action.setBadgeText({ text, tabId });
  if (title) chrome.action.setTitle({ title, tabId });
  setTimeout(() => {
    chrome.action.setBadgeText({ text: "", tabId });
    if (title) chrome.action.setTitle({ title: "Send to Mezzotint", tabId });
  }, BADGE_MS);
}

function send(tabId, addresses) {
  const urls = cap(addresses);
  if (!urls.length) return;
  chrome.runtime.sendNativeMessage(HOST, { urls }, (answer) => {
    const failed = Boolean(chrome.runtime.lastError);
    const result = outcome(answer, failed);
    if (result.kind === "badge") badge(tabId, result.text, result.title);
    else if (result.kind === "fallback") chrome.tabs.update(tabId, { url: fallbackUrl(urls) });
  });
}

async function sendPick(tab) {
  let urls = [tab.url];
  try {
    const results = await chrome.scripting.executeScript({
      target: { tabId: tab.id },
      func: pick,
      args: [GALLERY, LISTS],
    });
    if (results && results[0] && Array.isArray(results[0].result)) urls = results[0].result;
  } catch (e) {
    // a page the browser keeps scripts out of: send its own address
  }
  send(tab.id, urls);
}

if (typeof chrome !== "undefined" && chrome.runtime) {
  chrome.runtime.onInstalled.addListener(() => {
    chrome.contextMenus.create({ id: "send-link", title: "Send link to Mezzotint", contexts: ["link"] });
    chrome.contextMenus.create({ id: "send-page", title: "Send page to Mezzotint", contexts: ["page"] });
  });
  chrome.action.onClicked.addListener((tab) => sendPick(tab));
  chrome.contextMenus.onClicked.addListener((info, tab) => {
    if (!tab) return;
    if (info.menuItemId === "send-link" && info.linkUrl) send(tab.id, [info.linkUrl]);
    else if (info.menuItemId === "send-page") send(tab.id, [info.pageUrl || tab.url]);
  });
}

globalThis.mezzotint = { HOST, TARGET, MAX_URLS, pick, cap, fallbackUrl, outcome };
