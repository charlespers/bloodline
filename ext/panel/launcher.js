// The desktop's launcher shows his tabs and the pages from before, and he picks one there: src/workspace/parts/desk/launcher.rs asks,
// and each open page of ours answers for its Chrome. What goes there is shown to him and kept nowhere.
import { call, onChange, watch } from '../link.js'
import { WORDS, reading } from '../pages.js'
import { line } from './dom.js'
import * as tabs from './tabs.js'

const MOST = 300
const me = crypto.randomUUID()
const item = (key, { title, url }) => ({ key, title: line(title || '') || url, url })

/** Chrome may not bring a window forward by itself on Wayland, and its title changes only a moment later. */
async function front() {
  for (let i = 0; i < 10; i++) {
    const { title, url } = (await tabs.looked()) || {}
    if (await call('desk.front', { title: title || url || '' }).catch(() => true)) return
    await new Promise(done => setTimeout(done, 100))
  }
}
/** `go(task)` shows a task, `start(words)` begins one, as if he had done it in this page. `column`: the one he would see it in. */
export function launcher({ go, start, column }) {
  const can = {
    who: () => ({ column }),
    tabs: async () => (await chrome.tabs.query({})).filter(t => tabs.web(t) && !t.incognito).sort((a, b) => (b.lastAccessed || 0) - (a.lastAccessed || 0)).slice(0, MOST).map(t => item(t.id, t)),
    past: async () => (await chrome.history.search({ text: '', startTime: 0, maxResults: MOST })).filter(tabs.web).map(p => item(p.url, p)),
    tab: async id => (await tabs.go(await chrome.tabs.get(id)), await front()),
    page: async url => (await tabs.visit(url), await front()),
    task: id => go({ id }),
    start,
  }
  onChange(async m => {
    if (m.scope !== 'launcher' || !Object.hasOwn(can, m.live?.want) || (m.live.to && m.live.to !== me)) return
    const { id, want, arg } = m.live
    let said
    try {
      // Off means off, here too.
      said = { got: (want === 'tabs' || want === 'past' ? (await reading(() => can[want](arg))).got : await can[want](arg)) ?? null }
    } catch (e) {
      said = { error: e.message === WORDS ? 'You disconnected your pages, so they don’t show here either. In a terminal: bloodline pages on' : e.message }
    }
    call('launcher.here', { id, from: me, ...said }).catch(() => {})
  })
  watch('launcher').catch(() => {})
}
