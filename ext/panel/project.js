// A project on one page: its folder and what agents read there, its tasks, routines and memory. Without an id: all of them, also the archived.
import { table as apps } from './apps.js'
import { call, onChange, unwatch, watch } from '../link.js'
import { askLine, page } from './commands.js'
import { tip } from './composer.js'
import { ago, h, keyed, line, steady } from './dom.js'
import { moment, trouble } from './due.js'
import { mark, row } from './list.js'
import { records } from './records.js'
import { attempt, short, starts, turn } from './routines.js'
import { S, asksOf, touch, closed } from './state.js'

let hear = () => {}
onChange(m => m.scope === 'memory' && hear(m))
const tasksOf = id => [...S.tasks.values()].filter(t => t.project === id && !t.archived).sort((a, b) => b.changed - a.changed)
const routinesOf = id => [...S.routines.values()].filter(r => r.project === id && r.kind !== 'wait').sort((a, b) => b.enabled - a.enabled || a.name.localeCompare(b.name))
const many = (n, what) => (n ? `${n} ${what}${n === 1 ? '' : 's'}` : '')
/** Everything has to go along: what is left out is taken away. */
async function put(p, more) {
  const now = await attempt('project.put', { id: p.id, name: p.name, ...(p.folder && { folder: p.folder }), archived: p.archived, ...more }, { again: true })
  if (now) S.projects.set(now.id, now), touch()
  return now
}

export function open(root, id, screen) {
  const box = root.appendChild(h('div', { className: 'work' }))
  return id ? one(box, id, screen) : all(box)
}
function all(box) {
  const list = h('div')
  box.append(h('div', { className: 'acts' }, h('button', { type: 'button', className: 'btn', onclick: fresh }, 'New project')), list)
  async function fresh() {
    const name = await askLine('Name of the project')
    const p = name && (await attempt('project.put', { name }))
    if (p) S.projects.set(p.id, p), page.screen('project', p.id)
  }
  const item = steady(p => JSON.stringify([p, tasksOf(p.id).length, routinesOf(p.id).length]), p => row({ sign: '/', title: line(p.name), right: many(tasksOf(p.id).length, 'task'), small: [p.folder ? short(p.folder) : 'No folder', many(routinesOf(p.id).length, 'routine')].filter(Boolean).join(', '), 'data-project': p.id, onclick: () => page.screen('project', p.id) }))
  return {
    title: 'Projects',
    draw() {
      const rows = [...S.projects.values()].sort((a, b) => a.name.localeCompare(b.name))
      const parts = [['Projects', rows.filter(p => !p.archived)], ['Archived', rows.filter(p => p.archived)]].filter(x => x[1].length)
      keyed(list, parts.length ? parts : [['', []]], x => x[0], ([name, rows], old) => {
        if (!name) return old || h('p', { className: 'nothing' }, 'No projects yet. A project keeps a folder, its tasks, its routines and what agents should remember together.')
        const node = old || h('section', { 'aria-label': name }, h('h2', {}, name), h('div'))
        keyed(node.lastChild, rows, p => p.id, item)
        return node
      })
    },
  }
}

/** How much of a file is in what a task gets, found by looking: other parts decide it. */
function part(text, pack) {
  const has = n => pack.includes(text.slice(0, n).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;')) || pack.includes(text.slice(0, n))
  let [low, high] = [0, text.length]
  while (low < high) {
    const mid = (low + high + 1) >> 1
    if (has(mid)) low = mid
    else high = mid - 1
  }
  return low
}
const ROUTINE = 16384 // letters a routine takes of it: see routines/fire.rs
function one(box, id, screen) {
  let known = null
  let missing = ''
  const p = () => S.projects.get(id)
  const save = async (field, input) => {
    const value = input.value.trim()
    if (value === (p()[field] ?? '') || (field === 'name' && !value)) return void (input.value = p()[field] ?? '')
    missing = ''
    try {
      const now = await call('project.put', { id, name: p().name, ...(p().folder && { folder: p().folder }), archived: p().archived, [field]: value || undefined }, { again: true })
      S.projects.set(id, now)
      input.value = now[field] ?? ''
      tip('Saved.')
      load()
    } catch (e) {
      missing = `${e.message} It isn’t saved.`
    }
    touch()
  }
  const text = (field, label, more) => h('input', { 'aria-label': label, autocomplete: 'off', spellcheck: false, dir: 'auto', onchange: e => save(field, e.target), onkeydown: e => e.key === 'Enter' && !e.isComposing && e.target.blur(), ...more })
  const name = text('name', 'Name')
  const folder = text('folder', 'Folder', { placeholder: '~/work/shop' })
  const why = h('small', { role: 'status' })
  const reads = h('span')
  const acts = h('div', { className: 'acts' })
  const parts = h('div')
  const table = records({ project: () => new Set(tasksOf(id).map(t => t.id)), routines: () => new Set(routinesOf(id).map(r => r.id)) })
  const remember = h('input', { className: 'own', 'aria-label': 'Something to remember', placeholder: 'What every agent here should know', dir: 'auto', onkeydown: async e => {
    if (e.key !== 'Enter' || e.isComposing || !remember.value.trim()) return
    e.preventDefault()
    if (await attempt('memory.put', { body: remember.value.trim(), scope: 'project', project: id }, { again: false })) (remember.value = ''), load()
  } })
  const facts = h('div')
  const memory = h('section', { 'aria-label': 'Memory' }, h('h2', {}, 'Memory'), facts, h('p', { style: 'margin: 6px var(--side)' }, remember))
  box.append(h('div', { className: 'field' }, h('span', { className: 'name' }, 'Name'), name), h('div', { className: 'field' }, h('span', { className: 'name' }, 'Folder'), folder, why), h('div', { className: 'field' }, h('span', { className: 'name' }, 'Rules'), reads), acts, parts, memory, apps({ project: id }), table.box)

  async function load() {
    const got = await call('memory.project', { project: id }, { soon: true }).catch(e => (e.code === 'off' ? null : { fault: e.message }))
    if (got) known = got
    touch()
  }
  hear = load
  watch('memory')
  load()

  function files() {
    if (!known) return ['Looking']
    if (known.fault) return [known.fault]
    const all = [['AGENTS.md', known.agents_md], ['CLAUDE.md', known.claude_md]].filter(f => f[1])
    if (!all.length) return [p().folder ? 'There is no AGENTS.md or CLAUDE.md in the folder that can be read.' : 'With a folder, agents also get its AGENTS.md or CLAUDE.md.']
    const first = all[0][0]
    return all.map(([file, text]) => {
      const n = part(text, known.pack)
      const tasks = n >= text.length ? 'Tasks get all of it' : n ? `Tasks get its first ${n} letters of ${text.length.toLocaleString()}` : 'Tasks don’t get it'
      const routines = file !== first ? 'routines don’t get it' : text.length > ROUTINE ? `routines the first ${ROUTINE.toLocaleString()}` : n >= text.length ? 'routines too' : 'routines get all of it'
      return h('details', {}, h('summary', {}, file, h('small', { style: 'display: block' }, `${tasks}, ${routines}.`)), h('pre', { className: 'diff', style: 'padding: 6px 9px; white-space: pre-wrap; margin-top: 6px' }, text))
    })
  }
  async function archive() {
    const was = p()
    const on = routinesOf(id).filter(r => r.enabled)
    if (!was.archived) {
      if (!(await put(was, { archived: true }))) return
      // They would go on working for a project he has put away.
      const off = (await Promise.all(on.map(async r => (await turn(r, false)) && r))).filter(Boolean)
      tip(`Archived.${off.length ? ` Its ${many(off.length, 'routine')} ${off.length === 1 ? 'is' : 'are'} off.` : ''}`, 'Undo', async () => {
        await put(was, { archived: false })
        off.forEach(r => turn(r, true))
      })
    } else if (await put(was, { archived: false })) tip('It’s back. Its routines stay off until you turn them on.')
  }
  const forget = async f => {
    if (await attempt('memory.drop', { id: f.id })) load(), tip('Forgotten.', 'Undo', async () => (await attempt('memory.put', { body: f.body, ...(f.title && { title: f.title }), scope: 'project', project: id, source: f.source })) && load())
  }
  const taskRow = steady(t => JSON.stringify([t.title, t.state, t.line, ago(t.changed), asksOf(t.id).length]), t => row({ sign: mark(asksOf(t.id).length ? 'asking' : t.state, t.state === 'done' && t.changed > t.seen, !!closed(t)), title: line(t.title), right: ago(t.changed), small: line(asksOf(t.id)[0]?.title || t.line), 'data-id': t.id, onclick: () => page.go(t) }))
  const routineRow = steady(r => JSON.stringify([r.name, trouble(r), r.enabled, r.next_due && moment(r.next_due), starts(r)]), r => row({ sign: h('span', { className: `mark ${trouble(r) ? 'bad' : ''}`, role: trouble(r) ? 'img' : null, 'aria-label': trouble(r) ? 'Needs you' : null }), title: line(r.name), right: r.enabled && r.next_due ? moment(r.next_due) : '', small: trouble(r) || (r.enabled ? starts(r) : `Off. ${starts(r)}`), 'data-id': r.id, onclick: () => page.screen('routines', r.id) }))
  const fact = steady(f => f.title + f.body, f => h('div', { className: 'row one', 'data-id': f.id }, h('span', { className: 'mark' }), h('span', { dir: 'auto', style: 'overflow-wrap: anywhere' }, f.title ? `${f.title}: ${f.body}` : f.body), h('button', { type: 'button', className: 'link', 'aria-label': `Forget: ${line(f.body)}`, onclick: () => forget(f) }, 'Forget')))
  let drawn = ''
  return {
    title: line(p()?.name) || 'Project',
    draw() {
      const now = p()
      if (!now) return S.live.projects && void box.replaceChildren(h('p', { className: 'nothing' }, 'This project is gone.'))
      screen.title = line(now.name)
      for (const [input, value] of [[name, now.name], [folder, now.folder]]) if (document.activeElement !== input && !missing) input.value = value ?? ''
      why.textContent = missing || (now.folder ? '' : 'Agents work without one too. With it they know where the project’s files are.')
      why.className = missing ? 'bad' : ''
      const sign = JSON.stringify([known, now])
      if (sign !== drawn) {
        drawn = sign
        reads.replaceChildren(...files())
        acts.replaceChildren(h('button', { type: 'button', className: 'btn', onclick: () => page.project(now) }, 'New task in it'), h('button', { type: 'button', className: 'btn', onclick: archive }, now.archived ? 'Take out of the archive' : 'Archive'))
        keyed(facts, (known?.facts || []).filter(f => f.state === 'active'), f => f.id, fact)
      }
      keyed(parts, [['Tasks', tasksOf(id).slice(0, 8), taskRow], ['Routines', routinesOf(id), routineRow]].filter(x => x[1].length), x => x[0], ([what, rows, draw], old) => {
        const node = old || h('section', { 'aria-label': what }, h('h2', {}, what, h('span')), h('div'))
        const n = (what === 'Tasks' ? tasksOf(id) : rows).length
        const head = node.firstChild.lastChild
        if (head.textContent !== (n > 8 && what === 'Tasks' ? `All ${n}` : String(n))) head.replaceChildren(n > 8 && what === 'Tasks' ? h('button', { type: 'button', onclick: () => page.project(now) }, `All ${n}`) : String(n))
        keyed(node.lastChild, rows, r => r.id, draw)
        return node
      })
    },
    end() {
      hear = () => {}
      unwatch('memory')
    },
  }
}
