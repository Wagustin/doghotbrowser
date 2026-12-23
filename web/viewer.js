import RFB from "/vendor/novnc/core/rfb.js";
import { attachKeyboardBridge, detectOS, keysymForPrintable, osLabel, releaseShortcutLabel } from "/keyboard.js";

const statusEl = document.querySelector("#status");
const connectionEl = document.querySelector("#connection");
const tokenInput = document.querySelector("#token");
const authBox = document.querySelector("#auth-box");
const desktop = document.querySelector("#desktop");
const osSelect = document.querySelector("#os-mode");
const modePill = document.querySelector("#mode-pill");
const osBadge = document.querySelector("#os-badge");
const releaseHint = document.querySelector("#release-hint");
const releaseBtn = document.querySelector("#release");
const hudReleaseBtn = document.querySelector("#hud-release");

tokenInput.value = sessionStorage.getItem("human-token") || "";
const savedOS = sessionStorage.getItem("os-mode") || "auto";
osSelect.value = savedOS;

const copyRemote = document.querySelector("#copy-remote");
let remoteClip = "";
copyRemote.addEventListener("click", () => {
  navigator.clipboard?.writeText?.(remoteClip).catch(() => {});
});

let rfb = null;
let controlled = false;
let softMode = false;
let connecting = false;

function currentOS() {
  return osSelect.value === "auto" ? detectOS() : osSelect.value;
}

function updateOSBadges() {
  const os = currentOS();
  const autoTag = osSelect.value === "auto" ? " (auto)" : "";
  osBadge.textContent = `Keyboard: ${osLabel(os)}${autoTag}`;
  releaseHint.textContent = `Release keyboard: ${releaseShortcutLabel(os)}`;
}

function setDesktopAttr(viewOnly) {
  const url = new URL(desktop.getAttribute("src") || "/vendor/novnc/vnc.html?autoconnect=false&path=vnc", location.origin);
  url.searchParams.set("autoconnect", "true");
  url.searchParams.set("view_only", viewOnly ? "true" : "false");
  url.searchParams.set("resize", "scale");
  desktop.setAttribute("src", url.toString());
}

function setControlUI(active, label) {
  controlled = active;
  desktop.dataset.controlled = active ? "true" : "false";
  modePill.dataset.controlled = active ? "true" : "false";
  modePill.textContent = active ? "Human in control" : "Viewer mode";
  releaseBtn.hidden = !active;
  hudReleaseBtn.hidden = !active;
  if (label) statusEl.textContent = label;
  if (rfb) {
    rfb.viewOnly = !active;
    // On phones the hidden input keeps focus, or the keyboard would close.
    if (active && !softMode) rfb.focus();
    else if (!active) rfb.blur();
  }
}

function authHeaders() {
  const token = tokenInput.value.trim();
  if (token) {
    sessionStorage.setItem("human-token", token);
    return { Authorization: `Bearer ${token}` };
  }
  return {};
}

function mountRFB(viewOnly) {
  if (rfb) {
    rfb.viewOnly = viewOnly;
    return;
  }
  connecting = true;
  const proto = location.protocol === "https:" ? "wss:" : "ws:";
  const instance = new RFB(desktop, `${proto}//${location.host}/vnc`);
  instance.scaleViewport = true;
  instance.resizeSession = false;
  instance.showDotCursor = true;
  instance.focusOnClick = !matchMedia("(pointer: coarse)").matches;
  instance.viewOnly = viewOnly;
  instance.addEventListener("connect", () => {
    connecting = false;
    connectionEl.textContent = "Connected";
    if (!viewOnly) instance.focus();
  });
  instance.addEventListener("disconnect", () => {
    connecting = false;
    rfb = null;
    if (controlled) setControlUI(false, "Disconnected");
    connectionEl.textContent = "Disconnected";
  });
  instance.addEventListener("clipboard", (e) => {
    remoteClip = e.detail?.text || "";
    copyRemote.disabled = !remoteClip;
  });
  rfb = instance;
}

async function connectViewer(endpoint, viewOnly, activeLabel, silent = false) {
  const headers = authHeaders();
  let response;
  try {
    response = await fetch(endpoint, { method: "POST", headers });
  } catch {
    if (!silent) statusEl.textContent = "Network error";
    return false;
  }
  if (response.status === 401) {
    if (authBox) authBox.hidden = false;
    if (!silent) {
      statusEl.textContent = "Wrong token (401)";
      if (!tokenInput.value.trim()) tokenInput.focus();
    }
    return false;
  }
  if (!response.ok) {
    if (!silent) statusEl.textContent = `Could not connect (${response.status})`;
    return false;
  }
  if (authBox && !tokenInput.value.trim()) authBox.hidden = true;
  connectionEl.textContent = "Connected";
  setDesktopAttr(viewOnly);
  setControlUI(!viewOnly, activeLabel);
  if (!rfb && !connecting) mountRFB(viewOnly);
  return true;
}

async function takeControl() {
  await connectViewer("/control", false, "Human in control");
}

async function releaseControl() {
  kb.releaseModifiers();
  const headers = authHeaders();
  try {
    await fetch("/release", { method: "POST", headers });
  } catch {
    // Still drop local control state so keyboard returns to user.
  }
  setDesktopAttr(true);
  setControlUI(false, "Viewer mode (agent active)");
}

const kb = attachKeyboardBridge({
  getRfb: () => rfb,
  isCaptured: () => controlled && !!rfb && document.activeElement?.tagName !== "INPUT",
  getOS: currentOS,
  onRelease: releaseControl,
});

// Phones only show their keyboard for a focused input, so a hidden one relays it.
const softKb = document.querySelector("#softkb");
const SENTINEL = "\u00a0\u00a0";
const SOFT_KEYS = {
  Enter: 0xff0d, Tab: 0xff09, Escape: 0xff1b, Delete: 0xffff, Home: 0xff50, End: 0xff57,
  ArrowLeft: 0xff51, ArrowUp: 0xff52, ArrowRight: 0xff53, ArrowDown: 0xff54,
};
let softLast = SENTINEL;

function resetSoft() {
  softKb.value = SENTINEL;
  softLast = SENTINEL;
  softKb.setSelectionRange(SENTINEL.length, SENTINEL.length);
}

function tapKey(keysym) {
  if (!rfb || !controlled || !keysym) return;
  rfb.sendKey(keysym, "", true);
  rfb.sendKey(keysym, "", false);
}

// Virtual keyboards send no reliable keydown for text: diff the value instead.
softKb.addEventListener("input", () => {
  const now = Array.from(softKb.value);
  const last = Array.from(softLast);
  let same = 0;
  while (same < now.length && same < last.length && now[same] === last[same]) same += 1;
  for (let i = same; i < last.length; i += 1) tapKey(0xff08);
  for (const ch of now.slice(same)) tapKey(keysymForPrintable(ch));
  softLast = softKb.value;
  if (now.length < SENTINEL.length || now.length > 64) resetSoft();
});

softKb.addEventListener("keydown", (e) => {
  const keysym = SOFT_KEYS[e.key];
  if (!keysym || e.isComposing) return;
  e.preventDefault();
  tapKey(keysym);
});

desktop.addEventListener("pointerdown", (e) => {
  if (!rfb) return;
  softMode = document.body.classList.contains("remote") && e.pointerType !== "mouse";
  if (!controlled) takeControl();
  else if (!softMode) rfb.focus();
}, true);

// iOS opens the keyboard only for a focus made inside the touch gesture, and
// noVNC stops these events at the canvas, so listen on the way down.
desktop.addEventListener("touchend", () => {
  if (!softMode) return;
  if (document.activeElement !== softKb) resetSoft();
  softKb.focus({ preventScroll: true });
}, true);

// Keep the remote screen above the phone keyboard.
window.visualViewport?.addEventListener("resize", () => {
  if (document.body.classList.contains("remote")) {
    document.body.style.height = `${window.visualViewport.height}px`;
  }
});

osSelect.addEventListener("change", () => {
  sessionStorage.setItem("os-mode", osSelect.value);
  updateOSBadges();
});

document.querySelector("#watch").addEventListener("click", () => {
  connectViewer("/watch", true, "Viewer mode (agent active)");
});
document.querySelector("#control").addEventListener("click", takeControl);
releaseBtn.addEventListener("click", releaseControl);
hudReleaseBtn.addEventListener("click", releaseControl);
document.querySelector("#reset")?.addEventListener("click", async () => {
  const res = await fetch("/reset", { method: "POST", headers: authHeaders() });
  statusEl.textContent = res.ok ? "Session reset" : `Reset error (${res.status})`;
  refreshAudit();
});

async function resolveApproval(endpoint, id) {
  await fetch(endpoint, {
    method: "POST",
    headers: { "Content-Type": "application/json", ...authHeaders() },
    body: JSON.stringify({ id }),
  });
  refreshStatus();
  refreshAudit();
}

function renderApprovals(items) {
  const list = document.querySelector("#approvals");
  if (!list) return;
  if (!items || !items.length) {
    list.innerHTML = "<li>No pending approvals</li>";
    return;
  }
  list.replaceChildren(...items.map((item) => {
    const li = document.createElement("li");
    li.className = "apr-card";
    const title = document.createElement("span");
    title.textContent = `${item.action} (${item.origin}): ${item.detail}`;
    const btns = document.createElement("div");
    btns.className = "apr-btns";
    const ok = document.createElement("button");
    ok.textContent = "Approve";
    ok.addEventListener("click", () => resolveApproval("/approve", item.id));
    const no = document.createElement("button");
    no.textContent = "Deny";
    no.addEventListener("click", () => resolveApproval("/deny", item.id));
    btns.append(ok, no);
    li.append(title, btns);
    return li;
  }));
}

async function refreshAudit() {
  const list = document.querySelector("#audit-list");
  if (!list) return;
  try {
    const res = await fetch("/audit", { headers: authHeaders(), cache: "no-store" });
    if (!res.ok) return;
    const rows = (await res.json()).slice(0, 5);
    if (!rows.length) {
      list.innerHTML = "<li>No activity</li>";
      return;
    }
    list.replaceChildren(...rows.map((r) => {
      const li = document.createElement("li");
      const state = r.ok ? "ok" : "error";
      li.textContent = `${state} ${r.tool} ${r.target} (${r.ms}ms)`;
      return li;
    }));
  } catch {
    // Ignore transient polling errors.
  }
}

function formatRest(rest, memory) {
  if (!rest) return "Active";
  if (typeof rest === "string") return rest;
  const idleS = Math.round((rest.idle_ms || 0) / 1000);
  const mode = rest.hibernated ? "hibernated" : rest.state || "active";
  const ram = memory && typeof memory.cgroup_mb === "number" ? ` · ${memory.cgroup_mb} MiB` : "";
  return `${mode} (${idleS}s)${ram}`;
}

async function refreshStatus() {
  try {
    const response = await fetch("/status", { cache: "no-store" });
    if (!response.ok) return;
    const data = await response.json();
    if (!controlled) {
      statusEl.textContent = data.human_in_control
        ? "Human in control"
        : data.healthy
          ? "Healthy"
          : "Starting";
    }
    document.querySelector("#rest").textContent = formatRest(data.rest, data.memory);
    connectionEl.textContent = "Connected";
    if (data.proposals) {
      const list = document.querySelector("#proposals");
      list.replaceChildren(
        ...data.proposals.map((item) => {
          const row = document.createElement("li");
          row.textContent = item.title || item.id;
          return row;
        }),
      );
      if (!data.proposals.length) list.textContent = "No pending proposals";
    }
    const approvals = await fetch("/approvals", { headers: authHeaders(), cache: "no-store" });
    if (approvals.ok) renderApprovals(await approvals.json());
  } catch {
    connectionEl.textContent = "Disconnected";
  }
}

// Remote help: only the published listener has /viewer/state.
const door = document.querySelector("#door");

function showDoor(message, withForm) {
  door.hidden = false;
  document.querySelector("#help-bar").hidden = true;
  document.querySelector("#door-msg").textContent = message;
  document.querySelector("#door-form").hidden = !withForm;
}

function startRemote(state) {
  document.body.classList.add("remote");
  if (!state.loggedIn) {
    const failed = new URLSearchParams(location.search).get("login") === "failed";
    if (!state.open) showDoor("No help requested right now.", false);
    else showDoor(failed ? "Wrong code." : "Paste the code the agent sent you.", true);
    return;
  }
  history.replaceState(null, "", "/");
  document.querySelector("#help-bar").hidden = false;
  document.querySelector("#help-reason").textContent = state.reason || "The agent needs help.";
  document.querySelector("#help-done").addEventListener("click", async () => {
    softKb.blur();
    await releaseControl();
    const response = await fetch("/viewer/done", { method: "POST" });
    rfb?.disconnect();
    showDoor(response.ok ? "Closed. Now reply to the agent." : "This session already ended.", false);
  });
  // Switching back to the chat must not leave the agent locked out.
  document.addEventListener("visibilitychange", () => {
    if (!door.hidden) return;
    if (document.hidden) releaseControl();
    else takeControl();
  });
  // The person is here to act, so the first tap must already click.
  takeControl();
}

async function start() {
  const state = await fetch("/viewer/state", { cache: "no-store" })
    .then((response) => (response.ok ? response.json() : null))
    .catch(() => null);
  if (state) {
    startRemote(state);
    return;
  }
  updateOSBadges();
  refreshStatus();
  refreshAudit();
  window.setInterval(refreshStatus, 1000);
  window.setInterval(refreshAudit, 3000);
  // Auto-connect in view-only mode if cookie/proxy auth is already valid.
  connectViewer("/watch", true, "Viewer mode (agent active)", true);
}

start();
