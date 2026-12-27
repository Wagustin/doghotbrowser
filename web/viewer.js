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
  document.querySelector("#door-key").hidden = true;
  document.querySelector("#door-other").hidden = true;
}

// The security key: the phone unlocks it with a face or a finger.
const bytes = (text) => new TextEncoder().encode(text);
const to64 = (buffer) => btoa(String.fromCharCode(...new Uint8Array(buffer)))
  .replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
const from64 = (text) => Uint8Array.from(atob(text.replace(/-/g, "+").replace(/_/g, "/")), (c) => c.charCodeAt(0));

async function sendKey(path, credential, more) {
  const response = await fetch(path, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({
      id: to64(credential.rawId),
      clientData: to64(credential.response.clientDataJSON),
      ...more,
    }),
  });
  if (!response.ok) throw new Error("refused");
}

function offerUnlock(state, login) {
  const locked = login === "locked";
  const failed = login === "failed";
  if (locked) showDoor("Too many wrong PINs. Your security key still works.", false);
  else showDoor(failed ? "Wrong code or PIN." : "The agent asked for your help.", failed);
  const other = document.querySelector("#door-other");
  other.hidden = !state.takesCode || locked || failed;
  other.onclick = () => {
    other.hidden = true;
    document.querySelector("#door-form").hidden = false;
    document.querySelector("#door-msg").textContent =
      "Enter the code the agent sent and your PIN. Then you can add this device.";
  };
  const button = document.querySelector("#door-key");
  button.hidden = false;
  button.onclick = async () => {
    try {
      const credential = await navigator.credentials.get({ publicKey: {
        challenge: bytes(state.key.challenge),
        rpId: state.host,
        allowCredentials: state.key.ids.map((id) => ({ type: "public-key", id: from64(id) })),
        userVerification: "required",
      } });
      await sendKey("/viewer/passkey/login", credential, {
        authData: to64(credential.response.authenticatorData),
        signature: to64(credential.response.signature),
      });
      location.replace("/");
    } catch {
      document.querySelector("#door-msg").textContent =
        "It did not unlock. Try again, or open the link in Safari or Chrome.";
      // Asking for help again changes what the key must sign.
      const next = await fetch("/viewer/state", { cache: "no-store" })
        .then((response) => response.json())
        .catch(() => null);
      if (next?.key) state.key = next.key;
    }
  };
}

function offerNewKey(state) {
  const button = document.querySelector("#new-key");
  button.hidden = !state.enroll || !window.PublicKeyCredential;
  const note = document.querySelector("#new-key-note");
  note.hidden = button.hidden;
  if (state.keys.length) {
    const newest = new Date(state.newestKey * 1000).toLocaleDateString();
    note.firstElementChild.textContent =
      `Security keys on this agent: ${state.keys.length}, last added ${newest}.`;
  }
  button.onclick = async () => {
    releaseControl();
    try {
      const credential = await navigator.credentials.create({ publicKey: {
        challenge: bytes(state.enroll),
        rp: { id: state.host, name: "doghot" },
        user: { id: bytes("doghot-owner"), name: state.host, displayName: "doghot owner" },
        pubKeyCredParams: [{ type: "public-key", alg: -7 }],
        authenticatorSelection: { residentKey: "preferred", userVerification: "required" },
        attestation: "none",
        excludeCredentials: state.keys.map((id) => ({ type: "public-key", id: from64(id) })),
      } });
      await sendKey("/viewer/passkey/register", credential, {
        authData: to64(credential.response.getAuthenticatorData()),
        publicKey: to64(credential.response.getPublicKey()),
      });
      location.replace("/");
    } catch (error) {
      document.querySelector("#help-reason").textContent = error?.name === "InvalidStateError"
        ? "This device already has a key."
        : "The key was not created. Try again, or open the link in Safari or Chrome.";
    }
  };
}

function startRemote(state) {
  document.body.classList.add("remote");
  if (!state.loggedIn) {
    const login = new URLSearchParams(location.search).get("login");
    const pin = document.querySelector("#door-pin");
    pin.hidden = !state.pin;
    pin.required = !!state.pin;
    if (state.key) offerUnlock(state, login);
    else if (login === "locked") showDoor("Too many wrong PINs. Try again in an hour.", false);
    else if (!state.open) showDoor("No help requested right now.", false);
    else if (!state.takesCode) showDoor("The saved security keys cannot be read.", false);
    else if (login === "failed") showDoor(state.pin ? "Wrong code or PIN." : "Wrong code.", true);
    else showDoor("Paste the code the agent sent you.", true);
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
  offerNewKey(state);
  watchQuestions();
  // Switching back to the chat must not leave the agent locked out.
  document.addEventListener("visibilitychange", () => {
    if (!door.hidden) return;
    if (document.hidden) releaseControl();
    else if (asking.hidden && backButton.hidden) takeControl();
  });
}

// A click the agent wants a yes or no for. It is looked at without taking
// control, so that nothing on the page moves before the answer. What is on the
// screen never changes into something else by itself.
const asking = document.querySelector("#ask");
const picture = document.querySelector("#ask-picture");
const buttons = document.querySelector("#ask-buttons");
const nextButton = document.querySelector("#ask-next");
const backButton = document.querySelector("#ask-back");
const askState = document.querySelector("#ask-state");
let current = null;
let answeredId = "";
let armed = 0;

function fill(question) {
  current = question;
  document.querySelector("#ask-detail").textContent = question.detail;
  document.querySelector("#ask-origin").textContent = question.origin;
  document.querySelector("#ask-address").textContent = question.address;
  picture.querySelectorAll("span").forEach((dot) => dot.remove());
  picture.hidden = !question.picture;
  document.querySelector("#ask-no-picture").hidden = !!question.picture;
  if (question.picture) {
    picture.querySelector("img").src = `data:image/jpeg;base64,${question.picture.jpeg}`;
    for (const [x, y] of question.picture.marks) {
      const dot = document.createElement("span");
      dot.style.left = `${x * 100}%`;
      dot.style.top = `${y * 100}%`;
      picture.append(dot);
    }
  }
  nextButton.hidden = true;
  buttons.hidden = false;
  // A tap already on its way when this appeared must not answer it.
  clearTimeout(armed);
  buttons.inert = true;
  armed = setTimeout(() => { buttons.inert = false; }, 1000);
}

function open() {
  releaseControl();
  connectViewer("/watch", true, "Viewer mode", true);
  asking.hidden = false;
  backButton.hidden = true;
}

function gone(message) {
  buttons.hidden = true;
  askState.textContent = message;
}

async function readQuestion() {
  const have = current?.id || "";
  const response = await fetch(`/viewer/approval?have=${have}`, { cache: "no-store" }).catch(() => null);
  if (!response?.ok) return undefined;
  return (await response.json()).question;
}

function update(question) {
  if (question === undefined) return;
  if (question === null) {
    if (current && current.id !== answeredId) {
      gone("This request ran out or was withdrawn.");
      nextButton.hidden = true;
      backButton.hidden = true;
    }
    return;
  }
  if (question.id === answeredId) return;
  // With the panel closed there is no tap on its way, so the new one can show.
  if (!current || current.id === answeredId || (asking.hidden && question.id !== current.id)) {
    fill(question);
    open();
  } else if (question.id !== current.id) {
    gone("The request changed.");
    nextButton.hidden = false;
    return;
  }
  const minutes = Math.floor(question.secsLeft / 60);
  const seconds = String(question.secsLeft % 60).padStart(2, "0");
  if (question.stale) gone("The page changed since this was asked, so approving would do nothing. Tell the agent to try again.");
  else askState.textContent = `Expires in ${minutes}:${seconds}`;
}

async function answerQuestion(approve) {
  const id = current.id;
  const response = await fetch("/viewer/approval", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ id, approve }),
  }).catch(() => null);
  if (!response?.ok) {
    askState.textContent = "This request changed or ran out. Nothing was answered.";
    return;
  }
  answeredId = id;
  asking.hidden = true;
  document.querySelector("#help-reason").textContent = approve
    ? "Approved. Press Done and reply to the agent."
    : "Rejected. Press Done and reply to the agent.";
}

async function watchQuestions() {
  document.querySelector("#ask-yes").addEventListener("click", () => answerQuestion(true));
  document.querySelector("#ask-no").addEventListener("click", () => answerQuestion(false));
  nextButton.addEventListener("click", async () => {
    current = null;
    const question = await readQuestion();
    if (question) update(question);
    else gone("This request ran out or was withdrawn.");
  });
  document.querySelector("#ask-close").addEventListener("click", () => {
    asking.hidden = true;
    backButton.hidden = !current || buttons.hidden;
  });
  backButton.addEventListener("click", open);
  let first = true;
  while (door.hidden) {
    update(await readQuestion());
    // With nothing asked the person is here to act: the first tap must click.
    if (first && asking.hidden) takeControl();
    first = false;
    await new Promise((resolve) => setTimeout(resolve, 2000));
  }
  asking.hidden = true;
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
