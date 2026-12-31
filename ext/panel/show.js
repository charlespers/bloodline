// A job he shows once. His clicks become steps, and from then on it runs by its name in a browser of its own. What it would send waits for his yes.
import { call, onState } from '../link.js'
import { number } from '../pages.js'
import { controls } from '../show.js'
import { put } from './blobs.js'
import { card } from './card.js'
import { page } from './commands.js'
import { tip } from './composer.js'
import { address, exact, h, keyed, line } from './dom.js'
import { act, begin, part, say, still } from './know.js'
import { row } from './list.js'
import { onForgotten, open as questions } from './state.js'
import { looked, web } from './tabs.js'

// A recording ends when his pages are no longer ours to look at.
let cancel = null
onForgotten(() => cancel?.())
chrome.storage.local.onChanged.addListener(c => c.pages && cancel?.())
onState(({ on }) => on || cancel?.())

const LOST = 'The recording ended, because the panel lost the page. Nothing was kept.'
const PRESS = /^(click|link|submit)$/
const step = s => h('li', {}, PRESS.test(s.kind) ? 'Press ' : 'Fill in ', exact(s.label), s.row && [' in the row ', exact(s.row)])
const slug = s => s.toLowerCase().replace(/[^a-z0-9]+/g, '_').replace(/^[^a-z]+|_+$/g, '').slice(0, 35) || 'field'
const when = at => new Date(at * 1000).toLocaleString([], { weekday: 'short', day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit' })
/** Rows as they are copied from a sheet. Where its headings name the fields they say which is which, and other columns are left out. */
export function table(text, fields) {
  const rows = text.split('\n').map(l => l.replace(/\r$/, '')).filter(l => l.trim()).map(l => l.split('\t').map(c => c.trim()))
  const at = fields.map(f => rows[0]?.findIndex(c => slug(c) === slug(f.label) || slug(c) === f.input))
  if (at.every(i => i >= 0)) return rows.slice(1).map(r => at.map(i => r[i] || ''))
  return rows
}

export function open(root, id, me) {
  let view
  let drawn = null
  let asking = null
  const go = next => {
    cancel = null
    view = next
    root.scrollTop = 0
    me.load?.()
  }

  // ---- all of them
  function home(why = '') {
    let all = []
    const rows = h('div')
    const had = part('Your jobs', null, rows)
    const job = still(j => JSON.stringify(j), j => h('div', { 'data-job': j.name }, row({ title: exact(j.name), right: j.running ? 'Running' : j.due ? when(j.due) : '', small: line(j.status || address(j.url)?.host), onclick: () => go(one(j.name)) })))
    return {
      node: h('div', {}, why && h('p', { className: 'bad', role: 'alert' }, why), h('p', { className: 'sum' }, 'Show a job once'),
        h('p', { className: 'dim' }, 'Open the page it starts on beside this panel and press Record. Then do the job in that tab as always. What you send there is really sent.'),
        h('div', { className: 'acts' }, act('Record', record, { kind: 'btn go' })),
        h('p', { className: 'dim' }, 'After that it runs by its name, in a browser of its own that isn’t signed in, and asks you before it sends. It keeps what buttons and fields are called, not what you type.'), had),
      load: async () => (all = await call('show.list')),
      draw() {
        had.hidden = !all.length
        keyed(rows, all, j => j.name, job)
      },
    }
  }

  // ---- one of them
  function one(name) {
    const node = h('div')
    let job
    let paint
    async function build() {
      const fields = job.steps.filter(s => s.input)
      const file = fields.some(s => s.kind === 'file')
      const input = fields.map(s => h('input', { className: 'own', name: s.input, type: /^(number|email|date|file)$/.test(s.kind) ? s.kind : 'text', autocomplete: 'off', dir: 'auto', placeholder: s.kind === 'select' ? 'As it is called in the list there' : '', onkeydown: e => e.key === 'Enter' && !e.isComposing && (e.preventDefault(), run.click()) }))
      const names = fields.map(s => line(s.label)).join(', ')
      const pasted = h('textarea', { className: 'own', rows: 4, 'aria-label': 'Rows', dir: 'auto' })
      const many = fields.length > 0 && !file && h('details', {}, h('summary', {}, 'For several at once'),
        h('p', { className: 'dim' }, `Copy up to 10 rows from a sheet and paste them here, with their headings or in this order: ${names}. One question covers all of them, and shows each.`), pasted)
      async function rows() {
        const all = many?.open && pasted.value.trim() ? table(pasted.value, fields) : [input.map(i => i.value)]
        if (all.some(r => r.length !== fields.length || r.some(v => !v))) throw Error(`Fill in ${all.length > 1 ? 'every row' : 'every field'}: ${names}.`)
        for (const [i, f] of input.entries()) {
          if (f.type !== 'file') continue
          const [got] = f.files
          if (!got || got.size > 16 << 20) throw Error('Choose a file of up to 16 MB.')
          all[0][i] = await put('application/octet-stream', got.name, new Uint8Array(await got.arrayBuffer()))
        }
        return all.map(r => Object.fromEntries(fields.map((s, i) => [s.input, s.kind === 'number' ? Number(r[i]) : r[i]])))
      }
      const run = act('Run', async () => call('show.run', { name, rows: await rows() }), { kind: 'btn go' })
      const stop = act('Stop', () => call('show.stop', { name, run: job.run }), { kind: 'btn' })
      const status = h('p', { role: 'status', dir: 'auto' })
      const hour = h('input', { className: 'own', placeholder: 'Every weekday at 9', 'aria-label': 'When', value: job.schedule || '' })
      const next = h('p', { className: 'dim', dir: 'auto' })
      const off = act('Take it off', () => call('show.schedule', { name, schedule: '' }), { kind: 'btn' })
      const clock = !file && h('details', {}, h('summary', {}, 'On a schedule'), next,
        h('p', { className: 'dim' }, 'It runs with what is filled in above, which is kept on this computer. What it would send waits for your yes.'),
        h('div', { className: 'line' }, hour, act('Set', async () => {
          if (!hour.value.trim()) return hour.focus()
          await call('show.schedule', { name, schedule: hour.value, rows: await rows() })
        }, { kind: 'btn' })), h('div', { className: 'acts' }, off))
      const share = act('', () => call('show.share', { name, shared: !job.shared }), { kind: 'btn' })
      const agents = !file && h('details', {}, h('summary', {}, 'For your agents'),
        h('p', { className: 'dim' }, 'They see its name and its fields, and can ask to start it with values of theirs. You say yes to that first, and again before it sends. An agent that is open already sees it after a restart.'), h('div', { className: 'acts' }, share))
      const drop = act('Delete', async () => {
        const { url, steps } = job
        await call('show.drop', { name })
        go(home())
        tip(`${name} is deleted.`, 'Undo', () => call('show.save', { name, url, steps }).catch(e => tip(e.message)))
      }, { kind: 'btn' })
      const form = h('div', {}, fields.map((s, i) => h('label', { className: 'field' }, exact(s.label), input[i])), many, h('div', { className: 'acts' }, run), clock, agents)
      node.replaceChildren(h('p', { className: 'sum' }, '/' + name), status, h('div', { className: 'acts' }, stop), form,
        part('What it does', null, h('p', { className: 'dim', dir: 'auto' }, 'On ', exact(job.url)), h('ol', {}, job.steps.map(step))), h('div', { className: 'acts' }, act('All jobs', () => go(home()), { kind: 'btn' }), drop))
      paint = () => {
        say(status, line(job.status || 'Looking whether it can run without your sign-in'))
        stop.hidden = !(form.hidden = !!job.run)
        off.hidden = !job.schedule
        say(next, !job.schedule ? 'Not set.' : `${line(job.schedule)}. ${job.due ? `Next: ${when(job.due)}` : 'It has ended'}. With ${job.rows.map(r => Object.values(r).join(', ')).join(' · ') || 'nothing to fill in'}.`)
        say(share, job.shared ? 'Stop that' : 'Let them ask for it')
        node.querySelectorAll('li').forEach((li, i) => li.replaceChildren(...step(job.steps[i]).childNodes))
      }
    }
    return {
      node, name,
      async load() {
        try {
          job = await call('show.get', { name })
        } catch (e) {
          if (e.code !== 'missing') throw e
          return go(home('This job isn’t here any more.'))
        }
        if (!paint) await build()
      },
      draw: () => paint?.(),
    }
  }

  // ---- while he does it
  async function record() {
    root.querySelector('[role=alert]')?.remove()
    const pages = await number()
    const tab = await looked()
    if (!web(tab) || tab.pendingUrl || tab.incognito) throw Error('Open the page it starts on beside this panel first.')
    const u = new URL(tab.url)
    if (u.search || u.hash || u.username || u.password || /\d{4,}|token|secret|password|code/i.test(u.pathname)) throw Error('Start on a page with a plain address: without “?”, “#” or a long number in it.')
    if (u.protocol !== 'https:' && !['localhost', '127.0.0.1'].includes(u.hostname)) throw Error('Start on a page whose address begins with https.')
    if ((await call('agents.state', {}, { pages, soon: true })).paused) throw Error('Agents are paused. Let them work again first.')
    if ((await call('site.list')).includes(u.origin)) throw Error('You blocked this site for agents.')
    const steps = []
    const list = h('ol')
    const status = h('p', { role: 'status' }, 'Connecting')
    let port
    let turn = 0
    const end = () => {
      turn++
      port?.disconnect()
      cancel = null
      chrome.tabs.onUpdated.removeListener(changed)
      chrome.tabs.onRemoved.removeListener(removed)
    }
    const discard = why => (end(), go(home(why)))
    const removed = id => id === tab.id && discard('The tab was closed, so nothing was kept.')
    const changed = (id, info) => {
      if (id !== tab.id) return
      if (info.url && URL.parse(info.url)?.origin !== u.origin) return discard('It went to another site. A job stays on one, so nothing was kept.')
      if (info.status === 'loading') status.textContent = 'Waiting for the next page'
      if (info.status === 'complete') attach()
    }
    async function attach() {
      const mine = ++turn
      port?.disconnect()
      try {
        const key = crypto.randomUUID()
        const [top] = await chrome.scripting.executeScript({ target: { tabId: tab.id }, func: controls, args: [{ origin: u.origin, record: key }] })
        if (mine !== turn) return
        if (!top || top.result?.error) throw Error(top?.result?.error || 'The page did not answer.')
        port = chrome.tabs.connect(tab.id, { documentId: top.documentId, name: key })
        port.onDisconnect.addListener(() => {
          void chrome.runtime.lastError
          if (mine === turn) status.textContent = 'Waiting for the next page'
        })
        port.onMessage.addListener(s => {
          if (mine !== turn) return
          if (s.ready) return void (status.textContent = 'Do the job in that tab now.')
          if (s.error || steps.length >= 40) return discard(s.error || 'That was more than 40 steps, so nothing was kept.')
          if (!PRESS.test(s.kind)) {
            const base = slug(s.label)
            s.input = base
            for (let i = 2; steps.some(t => t.input === s.input); i++) s.input = `${base}_${i}`
          }
          steps.push(s)
          list.append(step(s))
          list.lastChild.scrollIntoView({ block: 'nearest' })
        })
      } catch (e) {
        if (mine === turn) discard(line(e.message))
      }
    }
    go({ node: h('div', {}, h('p', { className: 'sum' }, 'Recording'), h('p', { className: 'dim', dir: 'auto' }, exact(tab.url)), status,
      h('div', { className: 'acts' }, act('Done', () => {
        if (!steps.length) return discard('There was no step in it, so nothing was kept.')
        end()
        go(review(tab.url, steps, pages))
        cancel = () => go(home(LOST))
      }, { kind: 'btn go' }), act('Discard', () => discard(''), { kind: 'btn' })), list) })
    cancel = () => discard(LOST)
    chrome.tabs.onUpdated.addListener(changed)
    chrome.tabs.onRemoved.addListener(removed)
    await attach()
  }
  function review(url, steps, pages) {
    const name = h('input', { className: 'own', placeholder: 'new-order', 'aria-label': 'Name of the job', maxLength: 40, autocomplete: 'off', spellcheck: false, onkeydown: e => e.key === 'Enter' && !e.isComposing && (e.preventDefault(), keep.click()) })
    const keep = act('Keep it', async () => {
      // As it is typed after a slash later.
      const called = name.value.trim().toLowerCase().replace(/\s+/g, '-')
      await call('show.save', { name: called, url, steps }, { pages })
      go(one(called))
    }, { kind: 'btn go' })
    return { shown: () => name.focus(), node: h('div', {}, h('p', { className: 'sum' }, 'What should it be called?'), h('p', { className: 'dim' }, 'You start it with / and this name.'), name, h('div', { className: 'acts' }, keep, act('Discard', () => go(home()), { kind: 'btn' })), part('What it does', null, h('ol', {}, steps.map(step)))) }
  }

  view = id ? one(id) : home()
  const box = begin(root, me, {
    scopes: ['show'],
    hears: m => (m.scope === 'show' && !m.live) || (m.kind === 'agents' && m.now?.paused && !!cancel?.()) || (m.kind === 'sites' && !!cancel?.()),
    load: () => view.load?.(),
    draw(box) {
      if (drawn !== view) box.replaceChildren((drawn = view).node), view.shown?.()
      view.draw?.()
      // What this job asks stands above it, as in a task.
      const q = view.name && questions().find(q => q.source === 'show:' + view.name)
      if (asking?.ask.hash === q?.hash) return
      asking?.end()
      asking?.box.remove()
      asking = q ? card(q, { scroller: root, wall: key => page.screen('wall', key), over: () => {} }) : null
      if (asking) root.prepend(asking.box), (root.scrollTop = 0)
    },
    over() {
      asking?.end()
      cancel?.()
    },
  })
  return { question: () => asking, field: () => box.querySelector('input:not([type=file])') }
}
