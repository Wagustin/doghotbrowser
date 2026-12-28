import RFB from "/vendor/novnc/core/rfb.js";
import { attachKeyboardBridge, detectOS, keysymForPrintable, osLabel, releaseShortcutLabel } from "/keyboard.js";

// What the person on the phone reads follows the phone: Spanish or English.
const spanish = navigator.language?.toLowerCase().startsWith("es");
const t = (english, es) => (spanish ? es : english);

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
  document.querySelector("#help-take").textContent = active ? t("Give control back", "Devolver el control") : t("Take control", "Tomar el control");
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
  if (!controlled) {
    if (!handsOff) takeControl();
  } else if (!softMode) rfb.focus();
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

// Looking only: the agent goes on until the person takes control. Once they
// have looked, nothing but the button takes it, not even when help is asked
// for, or a tap meant to scroll would click for real.
let watching = false;
let handsOff = false;
let shown = "";

function follow(watch, reason) {
  if (`${watch} ${reason}` === shown) return false;
  shown = `${watch} ${reason}`;
  const changed = watch !== watching;
  watching = watch;
  document.querySelector("#help-reason").textContent = reason
    || (watch ? t("You are watching the agent.", "Estás viendo al agente.")
      : t("The agent needs help.", "El agente necesita ayuda."));
  if (watch) handsOff = true;
  document.querySelector("#help-take").hidden = !handsOff;
  document.querySelector("#help-done").textContent = watch ? t("Close", "Cerrar") : t("Done, back to the agent", "Terminé");
  return changed;
}

/**
 * The link carries the code after `#`, which no chat preview sends anywhere.
 * With no PIN to type, opening it signs in; the button stays in case it does not.
 */
function oneTap(pin) {
  const code = location.hash.slice(1);
  if (!/^[A-Z2-9]{4}-[A-Z2-9]{4}$/.test(code)) return false;
  history.replaceState(null, "", location.pathname + location.search);
  showDoor(pin ? t("Type your PIN.", "Escribe tu PIN.") : t("Signing in...", "Entrando..."), true);
  const field = document.querySelector("#door-form input[name=code]");
  field.value = code;
  field.hidden = true;
  if (!pin) {
    // Not before the person is looking at the page.
    const send = () => {
      if (document.hidden) return;
      document.removeEventListener("visibilitychange", send);
      document.querySelector("#door-form").requestSubmit();
    };
    document.addEventListener("visibilitychange", send);
    // Nor before the page has loaded. The button stays if it does not go.
    if (document.readyState === "complete") send();
    else window.addEventListener("load", send, { once: true });
  }
  return true;
}

/** Ends the session and says what to do next. */
async function finish(message, failed = t("This session already ended.", "Esta sesión ya terminó.")) {
  softKb.blur();
  await releaseControl();
  const response = await fetch("/viewer/done", { method: "POST" }).catch(() => null);
  rfb?.disconnect();
  showDoor(response?.ok ? message : failed, false);
}

const SPANISH = [
  ["#door-msg", "Nadie ha pedido ayuda ahora."],
  ["#door-form button", "Entrar"],
  ["#help-why small", "Lo escribe el agente. No mandes claves por el chat."],
  ["#ask-back", "Volver a la petición"],
  ["#ask h2", "El agente quiere:"],
  ["#ask-no-picture", "No hay imagen de la página."],
  ["#ask-yes", "Aprobar"],
  ["#ask-no", "Rechazar"],
  ["#ask-next", "Ver la nueva petición"],
  ["#ask-close", "Ver la pantalla"],
  ["#desktop-hint", "Toca la pantalla para tomar el control"],
];

function translate() {
  if (!spanish) return;
  document.documentElement.lang = "es";
  for (const [selector, text] of SPANISH) document.querySelector(selector).textContent = text;
  const code = document.querySelector("#door-form input[name=code]");
  code.placeholder = "Código del chat";
  code.setAttribute("aria-label", "Código");
  document.querySelector("#door-pin").placeholder = "Tu PIN";
  document.querySelector("#ask-picture img").alt = "La página cuando se pidió";
}

function startRemote(state) {
  document.body.classList.add("remote");
  translate();
  if (!state.loggedIn) {
    const login = new URLSearchParams(location.search).get("login");
    const pin = document.querySelector("#door-pin");
    pin.hidden = !state.pin;
    pin.required = !!state.pin;
    if (login === "locked") showDoor(t("Too many wrong PINs. Try again in an hour.", "Demasiados PIN incorrectos. Prueba en una hora."), false);
    else if (!state.open) showDoor(t("This link was used or has expired. Ask the agent for a new one.",
      "Este enlace ya se usó o caducó. Pide otro al agente."), false);
    else if (!login && oneTap(state.pin)) return;
    else if (login === "failed") showDoor(state.pin
      ? t("Wrong code or PIN. Open the link again, or paste the code.", "Código o PIN incorrecto. Abre otra vez el enlace.")
      : t("Wrong code.", "Código incorrecto."), true);
    else showDoor(t("Paste the code the agent sent you.", "Pega el código que te mandó el agente."), true);
    return;
  }
  history.replaceState(null, "", "/");
  document.querySelector("#help-bar").hidden = false;
  follow(state.watch, state.reason);
  if (handsOff) look();
  document.querySelector("#help-take").addEventListener("click", (event) => {
    if (controlled) return releaseControl();
    takeControl();
    // Helping, from here on it works as any request for help.
    if (!watching) {
      handsOff = false;
      event.target.hidden = true;
    }
  });
  document.querySelector("#help-done").addEventListener("click", () => {
    finish(t("Closed. Now reply to the agent.", "Listo. Vuelve al chat y dile al agente que siga."));
  });
  watchQuestions();
  // Switching back to the chat must not leave the agent locked out.
  document.addEventListener("visibilitychange", () => {
    if (!door.hidden) return;
    if (document.hidden) releaseControl();
    // A phone may have cut the screen while the chat was in front.
    else if (handsOff) look();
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
  // After Done the door already says what to do.
  if (response?.status === 401 && door.hidden) {
    rfb?.disconnect();
    showDoor(t("This session ended. Ask the agent for a new link.", "La sesión terminó. Pide otro enlace al agente."), false);
  }
  if (!response?.ok) return undefined;
  const body = await response.json();
  if (follow(body.watch, body.reason) && watching) releaseControl();
  return body.question;
}

function update(question) {
  if (question === undefined) return;
  if (question === null) {
    if (current && current.id !== answeredId) {
      gone(t("This request ran out or was withdrawn.", "La petición caducó o fue retirada."));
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
    gone(t("The request changed.", "La petición cambió."));
    nextButton.hidden = false;
    return;
  }
  const minutes = Math.floor(question.secsLeft / 60);
  const seconds = String(question.secsLeft % 60).padStart(2, "0");
  if (question.stale) gone(t("The page changed since this was asked, so approving would do nothing. Tell the agent to try again.",
    "La página cambió y aprobar ya no sirve. Dile al agente que lo intente otra vez."));
  else askState.textContent = `${t("Expires in", "Caduca en")} ${minutes}:${seconds}`;
}

async function answerQuestion(approve) {
  const id = current.id;
  const response = await fetch("/viewer/approval", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ id, approve }),
  }).catch(() => null);
  if (!response?.ok) {
    askState.textContent = t("This request changed or ran out. Nothing was answered.",
      "La petición cambió o caducó. No se respondió nada.");
    return;
  }
  answeredId = id;
  asking.hidden = true;
  const message = approve
    ? t("Approved. Now reply to the agent.", "Aprobado. Vuelve al chat y dile al agente que siga.")
    : t("Rejected. Now reply to the agent.", "Rechazado. Vuelve al chat y avisa al agente.");
  // Someone who only came to answer is finished; someone watching stays.
  if (watching) document.querySelector("#help-reason").textContent = message;
  // The answer was taken: say so even if closing fails.
  else await finish(message, message);
}

async function watchQuestions() {
  document.querySelector("#ask-yes").addEventListener("click", () => answerQuestion(true));
  document.querySelector("#ask-no").addEventListener("click", () => answerQuestion(false));
  nextButton.addEventListener("click", async () => {
    current = null;
    const question = await readQuestion();
    if (question) update(question);
    else gone(t("This request ran out or was withdrawn.", "La petición caducó o fue retirada."));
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
    if (first && asking.hidden && !handsOff) takeControl();
    first = false;
    await new Promise((resolve) => setTimeout(resolve, 2000));
  }
  asking.hidden = true;
}

function look() {
  connectViewer("/watch", true, "Viewer mode (agent active)", true);
}

// A newer link opened in the same tab only changes what follows the `#`.
window.addEventListener("hashchange", () => location.reload());

/**
 * The remote page's state, null on the local page, which has no such address, or
 * undefined when nothing answered: that must not pass for the local page.
 */
async function viewerState() {
  for (let attempt = 1; attempt <= 6; attempt += 1) {
    const response = await fetch("/viewer/state", { cache: "no-store", signal: AbortSignal.timeout(5000) })
      .catch(() => null);
    if (response?.ok) {
      const state = await response.json().catch(() => null);
      if (state) return state;
    } else if (response && response.status < 500) {
      return null;
    }
    await new Promise((resolve) => window.setTimeout(resolve, attempt * 500));
  }
  return undefined;
}

async function start() {
  sessionStorage.removeItem("reloads");
  const state = await viewerState();
  if (state) {
    startRemote(state);
    return;
  }
  // No answer at all: a phone on a bad network, not the server's own page.
  if (state === undefined) {
    document.body.classList.add("remote");
    translate();
    showDoor(t("Could not connect. Reload the page.", "No se pudo conectar. Recarga la página."), false);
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
