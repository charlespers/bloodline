// Takes a new version of the panel without losing the pages of it that are open. Chrome closes them all when an extension reloads.
// The worker imports this, and hands `installed` the "panel" of `desk.state` each time the scope "desk" changes.
const mine = chrome.runtime.getManifest().version;
const newer = (a, b) => a.localeCompare(b, "en", { numeric: true }) > 0;
let ready = false, busy = false;

/** The version setup has put on the disk. Chrome alone would look only every few hours. */
export function installed(version) {
  if (version && newer(version, mine)) chrome.runtime.requestUpdateCheck();
}

const pages = () => chrome.runtime.getContexts({ contextTypes: ["TAB", "POPUP", "SIDE_PANEL"] });
async function take() {
  if (!ready || busy) return;
  busy = true;
  const open = await pages();
  // A side panel can't be opened again without him, so it is waited for. So is a page he is looking at.
  const front = await chrome.windows.getLastFocused().catch(() => null);
  const looked = front?.focused && (await chrome.tabs.query({ active: true, windowId: front.id }))[0]?.id;
  busy = false;
  if (open.some((page) => page.contextType === "SIDE_PANEL" || (looked && page.tabId === looked))) return;
  const reopen = [];
  for (const page of open.filter((page) => page.tabId > 0)) {
    const tab = await chrome.tabs.get(page.tabId).catch(() => null);
    const type = tab && (await chrome.windows.get(tab.windowId)).type;
    if (tab) reopen.push({ url: page.documentUrl, windowId: tab.windowId, index: tab.index, pinned: tab.pinned, active: tab.active, groupId: tab.groupId, type });
  }
  await chrome.storage.local.set({ reopen });
  chrome.runtime.reload();
}
async function back() {
  const { reopen = [] } = await chrome.storage.local.get("reopen");
  await chrome.storage.local.remove("reopen");
  for (const { url, windowId, index, pinned, active, groupId, type } of reopen) {
    const there = await chrome.windows.get(windowId, { populate: true }).catch(() => null);
    if (type !== "normal") {
      // Chrome leaves the panel's own window behind, with a new tab in it. A second window would come up in front of him.
      const [tab] = there?.type === type ? there.tabs : [];
      if (tab && /^chrome:\/\/new-?tab/.test(tab.pendingUrl || tab.url)) await chrome.tabs.update(tab.id, { url });
      continue;
    }
    const tab = await chrome.tabs.create(there ? { url, windowId, index, pinned, active } : { url, pinned, active });
    if (groupId > 0) chrome.tabs.group({ groupId, tabIds: tab.id }).catch(() => {});
  }
}
chrome.runtime.onUpdateAvailable.addListener(() => { ready = true; take(); });
chrome.runtime.onInstalled.addListener(({ reason }) => reason === "update" && back());
chrome.windows.onFocusChanged.addListener(take);
chrome.tabs.onActivated.addListener(take);
chrome.tabs.onRemoved.addListener(take);
