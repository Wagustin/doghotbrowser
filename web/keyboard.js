// OS-aware keyboard homologation and release-hotkey bridge for doghotbrowser.
const KEYSYM = {
  Control_L: 0xffe3,
  Shift_L: 0xffe1,
  Alt_L: 0xffe9,
  Super_L: 0xffeb,
  BackSpace: 0xff08,
  Tab: 0xff09,
  Return: 0xff0d,
  Escape: 0xff1b,
  Delete: 0xffff,
  Home: 0xff50,
  Left: 0xff51,
  Up: 0xff52,
  Right: 0xff53,
  Down: 0xff54,
  End: 0xff57,
};

const CODE_KEYSYMS = {
  ArrowLeft: KEYSYM.Left,
  ArrowRight: KEYSYM.Right,
  ArrowUp: KEYSYM.Up,
  ArrowDown: KEYSYM.Down,
  Backspace: KEYSYM.BackSpace,
  Delete: KEYSYM.Delete,
  Enter: KEYSYM.Return,
  Tab: KEYSYM.Tab,
  Escape: KEYSYM.Escape,
  Home: KEYSYM.Home,
  End: KEYSYM.End,
};

const MAC_CMD_CTRL_KEYS = new Set([
  "a", "c", "x", "z", "y", "f", "l", "r", "t", "w", "k", "p", "s", "n", "u", "d", "b", "i",
  "+", "-", "=", "0", "[", "]",
]);

const WIN_LINUX_CTRL_KEYS = new Set([
  "l", "f", "t", "w", "r", "s", "p", "a", "c", "v", "x", "z", "y", "k",
]);

export function detectOS() {
  const raw = (navigator.userAgentData?.platform || navigator.platform || navigator.userAgent || "").toLowerCase();
  if (raw.includes("mac") || raw.includes("iphone") || raw.includes("ipad")) return "mac";
  if (raw.includes("win")) return "windows";
  return "linux";
}

export function osLabel(os) {
  if (os === "mac") return "macOS";
  if (os === "windows") return "Windows";
  return "Linux";
}

export function releaseShortcutLabel(os) {
  return os === "mac" ? "⌃⌥Esc" : "Ctrl+Alt+Shift+Esc";
}

export function isReleaseCombo(e, os) {
  if (e.ctrlKey && e.altKey && e.code === "Pause") return true;
  if (os === "mac") return e.ctrlKey && e.altKey && !e.metaKey && e.code === "Escape";
  return e.ctrlKey && e.altKey && e.shiftKey && !e.metaKey && e.code === "Escape";
}

export function keysymForPrintable(ch) {
  if (!ch) return null;
  const cp = ch.codePointAt(0);
  if (cp >= 0x20 && cp <= 0x7e) return cp;
  if (cp >= 0xa0 && cp <= 0xff) return cp;
  if (cp > 0xff) return 0x01000000 | cp;
  return null;
}

export function keysymForCode(e) {
  if (CODE_KEYSYMS[e.code]) return CODE_KEYSYMS[e.code];
  if (e.key && e.key.length === 1) return keysymForPrintable(e.key);
  return null;
}

function sendTap(rfb, keysym, code) {
  if (!rfb || !keysym) return;
  rfb.sendKey(keysym, code || "", true);
  rfb.sendKey(keysym, code || "", false);
}

function sendCombo(rfb, { ctrl = false, shift = false, keysym, code }) {
  if (!rfb || !keysym) return;
  if (ctrl) rfb.sendKey(KEYSYM.Control_L, "ControlLeft", true);
  if (shift) rfb.sendKey(KEYSYM.Shift_L, "ShiftLeft", true);
  sendTap(rfb, keysym, code);
  if (shift) rfb.sendKey(KEYSYM.Shift_L, "ShiftLeft", false);
  if (ctrl) rfb.sendKey(KEYSYM.Control_L, "ControlLeft", false);
}

function releaseModifiers(rfb) {
  if (!rfb) return;
  rfb.sendKey(KEYSYM.Control_L, "ControlLeft", false);
  rfb.sendKey(KEYSYM.Shift_L, "ShiftLeft", false);
  rfb.sendKey(KEYSYM.Alt_L, "AltLeft", false);
  rfb.sendKey(KEYSYM.Super_L, "MetaLeft", false);
}

async function pasteClipboardAndSendCtrlV(rfb) {
  try {
    const text = await navigator.clipboard?.readText?.();
    if (text) rfb.clipboardPasteFrom(text);
  } catch {
    // Safari may block readText() outside direct paste events; still forward Ctrl+V.
  }
  sendCombo(rfb, { ctrl: true, keysym: keysymForPrintable("v"), code: "KeyV" });
}

export function attachKeyboardBridge({ getRfb, isCaptured, getOS, onRelease }) {
  const onKeyDown = (e) => {
    if (!isCaptured()) return;
    const rfb = getRfb();
    if (!rfb) return;
    const os = getOS();

    if (isReleaseCombo(e, os)) {
      e.preventDefault();
      e.stopImmediatePropagation();
      releaseModifiers(rfb);
      onRelease();
      return;
    }

    const lower = (e.key || "").toLowerCase();

    if (os === "mac") {
      if (e.metaKey && !e.ctrlKey && !e.altKey) {
        if (e.code === "ArrowLeft") {
          e.preventDefault();
          e.stopImmediatePropagation();
          sendCombo(rfb, { shift: e.shiftKey, keysym: KEYSYM.Home, code: "Home" });
          return;
        }
        if (e.code === "ArrowRight") {
          e.preventDefault();
          e.stopImmediatePropagation();
          sendCombo(rfb, { shift: e.shiftKey, keysym: KEYSYM.End, code: "End" });
          return;
        }
        if (e.code === "ArrowUp") {
          e.preventDefault();
          e.stopImmediatePropagation();
          sendCombo(rfb, { ctrl: true, shift: e.shiftKey, keysym: KEYSYM.Home, code: "Home" });
          return;
        }
        if (e.code === "ArrowDown") {
          e.preventDefault();
          e.stopImmediatePropagation();
          sendCombo(rfb, { ctrl: true, shift: e.shiftKey, keysym: KEYSYM.End, code: "End" });
          return;
        }
        if (lower === "v" && !e.shiftKey) {
          e.preventDefault();
          e.stopImmediatePropagation();
          pasteClipboardAndSendCtrlV(rfb);
          return;
        }
        if (MAC_CMD_CTRL_KEYS.has(lower) || e.code === "Enter" || e.code === "Backspace") {
          e.preventDefault();
          e.stopImmediatePropagation();
          const sym = CODE_KEYSYMS[e.code] || keysymForPrintable(lower);
          sendCombo(rfb, { ctrl: true, shift: e.shiftKey, keysym: sym, code: e.code });
          return;
        }
      }
      if (e.altKey && !e.ctrlKey && !e.metaKey) {
        if (["ArrowLeft", "ArrowRight", "Backspace", "Delete"].includes(e.code)) {
          e.preventDefault();
          e.stopImmediatePropagation();
          sendCombo(rfb, { ctrl: true, shift: e.shiftKey, keysym: CODE_KEYSYMS[e.code], code: e.code });
          return;
        }
        if (e.key && e.key.length === 1) {
          const sym = keysymForPrintable(e.key);
          if (sym) {
            e.preventDefault();
            e.stopImmediatePropagation();
            sendTap(rfb, sym, e.code);
            return;
          }
        }
      }
      if (e.code === "Tab") {
        e.preventDefault();
        e.stopImmediatePropagation();
        sendCombo(rfb, { shift: e.shiftKey, keysym: KEYSYM.Tab, code: "Tab" });
        return;
      }
      return;
    }

    // Windows / Linux homologation
    if (e.getModifierState?.("AltGraph") && e.key && e.key.length === 1) {
      const sym = keysymForPrintable(e.key);
      if (sym) {
        e.preventDefault();
        e.stopImmediatePropagation();
        sendTap(rfb, sym, e.code);
        return;
      }
    }
    if (e.code === "Tab") {
      e.preventDefault();
      e.stopImmediatePropagation();
      sendCombo(rfb, { shift: e.shiftKey, keysym: KEYSYM.Tab, code: "Tab" });
      return;
    }
    if (e.ctrlKey && !e.altKey && !e.metaKey && WIN_LINUX_CTRL_KEYS.has(lower)) {
      e.preventDefault();
      e.stopImmediatePropagation();
      if (lower === "v" && !e.shiftKey) {
        pasteClipboardAndSendCtrlV(rfb);
      } else {
        sendCombo(rfb, { ctrl: true, shift: e.shiftKey, keysym: keysymForPrintable(lower), code: e.code });
      }
    }
  };

  const onKeyUp = (e) => {
    if (!isCaptured()) return;
    if (e.code === "MetaLeft" || e.code === "MetaRight") {
      releaseModifiers(getRfb());
    }
  };

  const onPaste = (e) => {
    if (!isCaptured()) return;
    const text = e.clipboardData?.getData("text/plain");
    const rfb = getRfb();
    if (text && rfb) {
      e.preventDefault();
      rfb.clipboardPasteFrom(text);
    }
  };

  window.addEventListener("keydown", onKeyDown, true);
  window.addEventListener("keyup", onKeyUp, true);
  window.addEventListener("paste", onPaste, true);
  return {
    releaseModifiers: () => releaseModifiers(getRfb()),
    detach: () => {
      window.removeEventListener("keydown", onKeyDown, true);
      window.removeEventListener("keyup", onKeyUp, true);
      window.removeEventListener("paste", onPaste, true);
    },
  };
}
