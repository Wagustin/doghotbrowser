// Spike: the only link with the outside is the native host's stdin and stdout.
let port;
const ops = {
  nav: async (m, tab) => { await chrome.tabs.update(tab.id, { url: m.url }); },
  ping: (m, tab) => chrome.tabs.sendMessage(tab.id, { op: 'ping' }, { frameId: 0 }),
  allow: (m, tab) => chrome.tabs.sendMessage(tab.id, m),
  tab: async (m, tab) => ({ url: tab.url, title: tab.title, status: tab.status }),
  read: async (m, tab) => (await chrome.scripting.executeScript({ target: { tabId: tab.id }, func: read }))[0].result,
};
function read() {
  const t0 = performance.now(), out = [], els = [];
  const shown = (e) => e.checkVisibility({ visibilityProperty: true, opacityProperty: true });
  const walk = document.createTreeWalker(document.body, NodeFilter.SHOW_ELEMENT | NodeFilter.SHOW_TEXT);
  for (let n = walk.nextNode(); n; n = walk.nextNode()) {
    if (n.nodeType === 3) {
      const s = n.data.trim(), p = n.parentElement;
      if (s && p && !/^(SCRIPT|STYLE|NOSCRIPT)$/.test(p.tagName) && shown(p)) out.push(s);
    } else if (n.matches('a[href],button,input,select,textarea,[role=button],[role=link],[tabindex]')) {
      const r = n.getBoundingClientRect();
      if (r.width && r.height) els.push([n.tagName, (n.ariaLabel || n.textContent || '').trim().slice(0, 80), r.x | 0, r.y | 0, n.href || '']);
    }
  }
  const text = out.join(' ');
  return { ms: Math.round(performance.now() - t0), chars: text.length, els: els.length, end: text.slice(-60), json: JSON.stringify(els).length };
}
async function handle(m) {
  let res;
  try {
    const [tab] = await chrome.tabs.query({ active: true, lastFocusedWindow: true });
    res = { ok: (await ops[m.op](m, tab)) ?? null };
  } catch (e) { res = { err: String(e) }; }
  port?.postMessage({ id: m.id, ...res });
}
function connect() {
  if (port) return;
  port = chrome.runtime.connectNative('io.doghot.spike');
  port.onMessage.addListener(handle);
  port.onDisconnect.addListener(() => { port = null; setTimeout(connect, 500); });
  port.postMessage({ hello: chrome.runtime.id });
}
chrome.runtime.onStartup.addListener(connect);
chrome.runtime.onInstalled.addListener(connect);
chrome.runtime.onMessage.addListener((m) => { connect(); port?.postMessage(m); });
connect();
