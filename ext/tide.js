// A tab stays in Chrome until its copy is on disk. A stopped worker never resumes a close.
import { reach } from './groups.js'
import { onChange, onState } from './link.js'
import { isOff, number, reading } from './pages.js'

/** What he chose in this Chrome, as with recording what he reads. { away, hours, once } */
const settings = async () => (await chrome.storage.local.get('tide')).tide || {}
const alarm = 'tide'
const web = t => !t.incognito && /^https?:\/\//.test(t.url) && !t.pendingUrl && t.status === 'complete'
const plain = t => web(t) && !t.pinned && !t.audible && !t.frozen && t.autoDiscardable &&
  t.groupId === -1 && t.splitViewId === -1
const idle = (t, before) => !t.discarded && plain(t) && !t.active && !t.highlighted && t.lastAccessed <= before

// Runs inside the top document. Never copy a field, or assume we can see inside a frame.
// A missing marker means we weren't here when the document was created.
function inspect(url, before, capture) {
  const fresh = capture === 'fresh'
  if ((fresh || capture === 'second') && (globalThis.__blUsed || scrollX || scrollY || history.length > 1 || performance.now() > 3000)) return
  if (location.href !== url || document.hidden === fresh || !globalThis.__blQuiet || __blQuiet > before ||
      document.designMode === 'on' || document.contentType !== 'text/html' || frames.length || document.pictureInPictureElement) return
  const safe = root => {
    if (root.querySelector('iframe,frame,embed,object,canvas,[contenteditable],[role=textbox],input[type=password]')) return false
    for (const e of root.querySelectorAll('input,textarea,select,audio,video')) {
      if (e instanceof HTMLMediaElement) {
        // One he stopped in the middle would begin anew.
        if (!e.paused || e.srcObject || e.currentTime > 5 && !e.ended) return false
      } else if (e instanceof HTMLSelectElement) {
        // Where the page names none, Chrome shows the first.
        if ([...e.options].some((o, i) => o.selected !== o.defaultSelected && (i || e.multiple))) return false
      } else if (/^(checkbox|radio)$/.test(e.type) ? e.checked !== e.defaultChecked :
        !/^(hidden|button|reset|submit|image)$/.test(e.type) && e.value) return false
    }
    for (const e of root.querySelectorAll('*')) {
      // Chrome throws for a drawing or a formula, and neither can have one.
      const shadow = e instanceof HTMLElement && chrome.dom.openOrClosedShadowRoot(e)
      if (shadow && !safe(shadow)) return false
    }
    return true
  }
  if (!safe(document)) return
  const text = capture && document.body.innerText
  if (typeof capture === 'string' && text.length > 60000) return
  return { x: scrollX, y: scrollY, seen: __blQuiet / 1000, ...(capture && { text: text.slice(0, 60000) }) }
}

async function probe(tab, before, capture) {
  const script = chrome.scripting.executeScript({ target: { tabId: tab.id }, func: inspect, args: [tab.url, before, capture], injectImmediately: true })
  const results = await Promise.race([script, new Promise(done => setTimeout(done, 1500))])
  return results?.[0]
}

// Do not finish a close across Forget, a settings change or a lost connection.
let epoch = 0
onChange(m => { if (m.kind === 'forgot') epoch++ })
onState(({ on }) => { if (!on) epoch++ })
chrome.storage.local.onChanged.addListener(c => { if (c.pages || c.tide) { epoch++; plan().catch(() => {}) } })

async function allowed(url) {
  const ok = await reach('memory.privacy.check', { url })
  return ok.allowed && ok.snapshot_allowed && ok.scrubbed_url === url
}
async function put(tab, before) {
  const started = epoch
  const { url, title, id } = tab
  const { got, pages } = await reading(async () => {
    if (await allowed(url)) return probe(tab, before, true)
  })
  const copy = got?.result
  if (epoch !== started || !copy?.text || !got.documentId) return false
  const saved = await reach('tide.save', { url, title, document: got.documentId, ...copy, pages }, { pages })
  if (!saved?.id || pages !== await number()) return false
  // Check again after the slow part: same document, no edit, no visit, same place.
  const again = await probe(tab, before, false)
  if (again?.documentId !== got.documentId || again.result?.seen !== copy.seen || again.result.x !== copy.x || again.result.y !== copy.y) return false
  const now = await chrome.tabs.get(id)
  if (epoch !== started || !idle(now, before) || now.url !== url || now.lastAccessed !== tab.lastAccessed || now.title !== title) return false
  await chrome.tabs.remove(id)
  return true
}

async function check() {
  const config = await settings()
  if (!config.away || await isOff()) return 0
  const before = Date.now() - config.hours * 3600000
  const tabs = await chrome.tabs.query({ windowType: 'normal', active: false })
  const started = epoch
  let count = 0
  for (const t of tabs.filter(t => idle(t, before)).sort((a, b) => a.lastAccessed - b.lastAccessed)) {
    if (started !== epoch) break
    if (await put(t, before).catch(() => false)) count++
  }
  return count
}
let busy
const sweep = () => busy ??= check().finally(() => { busy = null })

/** Nothing runs, and the daemon isn't asked, until he turns it on. */
async function plan() {
  if (!(await settings()).away || await isOff()) return chrome.alarms.clear(alarm)
  if (!await chrome.alarms.get(alarm)) await chrome.alarms.create(alarm, { periodInMinutes: 15 })
}
chrome.alarms.onAlarm.addListener(({ name }) => { if (name === alarm) sweep().catch(() => {}) })
plan().catch(() => {})

// Keep the shelf copy even after success. A restored page can be a redirect, an error, or lost in a crash.
async function restore(id) {
  const { url, x, y } = await reach('tide.get', { id })
  if (!/^https?:\/\//.test(url)) throw new Error('Not a web address.')
  const tab = await chrome.tabs.create({ url })
  fresh.delete(tab.id)
  const done = () => {
    clearTimeout(timer)
    chrome.tabs.onUpdated.removeListener(loaded)
  }
  const loaded = (id, what, now) => {
    if (id !== tab.id || now.status !== 'complete') return
    done()
    if (now.url !== url || !now.active) return
    chrome.scripting.executeScript({ target: { tabId: id }, args: [url, x, y], func: (url, x, y) => {
      // A lazy article may not be tall enough at load. Stop as soon as he takes over.
      const observer = new ResizeObserver(() => {
        if (document.scrollingElement?.scrollHeight >= y + innerHeight) move()
      })
      const timer = setTimeout(move, 5000)
      function move() {
        clearTimeout(timer)
        observer.disconnect()
        if (location.href === url && !globalThis.__blUsed && !document.hidden && !scrollY && !scrollX)
          scrollTo({ left: x, top: y, behavior: 'instant' })
      }
      observer.observe(document.documentElement)
    } }).catch(() => {})
  }
  const timer = setTimeout(done, 30000)
  chrome.tabs.onUpdated.addListener(loaded)
  loaded(tab.id, {}, await chrome.tabs.get(tab.id))
}
chrome.runtime.onMessage.addListener((m, from, answer) => {
  if (!m.tide || from.id !== chrome.runtime.id || !from.url?.startsWith(chrome.runtime.getURL('task.html'))) return
  const action = m.tide === 'check' ? sweep() : restore(m.tide)
  action.then(count => answer({ count }), e => answer({ error: e.message }))
  return true
})

// Only a new foreground tab, never a navigation in a tab he already had. Don't
// cross windows, close a different edition, or interrupt somebody using the page.
const fresh = new Set()
chrome.tabs.onCreated.addListener(t => { if (t.active && !t.incognito) fresh.add(t.id) })
chrome.tabs.onRemoved.addListener(id => fresh.delete(id))
chrome.tabs.onUpdated.addListener((id, change, t) => {
  if (!fresh.has(id) || change.status !== 'complete' || /^(chrome:\/\/newtab|about:blank)/.test(t.url)) return
  fresh.delete(id)
  if (t.active && !t.discarded && plain(t)) twice(t).catch(() => {})
})
async function twice(tab) {
  if (!(await settings()).once) return
  const { id, windowId, url, title } = tab
  const same = t => t.url === url && t.title === title && t.windowId === windowId
  const free = t => same(t) && idle(t, Date.now())
  const old = (await chrome.tabs.query({ windowId, windowType: 'normal' })).find(free)
  if (!old) return
  const started = epoch
  if (!await allowed(url)) return
  const { got: [a, b] } = await reading(() => Promise.all([probe(old, Date.now(), 'old'), probe(tab, Date.now(), 'fresh')]))
  if (!a?.result?.text || a.result.text !== b?.result?.text) return
  const [first, now] = await Promise.all([chrome.tabs.get(old.id), chrome.tabs.get(id)])
  if (started !== epoch || !free(first) || !now.active || !same(now) || !plain(now)) return
  await chrome.tabs.update(old.id, { active: true })
  const after = await probe(tab, Date.now(), 'second')
  if (after?.documentId !== b.documentId || after.result?.text !== a.result.text) return
  const [there, other] = await Promise.all([chrome.tabs.get(old.id), chrome.tabs.get(id)])
  if (epoch === started && there.active && same(there) && free(other)) await chrome.tabs.remove(id)
}
