// The worker: keys that work in every tab, and the tabs that belong to tasks.
import './tide.js'
import { start as calm } from './calm.js'
import { forgotten, give, lend, need, open, reach, turn } from './groups.js'
import { start as bends } from './bend.js'
import { start as startEye } from './eye-sw.js'
import { start as startHand } from './hand.js'
import { start as startHome } from './home-sw.js'
import { onKeep } from './little-sw.js'
import { start as margin } from './margin-sw.js'
import { address } from './panel/dom.js'
import { join, split } from './panel/tabs.js'
import { start } from './sw-page.js'
import { start as visits } from './visits.js'

chrome.sidePanel.setPanelBehavior({ openPanelOnActionClick: true })
start({ call: reach })
startHand()
startHome()
calm()
startEye(reach)
visits(reach)
margin(reach)
bends(need)
// Chrome may not bring a window forward by itself on Wayland.
onKeep(title => reach('desk.front', { title }).catch(() => {}))

const ours = path => chrome.runtime.getURL(path)
/** Goes to the page if it is open somewhere, and opens it if not. */
async function show(path, how) {
  const [had] = await chrome.tabs.query({ url: ours(path) })
  if (had) {
    await chrome.tabs.update(had.id, { active: true })
    return chrome.windows.update(had.windowId, { focused: true })
  }
  return how === 'window' ? chrome.windows.create({ url: ours(path), type: 'popup', width: 460, height: 640 }) : chrome.tabs.create({ url: ours(path) })
}
// Which windows have the panel open: Chrome tells it only when it happens.
const panels = change => turn(async () => {
  const { panels = [] } = await chrome.storage.session.get('panels')
  await chrome.storage.session.set({ panels: change(panels) })
})
chrome.sidePanel.onOpened.addListener(({ windowId }) => panels(all => [...all, windowId]))
chrome.sidePanel.onClosed.addListener(({ windowId }) => panels(all => all.filter(w => w !== windowId)))

chrome.commands.onCommand.addListener((command, tab) => {
  if (command === 'new') chrome.tabs.create({ url: ours('task.html') })
  if (command === 'deck') show('task.html?deck', 'window')
  if (command === 'wall') show('task.html?screen=wall')
  if (command === 'peek') turn(() => join(lend))
  if (command === 'find') {
    const before = chrome.storage.session.get('panels')
    // Chrome opens the panel only at once after the key.
    chrome.sidePanel.open({ windowId: tab.windowId }).catch(() => show('task.html', 'tab'))
    // One that is open already can't be given the keyboard, and his letters would go to the page. A new window has it.
    before.then(({ panels = [] }) => (panels.includes(tab.windowId) ? chrome.windows.create({ url: ours('task.html?find'), type: 'popup', width: 520, height: 560 }) : chrome.storage.session.set({ find: Date.now() })))
  }
})
chrome.runtime.onMessage.addListener((m, from, answer) => {
  // The one thing a page's side may ask for.
  if (m.sharePage && from.tab?.active && !from.frameId) return void chrome.windows.create({ url: ours("task.html?share=" + from.tab.id), type: "popup", width: 480, height: 640 })
  if (m.peek && from.tab && /^https?:$/.test(address(m.peek)?.protocol)) return void turn(() => split({ url: m.peek }, from.tab, lend))
  // The rest only from our own pages.
  if (from.id !== chrome.runtime.id || !from.url?.startsWith(ours(''))) return
  if (m.need) return void need(true)
  if (m.forgot) return void forgotten()
  if (m.unpeek) return void turn(() => join(lend))
  if (m.give) return void give(m.give, m.task)
  if (m.beside) return void turn(() => split(m.beside, null, lend))
  const url = m.page ? ours(m.page) : m.visit
  if (!url) return
  first = null // he goes on from it himself
  const { id, title: name, state } = m.task || {}
  ;(id ? open(id, url, { active: m.active ?? true, name, state }) : chrome.tabs.create({ url, active: m.active ?? true })).then(() => answer(true))
  return true
})

// On a fresh browser the first tab can arrive before the panel itself.
let first = null // our page there, and until when it stays in front
function welcome(id, url) {
  if (/^file:\/\/\/.*\/(?:welcome|browser)\/bloodline-move\.html#(?:welcome|review):/.test(url))
    first = { id, until: Date.now() + 10_000 }, chrome.tabs.update(id, { url: ours('task.html?screen=move&of=' + encodeURIComponent(new URL(url).hash.slice(1))), active: true }).catch(() => {})
}
// Another extension in a new browser opens a page of its own, over ours. It stays, but behind.
chrome.tabs.onCreated.addListener(tab => {
  if (!first || Date.now() > first.until || !tab.active || tab.openerTabId || !/^(https?|chrome-extension):/.test(tab.pendingUrl || tab.url) || tab.pendingUrl?.startsWith(ours(''))) return
  chrome.tabs.update(first.id, { active: true }).catch(() => {})
})
chrome.tabs.onUpdated.addListener((id, change) => welcome(id, change.url))
chrome.tabs.query({}).then(tabs => tabs.forEach(tab => welcome(tab.id, tab.url)))
