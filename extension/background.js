// The only link with doghot is the native host's stdin and stdout.
const HOST = 'io.doghot.browser';
let port;

async function tabs() {
  const all = await chrome.tabs.query({});
  const last = await chrome.windows.getLastFocused().catch(() => null);
  return all.map((tab) => ({
    id: String(tab.id),
    url: tab.url || tab.pendingUrl || '',
    title: tab.title || '',
    opener: tab.openerTabId === undefined ? null : String(tab.openerTabId),
    active: tab.active,
    focused: tab.windowId === last?.id,
  }));
}

// Popups go first and the oldest window with tabs last, because Chromium
// opens the last one closed again.
async function quit() {
  const windows = await chrome.windows.getAll();
  windows.sort((a, b) => (b.type === 'popup') - (a.type === 'popup') || b.id - a.id);
  for (const window of windows) {
    await chrome.windows.remove(window.id);
    await new Promise((done) => setTimeout(done, 150));
  }
}

const ops = { ping: async () => null, tabs, quit };

async function handle(from, message) {
  let reply;
  try {
    if (!Object.hasOwn(ops, message.op)) throw new Error(`unknown operation ${message.op}`);
    reply = { ok: (await ops[message.op](message)) ?? null };
  } catch (error) {
    reply = { err: String(error) };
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

// Each of these also starts the service worker again after Chromium stops it.
chrome.runtime.onStartup.addListener(connect);
chrome.runtime.onInstalled.addListener(connect);
chrome.tabs.onUpdated.addListener(connect);
connect();
