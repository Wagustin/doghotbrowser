// The only link with doghot is the native host's stdin and stdout. No operation
// here sends a tab anywhere but about:blank: a navigation an extension asks for
// does not look like one a person typed, so doghot types every address.
const HOST = 'io.doghot.browser';
const BLANK = 'about:blank';
let port;

/** Which tab opened each tab. */
const openers = new Map();
/** What each tab being navigated did since doghot last made it blank. */
const watched = new Map();

const pause = (ms) => new Promise((done) => setTimeout(done, ms));

function note(kind, details) {
  const watch = watched.get(details.tabId);
  if (!watch || details.frameId !== 0 || details.documentLifecycle === 'prerender') return;
  watch.events.push({ kind, url: details.url, document: details.documentId, error: details.error });
  watch.wake?.();
}

/** Waits until `seen` answers something, or `ms` pass. */
async function until(watch, ms, seen) {
  const end = Date.now() + ms;
  for (;;) {
    const found = seen(watch.events);
    if (found !== undefined) return found;
    const left = end - Date.now();
    if (left <= 0) return undefined;
    await new Promise((done) => {
      watch.wake = done;
      setTimeout(done, left);
    });
  }
}

async function tabs() {
  const all = await chrome.tabs.query({});
  const windows = new Map((await chrome.windows.getAll()).map((w) => [w.id, w]));
  return all.map((tab) => ({
    id: String(tab.id),
    url: tab.url || tab.pendingUrl || '',
    title: tab.title || '',
    opener: String(openers.get(tab.id) ?? tab.openerTabId ?? ''),
    window: tab.windowId,
    popup: windows.get(tab.windowId)?.type === 'popup',
    active: tab.active,
    focused: windows.get(tab.windowId)?.focused === true,
  }));
}

/** Checks the address before anything is touched and answers what to type. */
async function arm(m) {
  const address = new URL(m.url);
  if (address.protocol !== 'http:' && address.protocol !== 'https:') {
    throw new Error(`only http and https addresses can be opened, not ${address.protocol}`);
  }
  watched.set(Number(m.tab), { href: address.href, events: [] });
  return address.href;
}

const disarm = async (m) => { watched.delete(Number(m.tab)); };

/** Leaves the tab on a page that has nothing to click and takes no keys. */
async function blank(m) {
  const id = Number(m.tab);
  const before = watched.get(id);
  const watch = { events: [] };
  watched.set(id, watch);
  try {
    await chrome.tabs.update(id, { url: BLANK });
    const done = await until(watch, 5000, (events) =>
      events.some((e) => e.kind === 'completed' && e.url === BLANK) || undefined);
    if (!done) throw new Error('the page does not let go; it may be asking whether to leave');
  } finally {
    if (before) {
      before.events = [];
      watched.set(id, before);
    } else {
      watched.delete(id);
    }
  }
}

/** The last look before Enter: still in front, still blank, nobody else moved it. */
async function check(m) {
  const id = Number(m.tab);
  const tab = await chrome.tabs.get(id);
  const window = await chrome.windows.get(tab.windowId);
  if (!tab.active || !window.focused) throw new Error('the tab is no longer in front');
  if (tab.url !== BLANK || watched.get(id)?.events.length !== 0) {
    throw new Error('something else moved the tab');
  }
}

/** What happened after Enter. */
async function landed(m) {
  const id = Number(m.tab);
  const watch = watched.get(id);
  if (!watch) throw new Error('it is not known whether the tab navigated');
  const end = Date.now() + m.limit;
  try {
    const first = await until(watch, Math.min(3000, m.limit), (events) =>
      events.find((e) => e.kind === 'before' || e.kind === 'fragment'));
    if (!first) throw new Error('it is not known whether the tab navigated');
    if (first.url !== watch.href) throw new Error(`another address was opened: ${first.url}`);
    if (m.wait === 'none') return;
    let committed = false;
    const outcome = await until(watch, end - Date.now(), (events) => {
      let document;
      committed = false;
      for (const event of events) {
        if (event.kind === 'committed') {
          committed = true;
          document = event.document;
        } else if (event.kind === 'completed' && committed && event.document === document) {
          return { ok: true };
        } else if (event.kind === 'error' && !committed) {
          return { error: event.error };
        }
      }
      return undefined;
    });
    if (outcome?.error === 'net::ERR_ABORTED') {
      throw new Error('the page did not change; it may be a download, see doghot.downloads()');
    }
    if (outcome?.error) throw new Error(`navigate failed: ${outcome.error} for ${watch.href}`);
    if (!outcome && !committed) {
      throw new Error(`navigate timed out after ${m.limit} ms for ${watch.href}`);
    }
  } finally {
    watched.delete(id);
  }
}

/** A blank tab in a window with an address bar, once it has finished loading. */
async function create() {
  const [window] = await chrome.windows.getAll({ windowTypes: ['normal'] });
  const id = window
    ? (await chrome.tabs.create({ windowId: window.id, url: BLANK })).id
    : (await chrome.windows.create({ url: BLANK })).tabs[0].id;
  // What it still has to say would look like somebody else moving it.
  for (let tries = 0; tries < 50; tries++) {
    if ((await chrome.tabs.get(id)).status === 'complete') break;
    await pause(100);
  }
  return String(id);
}

async function activate(m) {
  const tab = await chrome.tabs.update(Number(m.tab), { active: true });
  await chrome.windows.update(tab.windowId, { focused: true });
  return tab.windowId;
}

const focused = async (m) => (await chrome.windows.get(m.window)).focused;

async function close(m) {
  const id = Number(m.tab);
  await chrome.tabs.remove(id);
  for (let tries = 0; tries < 30; tries++) {
    if (!(await chrome.tabs.get(id).catch(() => null))) return;
    await pause(100);
  }
  throw new Error('the tab did not close; it may be asking whether to leave');
}

// Popups go first and the oldest window with tabs last, because Chromium
// opens the last one closed again.
async function quit() {
  const windows = await chrome.windows.getAll();
  windows.sort((a, b) => (b.type === 'popup') - (a.type === 'popup') || b.id - a.id);
  for (const window of windows) {
    await chrome.windows.remove(window.id);
    await pause(150);
  }
}

const ops = { tabs, arm, disarm, blank, check, landed, create, activate, focused, close, quit };

async function handle(from, message) {
  let reply;
  try {
    if (!Object.hasOwn(ops, message.op)) throw new Error(`unknown operation ${message.op}`);
    reply = { ok: (await ops[message.op](message)) ?? null };
  } catch (error) {
    reply = { err: error.message || String(error) };
  }
  // The answer goes to the link that asked, or nowhere.
  if (from === port) from.postMessage({ id: message.id, ...reply });
}

function connect() {
  if (port) return;
  const link = chrome.runtime.connectNative(HOST);
  port = link;
  link.onMessage.addListener((message) => handle(link, message));
  link.onDisconnect.addListener(() => {
    void chrome.runtime.lastError;
    port = undefined;
    setTimeout(connect, 500);
  });
  link.postMessage({ event: 'hello', version: chrome.runtime.getManifest().version });
}

chrome.webNavigation.onBeforeNavigate.addListener((d) => note('before', d));
chrome.webNavigation.onCommitted.addListener((d) => note('committed', d));
chrome.webNavigation.onCompleted.addListener((d) => note('completed', d));
chrome.webNavigation.onErrorOccurred.addListener((d) => note('error', d));
chrome.webNavigation.onReferenceFragmentUpdated.addListener((d) => note('fragment', d));
chrome.webNavigation.onCreatedNavigationTarget.addListener((d) => openers.set(d.tabId, d.sourceTabId));
chrome.tabs.onRemoved.addListener((id) => {
  openers.delete(id);
  watched.delete(id);
});

// Each of these also starts the service worker again after Chromium stops it.
chrome.runtime.onStartup.addListener(connect);
chrome.runtime.onInstalled.addListener(connect);
chrome.tabs.onUpdated.addListener(connect);
connect();
