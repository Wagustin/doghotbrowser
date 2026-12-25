// Spike: the element that really receives the event decides, at the event.
const WORDS = /\bpay\b/i;
const ACT = 'a,button,input,select,summary,label,[role],[onclick],[tabindex]';
let allowed = 0;
const tell = (m) => { try { chrome.runtime.sendMessage(m); } catch { /* extension gone */ } };
const up = (n) => n.parentElement || n.getRootNode().host;
const label = (n) => [n.getAttribute('aria-label'), n.type === 'password' ? '' : n.value, n.title, n.alt, n.textContent,
  ...(n.labels ? [...n.labels].map((l) => l.textContent) : [])].join(' ').slice(0, 2000);

// Goes into shadow trees, closed ones included; the page cannot see this.
function real(e) {
  let n = e.composedPath().find((x) => x.nodeType === 1);
  for (let root; n && (root = chrome.dom.openOrClosedShadowRoot(n));) {
    const inner = 'clientX' in e && e.detail !== 0 ? root.elementFromPoint(e.clientX, e.clientY) : root.activeElement;
    if (!inner || inner === n || inner.getRootNode() !== root) return { n, extra: root.textContent };
    n = inner;
  }
  return { n, extra: '' };
}
function submits(form) {
  return [...form.elements, ...form.querySelectorAll('input[type=image]')].filter((b) => /^(submit|image)$/.test(b.type));
}
function check(e) {
  if (!e.isTrusted) return;
  if (e.type.startsWith('key') && e.key !== 'Enter' && e.key !== ' ') return;
  let text = '';
  if (e.type === 'submit') text = (e.submitter ? [e.submitter] : submits(e.target)).map(label).join(' ');
  else {
    const { n, extra } = real(e);
    if (!n) return;
    let el = n;
    while (el && !el.matches(ACT)) el = up(el);
    text = label(el || n) + ' ' + extra;
    // Enter in a field presses the form's default button; inside a shadow tree
    // the submit event never reaches the window, so look at it here too.
    if (e.key === 'Enter' && n.form && n.matches('input')) text += ' ' + submits(n.form).map(label).join(' ');
    if (e.type === 'click' && n.matches('input[type=file]')) tell({ chooser: true });
  }
  if (!WORDS.test(text)) return;
  if (Date.now() < allowed) {
    if (e.type === 'click') allowed = Date.now() + 100;
    return;
  }
  e.preventDefault();
  e.stopImmediatePropagation();
  tell({ blocked: e.type, name: text.trim().slice(0, 60) });
}
const TYPES = ['pointerdown', 'mousedown', 'pointerup', 'mouseup', 'touchstart', 'touchend', 'click', 'auxclick', 'dblclick',
  'keydown', 'keypress', 'keyup', 'submit'];
const arm = () => { for (const t of TYPES) window.addEventListener(t, check, { capture: true, passive: false }); };
arm();
// document.open() drops every listener; observers survive it.
new MutationObserver(arm).observe(document, { childList: true });
chrome.runtime.onMessage.addListener((m, _, reply) => {
  if (m.op === 'allow') allowed = Date.now() + 3000;
  if (m.op === 'ping') {
    reply({ x: screenX + (outerWidth - innerWidth) / 2, y: screenY + outerHeight - innerHeight, text: document.body?.innerText.slice(0, 200),
      webdriver: navigator.webdriver, rogue: document.documentElement.dataset.rogue || '' });
  } else reply(1);
});
