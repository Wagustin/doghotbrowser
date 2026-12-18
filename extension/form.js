// Isolated-world signal; never reads or transmits form contents.
document.addEventListener("input", () => {
  chrome.runtime.sendMessage({ type: "dirty" });
}, { capture: true });
document.addEventListener("submit", () => {
  // The background clears dirty state on the ensuing navigation.
}, { capture: true });
