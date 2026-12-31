// Work that starts by itself: the list, one routine with its runs and notes, and setting one up by saying it.
import { call, onChange } from '../link.js'
import { page } from './commands.js'
import { tip } from './composer.js'
import { $, ago, h, keyed, line, seconds, span, steady } from './dom.js'
import * as drafts from './drafts.js'
import { digests, moment, trouble } from './due.js'
import { trial } from './limits.js'
import { form, plan } from './routine-form.js'
import { row } from './list.js'
import { markdown } from './markdown.js'
import { records } from './records.js'
import { interval, words } from './say.js'
import { S, touch } from './state.js'

if (!$('work-css')) document.head.append(h('link', { id: 'work-css', rel: 'stylesheet', href: 'panel/routines.css' }))
let hear = () => {}
onChange(m => m.scope === 'routines' && hear(m))
/** Reports what went wrong at the foot of the page, and gives null. */
export const attempt = (op, arg, how) => call(op, arg, how).catch(e => (tip(e.message), null))

export function open(root, id, screen) {
  const box = root.appendChild(h('div', { className: 'work' }))
  const mine = id && id !== 'new' ? one(box, id, screen) : all(box, id === 'new', screen)
  return { ...mine, end: () => ((hear = () => {}), mine.end?.()) }
}

// ---- in words
/** "Tue, Wed and Thu at 8:00", or each with its own time. */
export function several(times) {
  const all = times.map(moment)
  const day = all.map(t => t.replace(/ ?\d+[:.]\d\d.*$/, ''))
  const clock = all.map((t, i) => t.slice(day[i].length).trim())
  return all.length > 1 && day.every(Boolean) && new Set(clock).size === 1 ? `${day.slice(0, -1).join(', ')} and ${day.at(-1)} at ${clock[0]}` : all.join(', ')
}
/** A folder with ~ for his home, as he writes it. */
export const short = folder => line(folder).replace(/^\/home\/[^/]+/, '~')
const host = url => {
  try {
    return new URL(url).host.replace(/^www\./, '')
  } catch {
    return url
  }
}
const files = t => (t.glob && t.glob !== '*' ? t.glob : 'A file')
/** What starts it. */
export function starts(r) {
  const t = r.trigger || {}
  const kind = r.kind === 'wait' ? t.wait_kind : r.kind
  if (digests(r)) return `Brief, ${low(words(r.schedule))}`
  if (kind === 'page') return `${words(r.schedule)}, if ${host(t.url)} changed`
  if (kind === 'file') return `When ${low(files(t))} arrives in ${short(t.folder)}`
  if (kind === 'task') return t.project ? `After each task in ${line(S.projects.get(t.project)?.name)}` : `After “${line(S.tasks.get(t.task || t.watch_task)?.title || 'a task')}”`
  return words(r.schedule)
}
const low = s => s.replace(/^(Every|On|When|A)\b/, w => w.toLowerCase())
/** What an agent waits for. */
function awaits({ trigger: t }) {
  if (t.wait_kind === 'task') return `“${line(S.tasks.get(t.watch_task)?.title || 'a task')}” to ${t.states?.includes('failed') ? 'end' : 'be done'}`
  if (t.wait_kind === 'file') return `${low(files(t))} in ${short(t.folder)}`
  const text = t.text && `“${line(t.text)}”`
  return host(t.url) + ({ contains: ` to show ${text}`, not_contains: ` to no longer show ${text}`, absent: ` to no longer show ${text}`, exact: ` to read ${text}` }[t.match || (text ? 'contains' : '')] || ' to change')
}
/** Without the signs of Markdown, for one line. */
const plain = text => (text || '').replace(/^\s*(?:[#>]+|[-*+]|\d+\.)\s+/gm, '').replace(/[*_`]{1,3}(\S[^*_`]*?)[*_`]{1,3}/g, '$1').replace(/\[([^\]]*)\]\([^)]*\)/g, '$1')
const rows = run => /^\[\s*(\{|\]$)/.test(run.summary || '')
/** How a run went: the sign, and what there is to say. */
export function went(run) {
  if (!run) return ['', 'Not run yet']
  if (run.status === 'running') return ['›', `Running, ${span(Math.max(0, seconds() - run.started))}`]
  if (run.status === 'failed') return ['!', line(run.error) || 'Failed']
  if (run.status === 'interrupted') return ['!', `Cut off. ${line(run.error)}`]
  if (run.status === 'baseline') return ['', 'Saved how the page looks now, to compare with']
  if (run.status === 'overlap') return ['', 'Left out, because the last run was still going']
  if (run.status === 'budget_paused') return ['!', 'Not started, because its limit was reached']
  if (run.status === 'skipped') return ['', run.error ? `No answer. ${line(run.error)}` : /catch-up/i.test(run.summary) ? 'Missed while the computer was off' : 'No change']
  return ['', rows(run) ? 'Answered with rows' : line(plain(run.summary)) || 'Done']
}

// ---- all of them
let last = new Map() // the last run of each routine
async function lasts() {
  const runs = await call('run.list', { limit: 300 }, { soon: true }).catch(() => [])
  const got = new Map()
  for (const run of runs) if (!got.has(run.routine)) got.set(run.routine, run)
  // One that looks every minute can fill the list alone.
  await Promise.all([...S.routines.values()].filter(r => r.last_run && !got.has(r.id)).map(async r => {
    const [run] = await call('run.list', { routine: r.id, limit: 1 }).catch(() => [])
    if (run) got.set(r.id, run)
  }))
  last = got
  touch()
}
function sort() {
  const parts = { 'Needs you': [], On: [], 'Agents wait for': [], Off: [] }
  for (const r of S.routines.values()) {
    if (trouble(r)) parts['Needs you'].push(r)
    else if (r.kind === 'wait') r.enabled && parts['Agents wait for'].push(r)
    else parts[r.enabled ? 'On' : 'Off'].push(r)
  }
  parts.On.sort((a, b) => (a.next_due || Infinity) - (b.next_due || Infinity) || b.made - a.made)
  for (const k of ['Needs you', 'Off']) parts[k].sort((a, b) => (b.last_run || b.made) - (a.last_run || a.made))
  return Object.entries(parts).filter(([, rows]) => rows.length)
}
const about = r => {
  const [sign, how] = went(last.get(r.id))
  const at = last.get(r.id)?.ended
  if (trouble(r)) return [r.proposal_ask ? '?' : '!', trouble(r)]
  if (!r.enabled) return ['', r.trigger?.once && r.last_run ? `Ran once. ${how}` : r.paused_reason === 'declined' ? 'You said no to it' : `Off. ${starts(r)}`]
  return [sign, `${starts(r)}. ${how}${at ? `, ${ago(at)}` : ''}`]
}
const item = steady(r => JSON.stringify([r.name, r.next_due && moment(r.next_due), about(r)]), r => {
  const [sign, small] = about(r)
  const mark = h('span', { className: `mark ${{ '!': 'bad', '?': 'ask', '›': 'run' }[sign] || ''}`, role: sign ? 'img' : null, 'aria-label': { '!': 'Needs you', '?': 'Asks you', '›': 'Running' }[sign] || null })
  return row({ sign: mark, title: line(r.name), right: r.enabled && r.next_due ? moment(r.next_due) : '', small, 'data-id': r.id, onclick: () => (r.proposal_ask ? page.deck(r.proposal_ask) : page.screen('routines', r.id)) })
})
const wait = steady(r => JSON.stringify([r.name, awaits(r), S.tasks.get(r.target_task)?.title, about(r)]), r =>
  h('div', { className: 'row', 'data-id': r.id }, h('span', { className: 'mark' }, ''), h('b', { dir: 'auto', title: awaits(r) }, awaits(r)),
    h('button', { type: 'button', className: 'link', onclick: () => endWait(r) }, 'End'),
    h('small', { dir: 'auto' }, `For ${line(S.tasks.get(r.target_task)?.title || 'a task')}. ${r.trigger.wait_kind === 'task' ? '' : `Looks ${low(words(r.schedule))}. `}${went(last.get(r.id))[1]}`)))
async function endWait(r) {
  if (await attempt('routine.unwait', { id: r.id })) tip('The wait has ended. The agent isn’t woken by it.', 'Undo', () => attempt('routine.set', { id: r.id, enabled: true }))
}

function all(box, fresh, screen) {
  screen.title = 'Routines'
  const list = h('div')
  const make = form({ close: () => page.screen('routines'), made: id => page.screen('routines', id) })
  box.append(make.box, list, h('button', { type: 'button', className: 'link all-limits', onclick: () => page.screen('limits') }, 'Limits for all routines'))
  hear = m => m.kind === 'run' && m.now && (last.set(m.now.routine, m.now), touch())
  lasts()
  let on = S.on
  function draw() {
    if (S.on && !on) lasts()
    on = S.on
    // While he sets one up there is nothing else to look at.
    list.hidden = make.busy()
    make.draw()
    const parts = sort()
    keyed(list, parts.length ? parts : [['', []]], p => p[0], ([name, rows], old) => {
      if (!name) return old || h('p', { className: 'nothing' }, 'No routines yet. Say above what should happen and when, for example: every weekday at 8 look at example.com/status and tell me if anything changed.')
      const node = old || h('section', { 'aria-label': name }, h('h2', {}, name, h('span')), h('div'))
      node.firstChild.lastChild.textContent = name === 'Off' ? '' : rows.length
      keyed(node.lastChild, rows, r => r.id, name === 'Agents wait for' ? wait : item)
      return node
    })
  }
  if (fresh) make.focus()
  return {
    title: 'Routines', draw,
    key(e) {
      const rows = [...list.querySelectorAll('button.row')]
      const at = rows.indexOf(document.activeElement)
      if (e.key === 'ArrowDown') rows[Math.min(at + 1, rows.length - 1)]?.focus()
      else if (e.key === 'ArrowUp') at <= 0 ? make.focus() : rows[at - 1].focus()
      else return false
      return true
    },
    field: () => make.field(),
    back: () => make.leave(),
    end: () => make.end(),
  }
}

// ---- turning on and off
/** The next time it runs once he turns it on again. Without this it would make up for the time it was off, at once. */
export function onAgain(r) {
  const every = interval(r.schedule)
  if (!r.schedule) return {}
  if (!every || !r.next_due) return { schedule: r.schedule }
  return { next_due: r.next_due + Math.max(0, Math.ceil((seconds() - r.next_due) / every)) * every }
}
export const turn = (r, enabled) => attempt('routine.set', enabled ? { id: r.id, enabled, plan_ok: true, ...onAgain(r) } : { id: r.id, enabled })

// ---- one of them
function one(box, id, screen) {
  let r = S.routines.get(id) || null
  let runs = null
  let gone = false
  let later = 0
  const parts = h('div')
  const edit = h('div')
  box.append(edit, parts)
  let editing = null
  screen.title = line(r?.name) || 'Routine'

  async function load() {
    try {
      const got = await Promise.all([call('routine.get', { id }, { soon: true }), call('run.list', { routine: id, limit: 100 }, { soon: true })])
      ;[r, runs] = got
      screen.title = line(r.name)
      gone = false
    } catch (e) {
      if (e.code === 'missing') gone = true
      else if (e.code !== 'off') tip(e.message)
    }
    touch()
  }
  const soon = () => (clearTimeout(later), (later = setTimeout(load, 60)))
  hear = m => (m.kind === 'routine' ? m.id : m.now?.routine) === id && m.kind !== 'memory' && soon()
  load()

  const wake = async () => (await turn(r, true)) && tip(r.schedule ? 'It’s on.' : 'It’s on. Files that came while it was off count as new.')
  async function rest() {
    if (await turn(r, false)) tip('It’s off. Nothing starts until you turn it on.', 'Undo', wake)
  }
  async function start() {
    const got = await attempt('routine.run', { id })
    if (!got) return
    if ('body' in got) tip(got.id ? 'The brief is ready.' : 'Nothing new since the last brief.')
    else if (got.status === 'baseline') tip('Saved how the page looks now. The next run compares with it.')
    else if (got.status === 'skipped' || got.status === 'waiting') tip('The page hasn’t changed, so no agent was started.', 'Run it anyway', () => attempt('routine.run', { id, force: true }))
    else if (got.status === 'failed') tip(got.error)
    else if (got.status === 'overlap') tip('The last run is still going.')
    soon()
  }
  async function drop() {
    if (!(await attempt('routine.set', { id, deleted: true }))) return
    page.screen('routines')
    tip(`Deleted ${line(r.name).slice(0, 60)}.`, 'Undo', async () => (await attempt('routine.set', { id, deleted: false })) && page.screen('routines', id))
  }
  function change() {
    editing = form({ routine: r, close: done, made: () => (done(), load()) })
    edit.replaceChildren(editing.box)
    parts.hidden = true
    editing.focus()
    touch()
  }
  function done() {
    editing?.end()
    editing = null
    edit.replaceChildren()
    parts.hidden = false
    touch()
  }

  const button = (label, run, more) => h('button', { type: 'button', className: 'btn', onclick: run, ...more }, label)
  const question = () => [...S.asks.values()].find(a => a.task && runs?.some(u => u.status === 'running' && u.task === a.task))
  const pieces = {
    question: steady(() => question()?.id || '', () => {
      const q = question()
      return q ? button('Answer now: ' + line(q.title), () => page.deck(q.id)) : h('span', { hidden: true })
    }),
    state: steady(() => JSON.stringify([trouble(r), r.enabled, r.paused_reason, r.budget_until, r.trigger.once, r.last_run]), () => {
      const why = trouble(r)
      const off = r.paused_reason === 'declined' ? 'Off, because you said no to it.' : r.trigger.once && r.last_run ? 'It ran once, and is off now.' : 'Off. Nothing starts until you turn it on.'
      return h('p', { className: `now ${why ? 'bad' : ''}`, hidden: !why && r.enabled }, why ? `${why}${/[.?!]$/.test(why) ? '' : '.'}` : off,
        r.budget_until ? ` Back on ${moment(r.budget_until)}.` : r.paused_reason === 'budget' ? ' It stays off until you turn it on.' : '',
        why && r.paused_reason ? h('button', { type: 'button', className: 'link', onclick: () => turn(r, false) }, 'Leave it off') : '')
    }),
    rule: steady(() => String(r.plan_ok), () => h('p', { className: 'dim', hidden: r.plan_ok || digests(r) || !plan(r.engine).rule }, `If you turn it on: ${plan(r.engine).rule}`)),
    what: steady(() => r.instructions, () => h('p', { className: 'what', dir: 'auto' }, r.instructions)),
    facts: steady(() => JSON.stringify([r, S.engines?.map(e => e.enabled), S.projects.get(r.project)?.name, seconds() / 3600 | 0]), () => {
      // The list knows only the first. With it the line is there from the start, and the buttons below stay where they are.
      const next = r.next_three?.map(t => t.at) ?? (r.next_due ? [r.next_due] : [])
      const p = S.projects.get(r.project)
      const facts = [
        ['Starts', [starts(r), r.kind === 'page' || r.trigger.wait_kind === 'page' ? h('small', { className: 'dim' }, h('a', { href: r.trigger.url }, r.trigger.url)) : '']],
        r.enabled && next.length && !r.trigger.once && ['Next', several(next)],
        r.enabled && next.length && r.trigger.once && ['Next', `${moment(next[0])}, once`],
        !digests(r) && ['Result', result(r)],
        r.trigger.schema && ['Answers', `Rows: ${line(r.trigger.schema)}`],
        !digests(r) && ['May', { read: 'Reads only, and changes nothing', guard: 'Asks first, before it sends, pays, posts or deletes', full: 'Full access, without asking' }[r.access]],
        !digests(r) && ['Plan', [plan(r.engine).name, r.model].filter(Boolean).join(', ')],
        limits(r.budget) && ['Limits', limits(r.budget)],
        r.catch_up === false && ['If missed', 'It’s left out'],
        p && ['Project', h('button', { type: 'button', className: 'link', onclick: () => page.screen('project', p.id) }, line(p.name))],
      ]
      return h('dl', {}, facts.filter(Boolean).map(([k, v]) => [h('dt', {}, k), h('dd', { dir: 'auto' }, v)]))
    }),
    acts: steady(() => JSON.stringify([r.enabled, r.proposal_ask, r.kind]), () => h('div', { className: 'acts' }, r.proposal_ask
      ? h('button', { type: 'button', className: 'btn go', onclick: () => page.deck(r.proposal_ask) }, 'Read it and answer')
      : r.paused_reason?.startsWith('Runs only on ') ? [r.paused_reason]
      : [button('Run now', start), r.enabled ? button('Pause', rest) : button('Turn on', wake), r.kind !== 'wait' && button('Edit', change), r.kind === 'time' && !digests(r) && h('button', { type: 'button', className: 'link', onclick: () => page.screen('far', 'pin:' + id) }, 'Run it there'), r.kind !== 'wait' && !digests(r) && button('Try it', () => trial(tried, id), { className: 'link', title: 'See what would happen, without starting an agent' }), h('button', { type: 'button', className: 'link', onclick: drop }, 'Delete')])),
  }
  const tried = h('div')
  const list = h('section', { 'aria-label': 'Runs' }, h('h2', {}, 'Runs', h('span')), h('div'))
  const briefs = h('section', { hidden: true })
  const memory = notes(id)
  const table = records({ routine: id })
  parts.append(h('div'), tried, briefs, list, table.box, memory.box)
  const [top] = parts.children
  top.className = 'work'
  top.style.padding = 0

  let shown = ''
  let rowed = ''
  async function brief() {
    const sign = String(r.last_run)
    if (!digests(r) || shown === sign) return
    shown = sign
    const all = (await call('routine.digest', { action: 'list', limit: 200 }).catch(() => [])).filter(d => d.title === r.name)
    briefs.hidden = !all.length
    briefs.replaceChildren(...all.slice(0, 30).map((d, i) => {
      const body = h('div', { className: 'said' })
      markdown(body, d.body.slice(d.title.length).trim())
      return h('details', { className: 'run', open: !i }, h('summary', { className: 'row one' }, h('span', { className: 'mark' }), h('b', {}, moment(d.at)), h('time', {}, `${d.run_count} result${d.run_count === 1 ? '' : 's'}`)), h('div', {}, body))
    }))
  }
  function draw() {
    editing?.draw()
    if (gone && !editing) return void box.replaceChildren(h('p', { className: 'nothing' }, 'This routine is gone.'))
    if (!r) return
    keyed(top, Object.keys(pieces), k => k, (k, old) => pieces[k](k, old))
    brief()
    list.hidden = digests(r)
    if (!runs) return
    if (rowed !== runs[0]?.id + runs[0]?.status) (rowed = runs[0]?.id + runs[0]?.status), table.load()
    keyed(list.lastChild, fold(runs), g => g.key, history)
    list.firstChild.lastChild.textContent = runs.length ? '' : 'None yet'
  }
  return {
    draw,
    title: screen.title,
    back: () => (editing ? done() : page.screen('routines'), true),
    end() {
      clearTimeout(later)
      editing?.end()
      memory.end()
    },
  }
}
/** Where the answer goes. */
export function result(r) {
  const task = id => h('button', { type: 'button', className: 'link', onclick: () => page.go({ id }) }, line(S.tasks.get(id)?.title) || 'Open it')
  if (r.delivery === 'own') return ['All in one task of its own', r.own_task && task(r.own_task)]
  if (r.delivery === 'append') return ['Into the task', task(r.target_task)]
  if (r.delivery === 'digest') return 'Into the brief, and no task to look at'
  return 'A new task each time'
}
/** The limits he would notice, in words. */
export const limits = (b = {}) => [
  b.minutes_run && `Stops a run after ${b.minutes_run} minutes.`, b.tokens_run && `Stops a run at ${b.tokens_run.toLocaleString()} tokens.`,
  b.runs_hour && `Pauses after ${b.runs_hour} runs in an hour.`, b.runs_day && `Pauses after ${b.runs_day} runs in a day.`,
  b.cents_day && `Pauses at $${(b.cents_day / 100).toFixed(2)} in a day.`, b.cents_week && `Pauses at $${(b.cents_week / 100).toFixed(2)} in a week.`,
].filter(Boolean).join(' ')

// ---- its runs
const quiet = run => run.status === 'skipped' && !run.error && run.stage0_skipped
/** Looks that found no change are one line together. */
function fold(runs) {
  const out = []
  for (const run of runs) {
    if (quiet(run) && out.at(-1)?.quiet) out.at(-1).quiet.push(run)
    else out.push(quiet(run) ? { key: 'q' + run.id, quiet: [run] } : { key: run.id, run })
  }
  // The key is of the oldest, which stays the same while more are added.
  for (const g of out) if (g.quiet) g.key = 'q' + g.quiet.at(-1).id
  return out
}
const opened = new Set() // runs he looks into: they stay open when they are drawn anew
const history = steady(g => JSON.stringify(g.run ? [g.run.status, g.run.ended, g.run.summary, g.run.error, g.run.task, g.run.resumable, went(g.run)[1], ago(g.run.started)] : [g.quiet.length, ago(g.quiet[0].started)]), g => {
  if (g.quiet) return h('p', { className: 'row one run dim' }, h('span', { className: 'mark' }), h('span', {}, g.quiet.length === 1 ? 'Looked, and nothing had changed' : `Looked ${g.quiet.length} times, and nothing had changed`), h('time', {}, ago(g.quiet[0].started)))
  const { run } = g
  const [sign, words] = went(run)
  const answer = h('div', { className: 'said agent' })
  if (run.status === 'done' && run.summary) rows(run) ? answer.append('The rows are under Records, below.') : markdown(answer, run.summary)
  const more = [
    run.coalesced_slots > 0 && `It stands for ${run.coalesced_slots + 1} runs, because the computer was off.`,
    run.ended && run.task && `Took ${span(run.duration_ms / 1000)}.`,
    (run.tokens_in || run.tokens_out) > 0 && `${(run.tokens_in + run.tokens_out).toLocaleString()} tokens.`,
  ].filter(Boolean).join(' ')
  const from = run.slot_key.startsWith('resume:') ? 'went on' : run.reason === 'manual' && 'started by you'
  return h('details', { className: 'run', 'data-run': run.id, open: opened.has(run.id), ontoggle: e => (e.target.open ? opened.add(run.id) : opened.delete(run.id)) }, h('summary', { className: 'row' }, h('span', { className: `mark ${{ '!': 'bad', '›': 'run' }[sign] || ''}` }), h('b', {}, moment(run.started), from ? h('span', { className: 'dim' }, `, ${from}`) : ''), h('time', {}, ago(run.started)), h('small', { dir: 'auto' }, words)),
    h('div', {},
      run.error && h('p', { className: 'now bad', dir: 'auto' }, line(run.error)),
      run.status === 'done' && run.summary && answer,
      run.diff && [h('p', { className: 'dim' }, 'What changed on the page'), changes(run.diff)],
      run.diff_blob && h('button', { type: 'button', className: 'link', onclick: e => whole(run, e.currentTarget) }, 'Show all of the change'),
      more && h('p', { className: 'dim' }, more),
      h('div', { className: 'acts' },
        run.task && h('button', { type: 'button', className: 'btn', onclick: () => page.go({ id: run.task }) }, 'Open the task'),
        run.resumable && h('button', { type: 'button', className: 'btn', onclick: () => attempt('run.resume', { id: run.id }) }, 'Go on where it stopped'))))
})
async function whole(run, button) {
  const parts = []
  for (let at = 0; ; ) {
    const got = await attempt('blob.get', { id: run.diff_blob, at })
    if (!got) return
    parts.push(Uint8Array.fromBase64(got.data))
    at += parts.at(-1).length
    if (got.last || !parts.at(-1).length) break
  }
  button.previousElementSibling.replaceWith(changes(await new Blob(parts).text()))
  button.remove()
}
/** A unified diff as before and after, with the letters that differ made strong. */
export function changes(text) {
  const out = []
  let gone = []
  let come = []
  const flush = () => {
    const pairs = gone.length === come.length
    const strong = (a, b) => {
      let [from, end] = [0, 0]
      while (from < a.length && a[from] === b[from]) from++
      while (end < a.length - from && end < b.length - from && a.at(-1 - end) === b.at(-1 - end)) end++
      // Half a word that differs is harder to read than the word.
      while (from && /\S/.test(a[from - 1])) from--
      while (end && /\S/.test(a[a.length - end])) end--
      return from + end < 3 ? [a] : [a.slice(0, from), h('b', {}, a.slice(from, a.length - end)), a.slice(a.length - end)]
    }
    gone.forEach((l, i) => out.push(h('div', { className: 'out', 'data-sign': '−' }, pairs ? strong(l, come[i]) : l)))
    come.forEach((l, i) => out.push(h('div', { className: 'in', 'data-sign': '+' }, pairs ? strong(l, gone[i]) : l)))
    ;[gone, come] = [[], []]
  }
  for (const l of text.split('\n')) {
    if (/^(---|\+\+\+) (before|after)/.test(l) || l === '' || l.startsWith('\\ No newline')) continue
    if (l[0] === '-') come.length && flush(), gone.push(l.slice(1))
    else if (l[0] === '+') come.push(l.slice(1))
    else {
      flush()
      if (l.startsWith('@@')) out.length && out.push(h('div', { className: 'gap' }, '…'))
      else out.push(h('div', { 'data-sign': '' }, l.replace(/^ /, '')))
    }
  }
  flush()
  return h('div', { className: 'diff', dir: 'auto', tabIndex: 0, role: 'group', 'aria-label': 'What changed: − before, + after' }, out)
}

// ---- its notes
function notes(id) {
  const place = 'notes:' + id
  let had = null
  const area = h('textarea', { rows: 3, 'aria-label': 'Its notes', dir: 'auto', placeholder: 'What it should keep in mind from run to run. It gets this with every run.', oninput: () => (drafts.write(place, area.value === had?.content ? '' : area.value), show()) })
  const save = h('button', { type: 'button', className: 'btn', onclick: () => keep() }, 'Save')
  const back = h('button', { type: 'button', className: 'btn', onclick: () => ((area.value = had.content), drafts.write(place, ''), show()) }, 'Undo the changes')
  const acts = h('div', { className: 'acts', hidden: true, style: 'margin-inline: var(--side)' }, save, back)
  const older = h('details', { hidden: true }, h('summary', { className: 'more' }), h('div'))
  const box = h('section', { className: 'notes', 'aria-label': 'Notes' }, h('h2', {}, 'Its notes'), area, acts, older)
  const show = () => (acts.hidden = !had || area.value === had.content)
  async function load(version) {
    const got = await call('routine.memory.get', { id, ...(version && { version }) }, { soon: true }).catch(() => null)
    if (!got || version) return got
    const mine = drafts.now(place).text
    if (!had || area.value === had.content) area.value = mine || got.content
    had = got
    const past = got.versions.filter(v => v.sha256 !== got.sha256)
    older.hidden = !past.length
    older.firstChild.textContent = `Earlier versions, ${past.length}`
    older.lastChild.replaceChildren(...past.map(v => {
      const node = h('details', { className: 'run' }, h('summary', { className: 'row one' }, h('span', { className: 'mark' }), h('span', {}, moment(v.at), v.note && v.note !== 'Before edit' ? `, ${line(v.note)}` : ''), h('time', {}, ago(v.at))))
      node.addEventListener('toggle', async () => {
        const old = node.open && !node.children[1] && (await load(v.id))
        if (old) node.append(h('div', {}, h('p', { className: 'dim' }, 'From then to now'), changes(old.diff_to_current), h('button', { type: 'button', className: 'btn', onclick: () => restore(v.id) }, 'Bring this one back')))
      })
      return node
    }))
    show()
    return got
  }
  async function keep(anyway) {
    // An agent or an editor may have written to the file since.
    const now = await call('routine.memory.get', { id }).catch(() => null)
    if (now && now.sha256 !== had.sha256 && !anyway) return tip('The notes changed since you opened them. Yours aren’t saved yet.', 'Save mine', () => keep(true))
    if (!(await attempt('routine.memory.put', { id, content: area.value }))) return
    drafts.write(place, '')
    had.content = area.value
    await load()
    tip('Saved. The one before is under earlier versions.')
  }
  async function restore(version) {
    if (!(await attempt('routine.memory.rollback', { id, version }))) return
    drafts.write(place, '')
    area.value = had.content
    await load()
    tip('Brought back.')
  }
  load()
  return { box, end() {} }
}
