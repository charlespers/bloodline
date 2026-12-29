import { call } from '../link.js'
import { number, reading, WORDS } from '../pages.js'
import { deliver } from './share.js'
import { page } from '../panel/commands.js'
import { again, choice, tip } from '../panel/composer.js'
import { h, line } from '../panel/dom.js'
import { APPS, tool } from '../panel/state.js'
import { agents, button, current, dialog, local } from './tools.js'

const question = 'Why is this page stuck? Name the file and line if known. Use only this report.'

// In the isolated world. No request bodies, headers, form fields or frames.
async function inspect(url) {
  if (location.href !== url) return
  const lines = []
  for (const el of document.querySelectorAll('vite-error-overlay,nextjs-portal,#webpack-dev-server-client-overlay,#react-error-overlay')) {
    const root = el.shadowRoot || el.contentDocument?.body || el
    const text = root.querySelector('.message-body,[data-nextjs-dialog-body]') || root
    lines.push('Error overlay: ' + (text.innerText || text.textContent).slice(0, 1200))
    if (root.querySelector('.file')) lines.push(root.querySelector('.file').textContent.slice(0, 200))
    if (lines.length > 4) break
  }
  for (const r of performance.getEntriesByType('resource').filter(r => r.responseStatus >= 400).slice(-10)) {
    const u = URL.parse(r.name)
    if (u?.origin === location.origin) lines.push('HTTP ' + r.responseStatus + ': ' + u.pathname)
  }
  const obs = new PerformanceObserver(() => {})
  obs.observe({ type: 'longtask', buffered: true })
  const times = obs.takeRecords().map(t => Math.round(t.duration))
  obs.disconnect()
  if (times.length) lines.push('Busy main thread: ' + times.sort((a, b) => b - a).slice(0, 5).join(', ') + ' ms')
  return lines
}

async function evidence(tab) {
  const target = { tabId: tab.id }, args = [tab.url]
  const read = () => Promise.all([
    chrome.scripting.executeScript({ target, args, func: inspect }),
    chrome.scripting.executeScript({ target, args, world: 'MAIN', func: url => {
      if (location.href !== url) return
      return [window[Symbol.for('bloodline.localErrors')]?.slice(-40), window[Symbol.for('bloodline.localRequests')]]
    } })
  ])
  const results = await Promise.race([read(), new Promise(done => setTimeout(done, 1500))])
  if (!results) return ['The page did not answer in 1.5 seconds. Its main thread may be blocked.']
  const [[a], [b]] = results
  if (!a?.result || a.documentId !== b?.documentId) throw Error('The page changed. Check again.')
  const [errors, requests] = b.result || []
  const rows = [errors, requests].flatMap(items => Array.isArray(items) ? items.slice(-40).reverse() : [])
    .filter(e => typeof e?.message === 'string').map(e =>
    (typeof e.source === 'string' && e.source ? e.source + ' — ' : '') +
    (e.kind === 'pending' ? 'Still pending (' + Math.max(0, Math.floor(Date.now()/1000-e.at)) + ' s)' : String(e.kind)) + ': ' + e.message)
  if (local(new URL(tab.url)) && !errors) rows.push('No console log. Reload the page to catch startup errors.')
  return [...rows, ...a.result]
}

// Even the local buffer is in the page's world. Clean it again here.
function clean(row) {
  return String(row).split(/\r?\n/).filter(s =>
    !/authorization|cookie|bearer|password|token|secret|api[-_]?key|headers?:/i.test(s)
  ).map(s => line(s.replace(/(?:\w+:)?\/\/\S+/gi, '[address]').replace(/[?#]\S+/g, '').replace(/\b[\w-]{25,}\b/g, '…'))).filter(Boolean).join('\n').slice(0,1200)
}

export async function diagnose(expected, text = question) {
  const box = dialog('Diagnose this page')
  const close = button('Close', () => box.close())
  try {
    const tab = await current()
    if (expected && (expected.tab !== tab.id || expected.url !== tab.url)) throw Error('The tab changed. Check again.')
    const u = new URL(tab.url)
    const here = u.origin + clean(u.pathname)
    if (!local(u)) {
      const allowed = await new Promise(done => {
        box.addEventListener('close', () => done(false))
        box.append(h('p', {}, 'Check errors and timing on ' + u.origin + ' just this once? No earlier console log is available.'),
        button('Check this page', () => done(true)), close)
      })
      if (!allowed || !box.open) return
    }
    box.replaceChildren('Checking ' + here, close)
    const { got: [rows, { server, all, rank }], pages } = await reading(() => Promise.all([evidence(tab), agents(u, true)]))
    if (!box.open) return
    const log = (server?.errors || []).map(s => 'Server: ' + s)
    const details = [...new Set([...rows, ...log].map(clean).filter(Boolean))]
    const report = [here, ...details].join('\n').slice(0, 5500).toWellFormed()
    const plan = choice()
    const name = { claude: 'Claude', codex: 'Codex', ollama: 'Ollama', lmstudio: 'LM Studio' }[tool(plan.engine)]
    const acts = h('div', {className: 'acts'}, close)
    const note = h('p', { className: 'now', role: 'status' },
      'Nothing sent. Check for private details. The answer and agent’s chat may keep them. ' +
      'Ask starts a read-only task. Send uses the agent’s own permissions.')
    const send = async f => {
      for (const b of acts.children) b.disabled = true
      try {
        if (pages !== await number()) throw Error(WORDS)
        await f()
      } catch (e) { note.textContent = e.message + ' Check before trying again.' }
      close.disabled = false
    }
    if (name) acts.prepend(button('Ask ' + name, () => send(async () => {
      const task = await call('thread.diagnose', { ...plan, text, report, pages }, { pages })
      box.close()
      page.go(task)
    })))
    const match = all.find(a => rank(a) && ['t3', 'claude', 'codex'].includes(a.source))
    if (match) acts.prepend(button('Send to ' + ({ claude: 'Claude Code', codex: 'Codex' }[match.source] || APPS.t3) + (match.title === match.id ? '' : ': ' + line(match.title)), () =>
      send(() => deliver(box, note, match, text, report, pages))))
    const title = details.some(r => r.includes('Uncaught')) ? 'A script stopped with an error' :
      details.length ? 'What the page and server reported' : 'No errors found. Try the failing step again.'
    box.replaceChildren(h('h3', {}, title),
      h('div', {className: 'found'}, h('p', {}, text), h('pre', {className: 'words'}, report),
        local(u) && !log.length && h('p',{className: 'now'},'No server errors available. Redirect server output to a .log file to see errors here.')),
      note, acts)
    close.focus()
  } catch (e) {
    box.close()
    if (expected) again(text)
    tip(e.message)
  }
}
