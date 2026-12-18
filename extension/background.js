// Signals are delivered through the registered native-messaging host.
const dirty = new Set();
const downloads = new Map();
let nativePort;

function port() {
  if (!nativePort) {
    nativePort = chrome.runtime.connectNative("com.doghot.rest");
    nativePort.onDisconnect.addListener(() => { nativePort = undefined; });
  }
  return nativePort;
}

chrome.runtime.onMessage.addListener((message, _sender, respond) => {
  if (message.type === "discard" && Number.isInteger(message.tab_id)) {
    chrome.tabs.discard(message.tab_id).then(tab => respond({ discarded: !!tab }))
      .catch(error => respond({ discarded: false, error: String(error) }));
    return true;
  }
});

async function send(type, tabId, details = {}) {
  try {
    port().postMessage({ type, tab_id: tabId, ...details });
  } catch (_) { /* native host may not be installed yet */ }
}

async function publish(tabId) {
  try {
    const tab = await chrome.tabs.get(tabId);
    await send("tab", tabId, {
      pinned: tab.pinned, audible: tab.audible, dirty_form: dirty.has(tabId),
      downloading: [...downloads.values()].includes(tabId)
    });
  } catch (_) { /* tab closed */ }
}

chrome.tabs.onUpdated.addListener((id, change) => {
  if (change.status === "loading") dirty.delete(id);
  publish(id);
});
chrome.tabs.onRemoved.addListener(id => dirty.delete(id));
chrome.tabs.onActivated.addListener(({ tabId }) => publish(tabId));
chrome.runtime.onMessage.addListener((message, sender) => {
  if (message.type === "dirty" && sender.tab) {
    dirty.add(sender.tab.id);
    publish(sender.tab.id);
  }
});
chrome.downloads.onCreated.addListener(item => {
  if (item.tabId >= 0) { downloads.set(item.id, item.tabId); publish(item.tabId); }
});
chrome.downloads.onChanged.addListener(({ id, state }) => {
  if (state?.current === "complete" || state?.current === "interrupted") {
    const tabId = downloads.get(id);
    downloads.delete(id);
    if (tabId !== undefined) publish(tabId);
  }
});
