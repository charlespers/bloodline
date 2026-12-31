// What agents remember for him: facts he can read and change, what they propose, and his notes. And a search over everything.
import { call } from '../link.js'
import { page } from './commands.js'
import { tip } from './composer.js'
import { address, ago, exact, h, keyed, line as plain } from './dom.js'
import { act, begin, count, line, list, part, say, site, size, still, words, write } from './know.js'
import { row } from './list.js'
import { load as others, readers } from './readers.js'
import { S, touch, who } from './state.js'
import { visit } from './tabs.js'

const KIND = { memory: 'fact', history: 'page', snapshot: 'page', bookmark: 'bookmark', note: 'note', task: 'task', message: 'chat', ask: 'question', shelf: 'put away' }
/** All facts. They come in parts, because Chrome takes 1 MB at a time. */
async function facts() {
  const all = new Map()
  for (;;) {
    const some = await call('memory.list', { state: 'all', limit: 1000, offset: all.size })
    const had = all.size
    for (const f of some) all.set(f.id, f)
    if (all.size === had) return all
  }
}
const past = at => (ago(at) === 'now' ? 'just now' : /\d (min|h|d)$/.test(ago(at)) ? `${ago(at)} ago` : ago(at))
/** Where a fact came from. An address can be opened. */
function origin(f) {
  const url = address(f.source)
  if (url && url.protocol !== 'mailto:') return ['From ', h('button', { type: 'button', className: 'quiet', title: url.href, onclick: () => visit(url.href) }, url.host)]
  return { user: 'You', file: 'Your file', agent: 'From an agent' }[f.source] || `From ${plain(who(f.source))}`
}
const place = f => (f.project ? `In ${plain(S.projects.get(f.project)?.name) || 'a project that is gone'}` : f.site ? `On ${f.site}` : 'Everywhere')

/** Where it applies, to choose: everywhere, on a site, or in a project. `value()` is what the daemon takes. */
function where(f = {}) {
  const projects = [...S.projects.values()].filter(p => !p.archived || p.id === f.project)
  const input = h('input', { className: 'own', placeholder: 'shop.example', 'aria-label': 'Site', value: f.site || '', hidden: !f.site || !!f.project, autocomplete: 'off', spellcheck: false })
  const pick = h('select', { 'aria-label': 'Where it applies', onchange: () => {
    input.hidden = pick.value !== 'site'
    if (!input.hidden) input.focus()
  } }, h('option', { value: '' }, 'Everywhere'), h('option', { value: 'site' }, 'On a site'), projects.map(p => h('option', { value: 'p:' + p.id }, `In ${plain(p.name)}`)))
  pick.value = f.project ? 'p:' + f.project : f.site ? 'site' : ''
  return { node: h('div', { className: 'where' }, pick, input), value() {
    const at = pick.value === 'site' ? site(input.value) : null
    if (pick.value === 'site' && !at) throw new Error('Give a site, such as shop.example.')
    return { project: pick.value.startsWith('p:') ? pick.value.slice(2) : '', site: at?.hostname || '' }
  } }
}

export function open(root, id, me) {
  let all = new Map()
  let vaults = []
  let doctor = {}
  let outside = null
  const beyond = readers(() => load())
  let hits = null
  let want = id // the fact to go to, once it is there

  async function load() {
    ;[all, vaults, doctor, outside] = await Promise.all([facts(), call('memory.vault.list'), call('memory.doctor'), others()])
  }
  const sum = h('p', { className: 'sum' })
  const note = h('p', { className: 'dim' })
  const proposed = h('div')
  const kept = h('div')
  const folders = h('div')
  const found = h('div')
  const foot = h('span')
  const inbox = part('Proposed by agents', null, h('p', { className: 'dim' }, 'Agents don’t use these until you keep them.'), proposed)

  // ---- one fact
  const keep = (f, op) => async (body, at) => {
    const now = await call(op, { id: f.id, body, ...at })
    all.set(now.id, now)
  }
  const change = (f, text, op) => {
    const at = where(f)
    const save = keep(f, op)
    write(text, { value: f.body, label: 'The fact', more: at.node, keep: body => save(body, at.value()) })
  }
  const drop = f => async () => {
    await call('memory.drop', { id: f.id })
    all.delete(f.id)
    tip(f.state === 'proposed' ? 'Discarded.' : 'Deleted, also from your file.', 'Undo', async () => {
      try {
        const { id, title, body, project, site, source } = f
        const back = await call('memory.put', { id, title, body, source, ...(project && { project }), ...(site && { site }), ...(f.state === 'proposed' && { propose: true }) })
        if (f.state === 'active' && back.state === 'proposed') await call('memory.accept', { id })
      } catch (e) {
        tip(e.message)
      }
    })
    touch()
  }
  const fact = still(f => JSON.stringify([f.title, f.body, f.source, f.state, place(f), past(f.updated)]), f => {
    const text = h('div', {}, f.title ? h('p', { className: 'name', dir: 'auto' }, exact(f.title)) : null, words(f.body))
    const waits = f.state === 'proposed'
    const edit = () => change(f, text, waits ? 'memory.accept' : 'memory.put')
    // In place: a press on the text is enough, unless he is selecting some of it.
    text.addEventListener('click', e => e.target.closest('button') || getSelection().toString() || edit())
    return h('div', { 'data-fact': f.id }, text,
      h('p', { className: 'from' }, h('span', {}, waits ? [place(f), '. '] : null, origin(f), `, ${past(f.updated)}`), waits ? null : [act('Edit', edit), act('Delete', drop(f))]),
      waits ? h('div', { className: 'acts' }, act('Keep', () => keep(f, 'memory.accept')(f.body).then(touch), { kind: 'btn' }), act('Edit', edit, { kind: 'btn' }), act('Discard', drop(f), { kind: 'btn' })) : null)
  })

  // ---- a new one
  const adding = h('div', { className: 'it', tabIndex: -1 })
  const add = act('Write a fact', () => {
    const at = where()
    write(add, { value: '', label: 'A new fact', more: at.node, keep: async body => {
      if (!body.trim()) throw new Error('Write what agents should know.')
      const f = await call('memory.put', { body, ...at.value() })
      all.set(f.id, f)
      want = f.id
    } })
  }, { kind: 'btn' })
  adding.append(add)

  // ---- notes
  const folder = still(v => JSON.stringify([v, past(v.synced)]), v => h('div', { 'data-vault': v.id },
    h('p', { className: 'text', dir: 'auto' }, exact(v.path)),
    h('p', { className: 'from' }, h('span', {}, `${count(v.notes, 'note')}, looked at ${past(v.synced)}`),
      act('Look again', async () => {
        const n = await call('memory.vault.sync', { id: v.id })
        const some = list([n.indexed && `${n.indexed} new`, n.updated && `${n.updated} changed`, n.removed && `${n.removed} gone`])
        tip(some ? `${some}.` : 'Nothing changed.')
      }),
      act('Take off', async () => {
        await call('memory.vault.drop', { id: v.id })
        tip('Agents don’t get these notes any more. Your files are as they were.', 'Undo', () => call('memory.vault.add', { path: v.path, name: v.name, kind: v.kind }).catch(e => tip(e.message)))
      }))))

  // ---- search
  let typed = 0
  const seek = h('input', { className: 'own', type: 'search', placeholder: 'Search facts, pages, chats and notes', 'aria-label': 'Search everything', oninput: () => {
    const mine = ++typed
    setTimeout(async () => {
      if (mine !== typed) return
      const query = seek.value.trim()
      const got = query ? await call('memory.search', { query, limit: 50 }).then(r => r.hits, e => (tip(e.message), [])) : null
      if (mine !== typed) return
      hits = got
      touch()
    }, 120)
  }, onkeydown: e => {
    if (e.key === 'ArrowDown' && hits?.length) {
      e.preventDefault()
      found.querySelector('button')?.focus()
    } else if (e.key === 'Escape' && seek.value) {
      e.preventDefault()
      clear()
    }
  } })
  function clear() {
    typed++
    seek.value = ''
    hits = null
    touch()
  }
  function show(id) {
    const node = [...kept.querySelectorAll('[data-fact]'), ...proposed.children].find(n => n.dataset.fact === id)
    node?.scrollIntoView({ block: 'center' })
    node?.focus()
  }
  const go = (hit, node) => {
    if (hit.kind === 'shelf') return import('./tide.js').then(m => m.bring(hit.id)).catch(e => tip(e.message))
    if (hit.kind === 'memory') return (want = hit.id), clear()
    if (hit.task) return page.go({ id: hit.task })
    if (hit.kind === 'ask') return S.tasks.has(hit.url) ? page.go({ id: hit.url }) : tip('That question came from outside, and is closed.')
    if (hit.kind === 'note') return read(hit, node)
    visit(hit.url)
  }
  /** A note is his own file: shown here, and changed where he writes it. */
  async function read(hit, node) {
    if (node._note) return node._note.remove(), (node._note = null)
    const n = await call('memory.note.get', { id: hit.id }).catch(e => (tip(e.message), null))
    if (n && !node._note) node.append((node._note = h('div', {}, h('p', { className: 'from' }, exact(n.path)), h('pre', { tabIndex: 0 }, exact(n.text)))))
  }
  const result = still(x => JSON.stringify(x), x => {
    const node = h('div', {})
    const text = plain(x.snippet)
    const title = plain(x.title) || plain(x.url)
    node.append(row({ sign: '', title: title || text.slice(0, 80), right: `${KIND[x.kind] || x.kind}, ${ago(x.ts)}`, small: text && text !== title ? text : plain(x.site || ''), onclick: () => go(x, node) }))
    return node
  })

  // ---- all of it
  const rest = [inbox, kept, adding,
    part('Your notes', null, h('p', { className: 'dim' }, 'Folders whose notes agents can search. They are read and never written.'), folders, line('~/Notes', 'Add', async path => {
      const v = await call('memory.vault.add', { path })
      tip(`${count(v.indexed, 'note')} added from ${plain(v.name)}.`)
    }, { 'aria-label': 'A folder with notes' })),
    part('History', act('Open', () => page.screen('history')), h('p', { className: 'dim' }, 'What is kept of the pages you read, and how to have anything forgotten.')),
    h('div', { className: 'setup' }, beyond.nodes),
    h('p', { className: 'from' }, foot, act('Build the index anew', async () => {
      tip('Building it. Search goes on meanwhile.')
      const r = await call('memory.rebuild')
      tip(`${r.rebuilt.toLocaleString()} things can be found again, after ${Math.max(0.1, r.ms / 1000).toFixed(1)} seconds.`)
    }, { title: 'When search misses something you know is there' }))]

  function draw(box) {
    if (!sum.isConnected) box.append(sum, note, h('div', { className: 'line' }, seek), found, ...rest)
    const facts = [...all.values()]
    const waits = facts.filter(f => f.state === 'proposed').sort((a, b) => a.made - b.made)
    const active = facts.filter(f => f.state === 'active')
    say(sum, waits.length ? `${count(waits.length, 'fact')} proposed, ${active.length.toLocaleString()} kept.` : active.length ? `${count(active.length, 'fact')} kept.` : 'Nothing is kept yet.')
    const n = doctor.private
    say(note, `Agents get the ones that fit their task. Only you decide what is kept.${n ? ` ${count(n, 'line')} in your file ${n === 1 ? 'looks' : 'look'} private, so agents don’t get ${n === 1 ? 'it' : 'them'}.` : ''}`)
    for (const r of rest) r.hidden = !!hits
    found.hidden = !hits
    if (hits) {
      if (!hits.length) return void (found._nodes = null, found.replaceChildren(h('p', { className: 'dim' }, 'Nothing has these words.')))
      if (!found._nodes) found.replaceChildren()
      return keyed(found, hits, x => x.kind + x.id, result)
    }
    inbox.hidden = !waits.length
    keyed(proposed, waits, f => f.id, fact)
    const groups = Map.groupBy(active.sort((a, b) => b.made - a.made || (a.id < b.id ? -1 : 1)), place)
    // Everywhere first, then sites and projects by name.
    const names = [...groups.keys()].sort((a, b) => (b === 'Everywhere') - (a === 'Everywhere') || a.localeCompare(b))
    keyed(kept, names, n => n, (name, old) => {
      const node = old || part(name, null, h('div'))
      keyed(node.lastChild, groups.get(name), f => f.id, fact)
      return node
    })
    keyed(folders, vaults, v => v.id, folder)
    beyond.draw(outside)
    const c = doctor.counts || {}
    say(foot, `In all: ${list([count((c.history || 0) + (c.snapshot || 0), 'page'), c.bookmark && count(c.bookmark, 'bookmark'), count((c.message || 0) + (c.task || 0), 'chat message'), c.note && count(c.note, 'note')])}. ${size((doctor.db_bytes || 0) + (doctor.wal_bytes || 0))} on this computer.`)
    if (want) show(want)
    want = null
  }
  begin(root, me, { scopes: ['memory', 'tasks'], hears: m => m.scope === 'memory' || m.kind === 'project', load, draw })
  return {
    key(e) {
      const rows = [...found.querySelectorAll('.row')]
      const at = rows.indexOf(document.activeElement)
      if (at < 0 || !/^Arrow(Up|Down)$/.test(e.key)) return false
      ;(rows[at + (e.key === 'ArrowDown' ? 1 : -1)] || (at ? rows[at] : seek)).focus()
      return true
    },
    field: () => seek,
    back: () => hits && (clear(), seek.focus(), true),
  }
}
