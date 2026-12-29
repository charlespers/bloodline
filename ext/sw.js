// The worker: keys that work in every tab, and the tabs that belong to tasks.
import { forgotten, give, lend, need, open, reach, turn } from './groups.js'
import { start as startHand } from './hand.js'
import { onKeep } from './little-sw.js'
import { address } from './panel/dom.js'
import { join, split } from './panel/tabs.js'
import { start } from './sw-page.js'
import { start as visits } from './visits.js'

chrome.sidePanel.setPanelBehavior({ openPanelOnActionClick: true })
start({ call: reach })
startHand()
visits(reach)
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
  const { id, title: name, state } = m.task || {}
  ;(id ? open(id, url, { active: m.active ?? true, name, state }) : chrome.tabs.create({ url, active: m.active ?? true })).then(() => answer(true))
  return true
})
