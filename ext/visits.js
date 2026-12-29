// What he read, for his own memory: only once he has turned that on for this Chrome, and only a page that was before his eyes for
// five seconds. The daemon decides what is too private, and he can pause it there. See panel/history.js.
import { reading } from './pages.js'
import { address } from './panel/dom.js'

const LONG = 5000
/** Runs in the page. */
const look = () => ({ text: document.body?.innerText.slice(0, 60_000) || '', password: !!document.querySelector('input[type=password]') })

/** Sends one page. Gives what the daemon says, and `bare` when it took the page but not its text. */
export async function keep(tab, call, more = {}) {
  if (tab.incognito || !/^https?:$/.test(address(tab.url)?.protocol)) return { recorded: false, reason: 'scheme' }
  const { got, pages } = await reading(() => chrome.scripting.executeScript({ target: { tabId: tab.id }, func: look }).then(r => r[0].result))
  // He may have gone on to another page meanwhile, and this text would be kept under the wrong address.
  const after = await chrome.tabs.get(tab.id)
  if (after.url !== tab.url) return { recorded: false, reason: 'gone' }
  const page = { url: tab.url, title: after.title || '', has_password: got.password, ...more }
  const said = await call('history.put', { ...page, text: got.text }, { pages })
  // "Code: 1234" in the text may be a secret or an article about codes. That he was there is still worth keeping.
  if (said.reason !== 'secret') return said
  return { ...(await call('history.put', page, { pages })), bare: true }
}

export function start(call) {
  let on = false
  let timer = 0
  let last = ''
  const seen = async () => {
    const window = await chrome.windows.getLastFocused({ populate: true }).catch(() => null)
    const tab = window?.focused && window.type === 'normal' && window.tabs.find(t => t.active)
    return tab && tab.status === 'complete' ? tab : null
  }
  async function wait() {
    clearTimeout(timer)
    if (!on) return
    const before = await seen()
    if (!before || last === `${before.id} ${before.url}`) return
    clearTimeout(timer)
    timer = setTimeout(async () => {
      const tab = await seen()
      if (!on || tab?.id !== before.id || tab.url !== before.url) return
      last = `${tab.id} ${tab.url}`
      keep(tab, call, { dwell_s: LONG / 1000 }).catch(() => {})
    }, LONG)
  }
  chrome.storage.local.get('visits').then(({ visits }) => ((on = !!visits), wait()))
  chrome.storage.local.onChanged.addListener(c => c.visits && ((on = !!c.visits.newValue), wait()))
  chrome.tabs.onActivated.addListener(wait)
  chrome.windows.onFocusChanged.addListener(wait)
  chrome.tabs.onUpdated.addListener((_, what, tab) => tab.active && (what.url || what.status === 'complete') && wait())
}
