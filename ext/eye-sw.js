// The worker's half of "Tell me when": it takes what he pointed at from the page to the daemon. See eye.js.
import { putBlob } from './sw-page.js'

const FILES = ['page/ui.js', 'eye-read.js', 'eye.js']
/** Starts it in a page. `how`: "here" is what the menu was opened on, "selection" what he marked, and nothing lets him point. */
async function begin(tabId, frameId, how) {
  const target = { tabId, frameIds: [frameId || 0] }
  await chrome.scripting.executeScript({ target, func: how => (globalThis.__blEyeHow = how), args: [how || ''] })
  await chrome.scripting.executeScript({ target, files: FILES })
}
export function start(call) {
  chrome.contextMenus.onClicked.addListener((info, tab) => {
    if (info.menuItemId === 'bl-eye' && tab?.id) begin(tab.id, info.frameId, info.selectionText ? 'selection' : 'here').catch(() => {})
  })
  const does = {
    async propose({ html, part }) {
      const { id } = await putBlob(new TextEncoder().encode(html), 'text/html', 'page.html')
      return call('eye.propose', { page: id, part: part || '' })
    },
    async put({ watch }, from) {
      // Only the page he pointed at, whatever its own process says.
      if (new URL(watch.url).origin !== new URL(from.url).origin) throw new Error('Load this page again, then try once more.')
      return call('eye.put', watch)
    },
    login: ({ id }) => call('eye.set', { id, login: true }),
    drop: ({ id }) => call('eye.drop', { id }),
  }
  chrome.runtime.onMessage.addListener((m, from, answer) => {
    if (typeof m?.eye !== 'string' || from.id !== chrome.runtime.id) return
    const own = from.url?.startsWith(chrome.runtime.getURL(''))
    if (m.eye === 'begin' ? !own : !from.tab || !Object.hasOwn(does, m.eye)) return
    const done = m.eye === 'begin' ? begin(m.tab, 0, '') : from.tab.incognito ? Promise.reject(Error('Pages of a private window aren’t watched.')) : does[m.eye](m, from)
    done.then(ok => answer({ ok: ok ?? {} }), e => answer({ error: e.message || String(e) }))
    return true
  })
}
