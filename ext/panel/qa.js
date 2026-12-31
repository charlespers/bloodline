// The address is his choice. Never visit one supplied by a finding.
import { call } from '../link.js'
import { number, reading, WORDS } from '../pages.js'
import { agents, current, local, states } from '../page/tools.js'
import { load } from './blobs.js'
import { exact, h, keyed, line, steady } from './dom.js'
import { S, touch } from './state.js'

// Let Chrome save our blob links. The panel normally opens links in a tab.
const download = name => ({ download: name, onclick: e => e.stopPropagation() })

export function open(root) {
  const field = h('input', { className: 'own', placeholder: 'localhost:3000', 'aria-label': 'App address',
    autocomplete: 'off', spellcheck: false, onkeydown(e) { if (e.key === 'Enter') start.click() } })
  const start = h('button', { className: 'btn go', onclick: () => run() }, 'Check app')
  const note = h('p', { className: 'now', role: 'status' })
  const results = h('div')
  const yes = h('div', { className: 'acts' })
  const tried = h('details', { className: 'steps', hidden: true })
  const save = h('a', { hidden: true, ...download('check.spec.mjs'), className: 'btn', style: 'text-decoration: none' }, 'Save Playwright test')
  const actions = h('div', { className: 'acts' }, start, save)
  const intro = h('p', { className: 'now' }, 'For an app on your computer. It is opened twice without your sign-ins, 1,200 and 400 px wide, and its buttons and empty fields are tried. Nothing is posted, but a button can still change your test data.')
  root.replaceChildren(h('section', { className: 'said' }, h('p', {}, field), intro, actions), note, yes, tried, results)
  let ended = false, rows = [], pending = false
  reading(current).then(({ got }) => {
    const u = new URL(got.url)
    if (!ended && !field.value && local(u) && !u.username && !u.password) field.value = u.origin + u.pathname
  }).catch(() => {})

  const card = steady(r => r.picture, r => {
    const image = h('img', { alt: 'Page on the second visit' })
    const steps = h('details', { className: 'steps' }, h('summary', {}, 'Steps and picture'),
      h('ol', {}, r.steps.map(step => h('li', {}, exact(step)))), h('a', { ...download('check.jpg'), title: 'Save full picture' }, image))
    steps.addEventListener('toggle', async () => {
      const src = await load(r.picture)
      if (!src) image.replaceWith('Picture unavailable.')
      else if (image.isConnected) {
        image.src = src
        image.parentNode.href = src
        steps.append(handoff(r))
      } else URL.revokeObjectURL(src)
    }, { once: true })
    return h('article', { className: 'card said' },
      h('div', { className: 'from' }, r.width + ' px'),
      h('h3', {}, exact(r.what), h('small', {}, exact(r.where))),
      r.source && h('p', {}, h('code', {}, exact(r.source))),
      steps)
  })
  function clear() {
    if (!save.hidden) URL.revokeObjectURL(save.href)
    save.hidden = tried.hidden = true
    tried.replaceChildren()
    yes.replaceChildren()
    root.querySelector('#down')?.remove()
    for (const img of results.querySelectorAll('img[src]')) URL.revokeObjectURL(img.src)
    rows = []
    touch()
  }
  field.oninput = () => {
    clear()
    note.textContent = ''
    start.textContent = 'Check app'
  }
  async function run(press) {
    if (pending) return
    const url = field.value.trim()
    if (!url) {
      note.textContent = 'Enter an address first.'
      return field.focus()
    }
    pending = field.disabled = start.disabled = true
    clear()
    note.className = 'now'
    note.textContent = 'Trying both widths and repeating problems from a clean start…'
    try {
      const pages = await number()
      const report = await call('qa.check', { url, pages, ...(press && { press }) }, { pages })
      if (pages !== await number()) throw Error(WORDS)
      if (ended) return
      rows = report.paths.flatMap(path => path.findings.map(f => ({ ...f, width: path.width, pages, url: report.url, press,
        steps: ['Open ' + report.url, ...path.steps.slice(0, f.after).map(s => s.say)] })))
      const stopped = report.paths.reduce((n, p) => n + p.blocked, 0)
      note.textContent = (rows.length ? rows.length === 1 ? 'One problem, seen twice.' : rows.length + ' problems, each seen twice.' : report.looked ? 'Nothing wrong at first sight.' : 'Nothing wrong found on the paths it tried.') +
        (stopped ? ' It tried to send something or to reach another site ' + (stopped === 1 ? 'once' : stopped + ' times') + ', which was stopped. Some parts may not work.' : '')
      // A GET can order something, so this one is his to allow.
      if (report.looked) note.append(' This isn’t on your computer, so nothing was pressed or typed.'), yes.append(h('button', { type: 'button', className: 'btn', onclick: () => run(new URL(report.url).origin) }, `Press buttons on ${new URL(report.url).host} too`))
      save.href = URL.createObjectURL(new Blob([report.spec], { type: 'text/javascript' }))
      tried.replaceChildren(h('summary', {}, 'Paths tried'), ...report.paths.flatMap(p => [
        h('b', {}, p.width + ' px'), h('ol', {}, h('li', {}, 'Open ', exact(report.url)),
          p.steps.map(step => h('li', {}, exact(step.say))))
      ]))
      save.hidden = tried.hidden = report.looked
      start.textContent = 'Check again'
      touch()
    } catch (e) {
      note.className = 'now bad'
      note.textContent = line(e.message)
    } finally { pending = field.disabled = start.disabled = false }
  }
  const changed = c => {
    if (!c.pages) return
    field.value = ''
    clear()
    note.textContent = 'Page access changed. Choose the address again.'
  }
  chrome.storage.local.onChanged.addListener(changed)
  return {
    draw() {
      keyed(results, rows, r => r, card)
      for (const row of rows) row.follow?.()
    },
    end() { ended = true; clear(); chrome.storage.local.onChanged.removeListener(changed) }
  }
}

// The port suggests the recipient, never the page. Only the instruction below
// goes in as his words. thread.page marks everything else as untrusted.
function handoff(r) {
  const box = h('div', { className: 'said' })
  const note = h('p', { role: 'status' })
  const dest = h('select', { className: 'own', 'aria-label': 'Send finding to' })
  const send = h('button', { className: 'btn', onclick: deliver }, 'Send and check again')
  const text = 'Fix the reported problem in this app. Tell me when you finish.'
  const u = new URL(r.url)
  const data = [r.width + ' px', r.what, r.where, r.source, ...r.steps].filter(Boolean).join('\n')
  let choices, server
  async function choose() {
    try {
      const match = await agents(u)
      server = match.server
      choices = match.all.filter(t => ['claude', 'codex', 't3'].includes(t.source))
      if (!choices.length) throw Error('No thread found. Start the agent and try again.')
      dest.replaceChildren(...choices.map(t => h('option', { value: t.id },
        [t.source, line(t.title), match.rank(t) === 3 ? 'runs this app' : match.rank(t) ? 'same project' : ''].filter(Boolean).join(' · '))))
      const change = () => {
        const to = choices.find(t => t.id === dest.value)
        note.replaceChildren(...exact(to.folder + ' · ' + to.id))
      }
      dest.onchange = change
      change()
      box.replaceChildren(h('p', {}, dest), note, h('p', {}, text),
        h('p', {}, 'This sends the finding, steps and picture. It can start the agent. Stay here to check after its turn.'), send)
    } catch (e) { note.textContent = line(e.message) }
  }
  async function deliver() {
    if (send.disabled) return
    const { id, folder } = choices.find(t => t.id === dest.value)
    send.disabled = dest.disabled = true
    try {
      if (r.pages !== await number() || !box.isConnected) throw Error(WORDS)
      const { receipt } = await call('thread.page', { id, folder, text, data, picture: r.picture, pages: r.pages }, { pages: r.pages })
      const cancel = h('button', { className: 'btn', onclick: () =>
        call('thread.page', { id, cancel: receipt }).catch(e => { note.textContent = line(e.message) }) }, 'Take it back')
      box.replaceChildren(h('b', {}, 'To ' + line(id)), note, cancel)
      r.follow = () => {
        const t = S.threads.get(id)
        const status = t?.delivery?.receipt === receipt ? t.delivery.status : 'unknown'
        const message = S.on ? states[status] : 'Disconnected. Check the thread.'
        if (note.textContent !== message) note.textContent = message
        cancel.hidden = !['queued', 'waits'].includes(status)
        if (!S.on || status !== 'read' || t.state !== 'done') return
        delete r.follow
        again()
      }
      touch()
    } catch (e) {
      note.textContent = line(e.message)
      send.disabled = dest.disabled = false
    }
  }
  async function again() {
    note.textContent = 'The turn ended. Checking again…'
    try {
      if (local(u)) {
        const now = (await agents(u)).server
        if (!server?.pid || server.pid !== now?.pid || server.folder !== now.folder)
          throw Error('Could not confirm the same server. Check the address and try again.')
      }
      if (!box.isConnected || r.pages !== await number()) return
      const { paths } = await call('qa.check', { url: r.url, pages: r.pages, ...(r.press && { press: r.press }) }, { pages: r.pages })
      const path = paths.find(p => p.width === r.width)
      const same = paths.some(p => p.findings.some(f => f.kind === r.kind && (f.where === r.where || f.what === r.what)))
      const retraced = r.steps.slice(1).every((step, i) => path.steps[i]?.say === step)
      note.textContent = same ? 'A similar problem still repeats. Check again for fresh pictures.'
        : !retraced || path.blocked || path.findings.length ? 'The path changed or was blocked. Check again to review it.'
        : 'Retried these steps. The problem did not repeat.'
    } catch (e) { note.textContent = line(e.message) }
  }
  box.append(note, h('button', { className: 'btn', onclick: choose }, 'Give to a thread'))
  return box
}
