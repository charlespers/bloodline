import { reading } from '../pages.js'
import { tip } from '../panel/composer.js'
import { call } from '../link.js'
import { cursor, h } from '../panel/dom.js'
import { looked, web } from '../panel/tabs.js'

export const local = u => ['localhost', '127.0.0.1', '[::1]'].includes(u.hostname)
const diagnose = (...args) => import('./diagnose.js').then(m => m.diagnose(...args))
export const share = (...args) => import('./share.js').then(m => m.share(...args))

export function automatic(tab, text) {
  if (!local(new URL(tab.url)) || !/\b(why|debug|diagnose|console|what|how)\b/i.test(text) || !/\b(hang(s|ing)?|frozen|stuck|crash(es|ed|ing)?|blank|not loading|won.t load|debug|console errors?)\b/i.test(text)) return false
  diagnose(tab, text)
  return true
}

export function button(text, onclick) {
  return h('button', { type: 'button', className: 'btn', onclick }, text)
}
export function dialog(title) {
  const changed = c => { if (c.pages) box.close() }
  const box = h('dialog', { className: 'card', 'aria-label': title, onclose() {
    chrome.storage.local.onChanged.removeListener(changed)
    box.remove()
    cursor()
  } })
  chrome.storage.local.onChanged.addListener(changed)
  document.body.append(box)
  box.showModal()
  return box
}

export async function current() {
  const tab = await looked()
  if (!web(tab) || tab.pendingUrl || tab.incognito || tab.discarded) throw Error('Open the page beside the panel first.')
  return tab
}

export async function agents(u, logs = false) {
  const port = Number(u.port || (u.protocol === 'https:' ? 443 : 80))
  const [all, ports] = await Promise.all([
    call('thread.list', {}, { soon: true }),
    local(u) ? call('port.list', { port, logs }, { soon: true }).catch(() => []) : []
  ])
  const addresses = u.hostname === 'localhost' ? ['[::1]', '127.0.0.1'] : [u.hostname]
  const matches = ports.filter(p => p.port === port && ['*', '[::]', '0.0.0.0', ...addresses].includes(p.address))
  const server = matches.length === 1 && matches[0]
  const rank = a => server?.folder && a.folder === server.folder ? (server.agent === a.id ? 3 : 2) :
    server?.root && a.folder === server.root ? 1 : 0
  return { server, all: all.sort((a, b) => rank(b) - rank(a)), rank }
}

export const states = {
  queued: 'It is at work. It gets this as soon as it can take it.',
  waits: 'It can’t be started from here. Write anything in its terminal, and it gets this.',
  hook: 'It has the page and is at it.',
  accepted: 'T3 Code has it. The agent hasn’t said yet that it read it.',
  read: 'It has read the page.',
  expired: 'Not sent. It took nothing for an hour.',
  cancelled: 'Not sent. It was taken back, or you kept your pages to yourself, or the agent moved.',
  unknown: 'Nobody knows whether it arrived. Look there before you send it again.',
  sending: 'On its way.',
}

async function run(action, expected) {
  try {
    const tab = await current()
    if (expected && (expected.id !== tab.id || expected.url !== tab.url)) throw Error('The page changed. Choose it again.')
    if (action === 'translate') tip('Translating in Chrome. The first time it may need to download a language.')
    const { got } = await reading(() => chrome.runtime.sendMessage({ type: 'page.action', tabId: tab.id, action }))
    if (action === 'tables-hover') return tip(got?.ok ? 'On the page, move to a table and choose Copy CSV or Download.' : got?.error || 'Chrome could not read this page.')
    if (got?.retry) return tip(got.error, 'Translate', () => run(action, tab))
    if (!got?.ok) throw Error(got?.error || 'Chrome could not translate this page.')
    tip('Translated. Choose Show original on the page to switch back.')
  } catch (e) { tip(e.message) }
}

/** Only the worker reaches the page, and only the page knows what is under the mouse. */
export async function margin(act) {
  const tab = await looked()
  if (!web(tab) || tab.incognito) return tip('Open a web page beside the panel first.')
  const got = await chrome.runtime.sendMessage({ margin: 'act', tab: tab.id, act }).catch(() => null)
  if (got?.error) tip('Chrome lets nothing into this page. PDFs and Chrome’s own pages are like that.')
}

export const tools = [
  { title: 'Watch something here', key: 'Alt+Shift+W', also: 'tell me when it changes watch price stock sold out status notify', run: () => import('../panel/eye.js').then(m => m.point()) },
  { title: 'Translate page', also: 'language English', run: () => run('translate') },
  { rest: true, title: 'Extract table as CSV', also: 'copy spreadsheet export download', run: () => run('tables-hover') },
  { rest: true, title: 'Diagnose this page', also: 'debug console errors hang slow network', run: () => diagnose() },
  { title: 'Send page to agent', key: 'Alt+Shift+H', also: 'handoff thread selection picture', run: () => share() }
]
