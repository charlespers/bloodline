// Work handed over from outside our pages: tabs he right-clicks, and a request typed in the address bar after "b" and a space.
import { reach } from './groups.js'
import { line } from './panel/dom.js'

const NEW = 'bl-tabs-new'
const ADD = 'bl-tabs-add'
/** Called after the page tools have cleared the menu and filled it. */
export function start() {
  for (const [id, title] of [[NEW, 'New task with these tabs'], [ADD, 'Add these tabs to a task…']]) chrome.contextMenus.create({ id, title, contexts: ['tab'] }, () => void chrome.runtime.lastError)
}
chrome.contextMenus.onClicked.addListener(async ({ menuItemId: id }, tab) => {
  if (id !== NEW && id !== ADD) return
  // Chrome opens the panel only at once after his click, so before anything is looked up.
  const opened = chrome.sidePanel.open({ windowId: tab.windowId }).catch(() => {})
  const all = await chrome.tabs.query({ windowId: tab.windowId, highlighted: true })
  // The one he clicked, and with it the others he had chosen, if it is one of them.
  const tabs = (all.some(t => t.id === tab.id) ? all : [tab]).filter(t => /^https?:/.test(t.url)).map(t => ({ kind: 'tab', tab: t.id, title: line(t.title), url: t.url }))
  await chrome.storage.session.set({ hand: { at: Date.now(), window: tab.windowId, tabs, add: id === ADD } })
  await opened
})

chrome.omnibox.setDefaultSuggestion({ description: 'Start a task: <match>%s</match>, without the page you are on' })
const badge = async (text, color, title) => {
  await chrome.action.setBadgeBackgroundColor({ color })
  await chrome.action.setBadgeText({ text })
  await chrome.action.setTitle({ title })
}
chrome.omnibox.onInputEntered.addListener(async text => {
  text = text.trim()
  if (!text) return
  try {
    await reach('task.new', { text, access: 'guard', key: crypto.randomUUID() })
    await badge('✓', '#2e7d32', `Started: ${line(text).slice(0, 80)}`)
    setTimeout(() => badge('', '#2e7d32', 'Bloodline'), 4000)
  } catch (e) {
    // Nothing he wrote is lost: it stands in the box of a new task, with the reason.
    await chrome.storage.session.set({ hand: { at: Date.now(), text, why: line(e.message) } })
    chrome.tabs.create({ url: chrome.runtime.getURL('task.html') })
  }
})
