// The worker's half of the small window for outside links: Ctrl+Enter keeps the page as a tab, Escape closes it. The worker imports
// this, and hands `front` a way to ask the daemon to bring a window forward, which Chrome may not do by itself on Wayland.
let front = () => {};
export const onKeep = (work) => (front = work);

const all = async () => (await chrome.storage.session.get("little")).little ?? [];
// One after the other: of several windows that open or close at once, none is lost.
let last = Promise.resolve();
const change = (f) => (last = last.then(async () => chrome.storage.session.set({ little: f(await all()) })));
const without = (id) => change((known) => known.filter((tab) => tab !== id));

/** Runs in the page. It only listens, and what it says is one of two words. */
function keys() {
  if (window.littleKeys) return;
  window.littleKeys = true;
  const say = (little) => chrome.runtime.sendMessage({ little });
  // Once: a page he kept is a tab, and has this key for itself.
  addEventListener("keydown", function keep(event) {
    if (!chrome.runtime?.id || !event.isTrusted || event.repeat) return;
    if (event.key === "Enter" && event.ctrlKey && !event.shiftKey && !event.altKey) {
      event.preventDefault();
      event.stopImmediatePropagation();
      removeEventListener("keydown", keep, true);
      say("keep");
    }
  }, true);
  // The page comes first: a dialog of its own, or a field he types in, has its own use for Escape.
  // Chrome closes a dialog only after this, so an open one is looked for.
  addEventListener("keydown", (event) => {
    const [at] = event.composedPath();
    const theirs = at.isContentEditable || /^(INPUT|TEXTAREA|SELECT|IFRAME)$/.test(at.tagName) || document.querySelector(":modal, :popover-open");
    if (event.isTrusted && event.key === "Escape" && !event.defaultPrevented && !theirs && !document.fullscreenElement) say("close");
  });
}
chrome.tabs.onUpdated.addListener(async (tabId, change) => {
  if (change.status && (await all()).includes(tabId)) {
    chrome.scripting.executeScript({ target: { tabId }, func: keys }).catch(() => {}); // Chrome's own pages allow none
  }
});
chrome.tabs.onRemoved.addListener(without);

async function keep(tab) {
  await without(tab.id);
  const windows = (await chrome.windows.getAll({ windowTypes: ["normal"] })).filter((w) => w.incognito === tab.incognito);
  const last = await chrome.windows.getLastFocused({ windowTypes: ["normal"] }).catch(() => null);
  const to = windows.find((w) => w.id === last?.id) ?? windows[0];
  if (to) await chrome.tabs.move(tab.id, { windowId: to.id, index: -1 });
  else await chrome.windows.create({ tabId: tab.id });
  const { windowId } = await chrome.tabs.update(tab.id, { active: true });
  await chrome.windows.update(windowId, { focused: true });
  front(tab.title);
}
/** The window that shows this address already comes forward, and the new one goes. Says whether there was one. */
async function again(known, tab, url) {
  for (const id of known) {
    const old = await chrome.tabs.get(id).catch(() => null);
    if (!old || old.id === tab.id || old.incognito !== tab.incognito || (old.pendingUrl || old.url) !== url) continue;
    await chrome.windows.update(old.windowId, { focused: true });
    front(old.title);
    await chrome.tabs.remove(tab.id);
    return true;
  }
  return false;
}
chrome.runtime.onMessage.addListener((message, { tab, url }, answer) => {
  if (!message?.little || !tab) return;
  let there = true;
  (async () => {
    const known = await all();
    // Only our own page adds a tab here, and only a tab that is here is closed or moved.
    if (message.little === "opened") {
      if (!url?.startsWith(chrome.runtime.getURL("little.html"))) return;
      if (await again(known, tab, message.url)) there = "open";
      else await change((known) => [...known, tab.id]);
    }
    else if (!known.includes(tab.id)) return;
    else if (message.little === "keep") await keep(tab);
    else if (message.little === "close") await chrome.tabs.remove(tab.id);
  })().finally(() => answer(there));
  return true;
});
