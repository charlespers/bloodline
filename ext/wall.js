// The agents at work, in a window that Hyprland lays among the others: it goes by the address a window was opened with.
// The newest stays. One that was open on another workspace would only be in the way.
const me = await chrome.tabs.getCurrent()
for (const t of await chrome.tabs.query({ url: chrome.runtime.getURL('task.html?screen=wall*') })) if (t.id !== me.id && (await chrome.windows.get(t.windowId)).type !== 'normal') chrome.tabs.remove(t.id)
const of = new URLSearchParams(location.search).get('of')
location.replace('task.html?screen=wall' + (of ? '&of=' + encodeURIComponent(of) : ''))
