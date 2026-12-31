// Where he writes: the text, what goes with it, and who gets it.
import { call, maybe, onState } from '../link.js'
import { allow, choose } from './apps.js'
import { put } from './blobs.js'
import { none, offer, ready, until, usage } from './plans.js'
import { number, reading, WORDS } from '../pages.js'
import { askLine, commands, page as pages } from './commands.js'
import { $, h, keyed, line, steady } from './dom.js'
import * as drafts from './drafts.js'
import { best, close as unpop, pop, popped } from './pop.js'
import { S, engines, onForgotten, skills, tool, touch } from './state.js'
import { full, share, silent, size } from './room.js'
import * as tabs from './tabs.js'

const box = $('box')
const form = $('composer')
const ACCESS = {
  guard: ['Asks first', 'Asks before it sends, pays, posts or deletes'],
  read: ['Reads only', 'Looks things up and changes nothing'],
  full: ['Full access', 'Reads anywhere and uses your saved sign-ins. Asks before it sends'],
}
// What he starts himself may do this unless he picks less. What an agent, a page or a routine starts does not come from here.
const USUAL = 'full'
let place = null
let data = {}
let page = null // the tab beside the panel, while it goes with the message
let beside = false // whether there can be one: only in the side panel
let sending = false
let sent = () => {}

const isNew = () => place?.startsWith('new')
const task = () => S.tasks.get(place)
/** In the panel the page beside it goes along with every message, a reply too: he writes about what he sees. */
export function setup(panel, after) {
  beside = panel
  sent = after
  if (!panel) return
  const look = () => lookBeside()
  chrome.tabs.onActivated.addListener(look)
  chrome.tabs.onUpdated.addListener((_, what, tab) => tab.active && (what.url || what.title) && look())
  addEventListener('focus', look)
}

export function go(to) {
  if (place === to) return
  // The box takes letters before the rest of the page is there. They go on from what he had written before.
  const early = place ? '' : box.value
  place = to
  take(drafts.now(to))
  if (early) {
    box.value += early
    keep()
    suggest()
  }
  newest()
  lookBeside()
}
const newest = () => {
  const to = place
  if (to) drafts.newest(to).then(d => d && place === to && take(d))
}
// Before there is a connection only this Chrome's own copy can be asked for.
onState(({ on }) => on && newest())
function take(draft) {
  data = draft.data || {}
  if (isNew() && !data.engine) data = { ...pick(drafts.now('new').data), ...data }
  if (box.value !== draft.text) {
    box.value = draft.text
    box.setSelectionRange(box.value.length, box.value.length)
  }
  draw()
}
const pick = ({ engine, model } = {}) => ({ ...(engine && { engine }), ...(model && { model }) })
const keep = () => place && drafts.write(place, box.value, data)
// Only drafts not yet saved by the daemon survive a reset here.
let revision = 0
onForgotten(() => {
  revision++
  if (place) {
    take(drafts.now(place))
    if (S.on) newest()
  }
})
drafts.onDraft((where, draft) => where === place && take(draft))

// ---- what goes along
const label = a => ({ tab: line(a.title) || a.url, group: `Tab group ${line(a.title)}, ${a.tabs?.length} tabs`, project: `In ${line(a.title)}`, task: `Task: ${line(a.title)}`, note: `Note: ${line(a.title)}`, fact: `Remembered: ${line(a.title)}`, page: `Saved page: ${line(a.title)}`, app: `${APPS[a.service] || line(a.service)}: ${line(a.title)}` })[a.kind]
let looks = 0
async function lookBeside() {
  const mine = ++looks
  const tab = beside && !data.nopage ? await tabs.looked().then(t => (tabs.web(t) ? t : null)) : null
  if (mine !== looks) return
  page = tab && { kind: 'tab', tab: tab.id, title: line(tab.title), url: tab.url }
  drawChips()
  if (!tab) return
  const chosen = await tabs.selection(tab)
  if (mine !== looks || !chosen || !page) return
  page.selection = chosen
  drawChips()
}
let attaching = Promise.resolve()
/** One after the other. A message waits for them. */
export const attach = a => (attaching = attaching.then(() => add(a)))
async function add(a) {
  const mark = async t => ({ ...t, start: await tabs.start() })
  a = a.kind === 'tab' ? await mark(a) : a.kind === 'group' ? { ...a, tabs: await Promise.all(a.tabs.map(mark)) } : a
  if (a.kind === 'project' && isNew()) data = { ...data, attach: (data.attach || []).filter(x => x.kind !== 'project') }
  const same = x => x.kind === a.kind && (x.id ?? x.tab ?? x.title) === (a.id ?? a.tab ?? a.title)
  if (page && same(page)) return
  data = { ...data, attach: [...(data.attach || []).filter(x => !same(x)), a] }
  keep()
  drawChips()
  if (a.kind === 'tab') owned(a)
}
/** A tab is one task's at a time. A copy of its text may go to another, and the tab too, when he says so. */
async function owned(a) {
  const { groups = {} } = await chrome.storage.local.get('groups')
  const [id] = Object.entries(groups).find(([id, g]) => id !== place && g.tabs.some(t => t.id === a.tab)) || []
  if (!id) return
  const title = line(S.tasks.get(id)?.title || groups[id].name).slice(0, 60)
  const to = task()
  tip(`This tab belongs to “${title}”. A copy of its text goes along, and the tab stays there.`, to && 'Hand it over', () => chrome.runtime.sendMessage({ give: a.tab, task: { id: to.id, title: to.title, state: to.state } }))
}
/** For a tab that isn't there as it was: he says which one takes its place. Nothing is guessed. */
async function instead(a, e) {
  const under = e.currentTarget
  const all = (await chrome.tabs.query({})).filter(tabs.web)
  const put = t => {
    data = { ...data, attach: data.attach.filter(x => what(x) !== what(a)) }
    attach({ kind: 'tab', tab: t.id, title: line(t.title) || a.title, url: t.url || a.url })
    box.focus()
  }
  pop([{ title: 'Open it again', small: a.url, run: async () => put(await chrome.tabs.create({ url: a.url, active: false })) },
    ...all.sort((x, y) => (y.url === a.url) - (x.url === a.url)).slice(0, 20).map(t => ({ title: line(t.title), small: t.url, run: () => put(t) }))], { under: under.isConnected ? under : $('box'), label: 'In its place' })
}
export function detach(a) {
  if (a === page) {
    data = { ...data, nopage: true }
    page = null
  } else data = { ...data, attach: data.attach.filter(x => x !== a) }
  keep()
  drawChips()
}
export const along = () => [...(data.attach || []), page].filter(Boolean)
const what = a => a.kind + (a.id ?? a.tab ?? a.title)
const chip = steady(a => a.total ?? a.may ?? JSON.stringify([label(a), a.url, a.selection?.length, a.takes, a.lost]), a => a.may
  ? h('li', {}, h('span', {}, a.may), h('button', { type: 'button', 'aria-label': `Take back ${a.may}`, onclick: () => (mayUse(a.id, a.denied ? null : { mode: 'none' }), box.focus()) }, '×'))
  : a.total
  ? h('li', {}, h('button', { type: 'button', className: a.over ? 'bad' : '', title: 'See exactly what goes along', onclick: () => pages.screen('leaving') }, a.total))
  : h('li', {}, h('span', { dir: 'auto', title: a.url || null }, label(a), a.selection ? `, with the ${a.selection.length} letters you selected` : ''), a.takes && h('small', {}, a.takes),
      a.kind === 'tab' && !a.lost && a.tab === page?.tab && /^https?:\/\/(localhost|127\.0\.0\.1|\[::1\])[:/]/.test(a.url) &&
        h('button', { type: 'button', className: 'again', onclick: () => pages.screen('qa') }, 'Check app'),
      a.lost && h('small', { className: 'bad' }, a.lost), a.lost && a.kind === 'tab' && h('button', { type: 'button', className: 'again', onclick: e => instead(a, e) }, 'Choose again'),
      h('button', { type: 'button', 'aria-label': `Remove ${label(a)}`, onclick: () => (detach(along().find(x => what(x) === what(a))), box.focus()) }, '×')))
let sizes = new Map()
let gone = new Map() // what → why it can't go along as it is
const missing = async a => (a.kind === 'tab' ? tabs.lost(a) : a.kind === 'group' ? ((await Promise.all(a.tabs.map(tabs.lost))).find(Boolean) || '') : '')
function drawChips() {
  // An answer to a question is words alone.
  const all = question()?.ask.free && !data.attach?.length ? [] : along()
  const bytes = all.reduce((n, a) => n + (sizes.get(what(a))?.bytes || 0), 0)
  const over = full(bytes)
  const may = Object.entries((isNew() && data.apps) || {}).map(([id, { mode }]) => ({ kind: 'may', id, denied: mode === 'none', may: `${APPS[id]}: ${mode === 'none' ? 'no access' : mode === 'ask' ? 'may read, asks to change' : 'may read'}` }))
  const rows = all.map(a => ({ ...a, lost: a === page ? '' : gone.get(what(a)) || '', takes: all.length > 1 && sizes.get(what(a)) ? share(sizes.get(what(a)).bytes) : '' }))
  if (bytes) rows.push({ kind: 'total', over, total: over ? `${share(bytes)}: too much, the last ones stay out` : `${share(bytes)} of the room${all.some(a => sizes.get(what(a))?.cut) ? ', shortened' : ''}` })
  keyed($('chips'), [...may, ...rows], what, chip)
  weighed(all)
}
let weighing = ''
/** Reads what there is only when it changed, and draws once more when it knows. */
async function weighed(all) {
  const sign = JSON.stringify([place, S.on, ...all.map(a => [what(a), a.url, a.selection?.length])])
  if (sign === weighing) return
  weighing = sign
  const out = new Map(await Promise.all(all.map(async a => [what(a), await missing(a)])))
  const got = new Map(await Promise.all(all.map(async a => [what(a), out.get(what(a)) || S.away && /tab|group/.test(a.kind) ? null : await size(a)])))
  if (sign !== weighing) return
  sizes = got
  gone = out
  drawChips()
}
/** Reads the pages now, so that the agent gets what he sees and not what they become. */
async function gather(items, addressOnly) {
  for (const a of items) {
    const why = await missing(a)
    if (why) throw (weighing = ''), drawChips(), new Error(`“${label(a)}” is ${why.replace('shows', 'a tab that shows')}. Choose it again or take it off. Nothing was sent.`)
  }
  const pages = await number()
  const read = async ({ start, ...t }) => {
    const tab = await chrome.tabs.get(t.tab).catch(() => null)
    // A tab may have gone on to another page since he pointed at it.
    if (!tab || !tabs.web(tab) || tab.incognito || new URL(tab.url).origin !== new URL(t.url).origin) throw new Error('The tab changed. Choose it again.')
    if (addressOnly) return { kind: 'tab', tab: tab.id, title: line(tab.title), url: tab.url }
    const text = await tabs.text(tab, silent(t) ? 300 : 2000)
    if (text?.pdf) {
      const { pdf } = await import('../pdf.js')
      return { ...t, ...await pdf(tab, pages) }
    }
    return { ...t, title: line(tab.title), url: tab.url, ...(text ? { text: await put('text/plain', tab.title, text, pages) } : { unread: true }) }
  }
  return Promise.all(items.map(async a => (a.kind === 'tab' ? read(a) : a.kind === 'group' ? { ...a, tabs: await Promise.all(a.tabs.map(read)) } : a)))
}

// ---- sending
/** What he wrote as it would go out now, with the pages read at this moment. Null when there is nothing. */
export async function prepare(now = false, bare = false) {
  const before = revision
  const written = box.value
  const text = written.trim()
  if (!text || !place) return null
  const [to, had] = [place, data]
  // The daemon can answer these itself. Do not copy a tab into the conversation just to read its address.
  let items = bare ? [] : along()
  const fresh = sending && isNew()
  const local = fresh && (page || none()) && !had.attach?.length && text.length <= 2000 && await maybe('task.local', { text, tab: !!page })
  if (fresh && none() && !local) throw new Error('Connect a plan first. Your text stays here.')
  if (local === 'memory') items = []
  const { got: all, pages } = items.some(a => a.kind === 'tab' || a.kind === 'group') ? await reading(() => gather(items, local === 'watch')) : { got: items }
  const missed = all.flatMap(a => a.tabs || a).filter(a => a.unread)
  const attach = all.filter(a => !(a.kind === 'project' && to.startsWith('new')))
  const used = [...text.matchAll(/(?:^|\s)\$([\w-]+)/g)].map(m => m[1]).filter(n => S.skills?.some(s => (s.name || s.id) === n))
  const more = { ...(attach.length && { attach }), ...(used.length && { skills: [...new Set(used)] }) }
  const project = all.find(a => a.kind === 'project')?.id || (to.startsWith('new:') ? to.slice(4) : undefined)
  const ask = to.startsWith('new')
    ? ['task.new', { text, ...(project && { project }), ...choice(), access: had.access || USUAL, data: more }]
    : ['task.send', { id: to, text, data: more, ...(now && { now }) }]
  return { ask, to, had, missed, before, pages, draft: { place: to, text: written, data: had } }
}
/** A new task may use his apps from its first word, so it is there before it gets that. */
async function withApps([, { text, data, ...rest }], apps) {
  const t = await call('task.new', { ...rest, title: line(text).slice(0, 80) })
  try {
    for (const [service, { mode, binding }] of Object.entries(apps)) await allow({ task: t.id }, { service, binding }, mode)
  } catch (e) {
    call('task.set', { id: t.id, archived: true }).catch(() => {})
    throw e
  }
  return ['task.send', { id: t.id, text, data }]
}
/** Sends what he wrote, or `made`, which he has looked at. Gives the task's id when it went. */
export async function submit(now = false, made = null) {
  if (sending || !(made || box.value.trim())) return
  if (!S.on) return tip('Bloodline isn’t running, so nothing was sent. Your text stays here.')
  if (!made && !now && place === 'new' && page && !data.attach?.length && pages.diagnose?.(page, box.value.trim())) return emptied()
  if (made && isNew() && none()) return tip('Connect a plan first. Your text stays here.')
  if (!made && !isNew() && (await answered(box.value.trim()))) return
  // A turn under way takes words only. With a page it would wait for the next turn, and he said now.
  const bare = now && page && !data.attach?.length && /working|asking/.test(task()?.state)
  sending = true
  drawFoot()
  try {
    await attaching
    const { ask: plain, to, had, missed, draft, before, pages } = made || (await prepare(now, bare))
    if (pages !== undefined && pages !== await number()) return tip(WORDS)
    if (before !== revision) return tip('History changed. Check the message again.')
    const ask = to.startsWith('new') && Object.keys(had.apps || {}).length ? await withApps(plain, had.apps) : plain
    if (before !== revision) return tip('History changed. Check the message again.')
    const answer = drafts.send(...ask, draft, pages)
    // The plan he chose is for the next task too. What this one may do is not.
    const next = to.startsWith('new') ? pick(had) : {}
    // What he typed while his pages were read is the start of the next one.
    const rest = place === to && box.value.startsWith(draft.text) ? box.value.slice(draft.text.length).trimStart() : ''
    drafts.write(to, rest, next)
    if (place === to) take({ text: rest, data: next })
    try {
      const got = await answer
      if (missed.length) tip(`Couldn’t read ${missed.map(m => m.title).join(', ')}. The agent got only the address.`)
      else if (bare) tip('It has this now, without the page. A page can only go with the next turn.')
      const id = ask[0] === 'task.new' ? got.id : ask[1].id
      sent(id, to)
      return id
    } catch (e) {
      if (e.code === 'forgot' || before !== revision) return tip(e.message)
      drafts.back(draft)
      if (place === to) take(drafts.now(to))
      tip(e.message)
    }
  } catch (e) {
    tip(e.message)
  } finally {
    sending = false
    lookBeside()
    drawFoot()
  }
}
/** Begins a task with words from elsewhere. What he had begun to write here, and what he had attached, stays and doesn't go along. */
export async function begin(text) {
  const had = { text: box.value, data }
  take({ text, data: pick(data) })
  const id = await submit()
  if (id) drafts.write('new', had.text, had.data)
  else if (had.text) take({ text: `${had.text}\n\n${text}`, data: had.data })
  if (!id) keep()
}
/** What he wrote has started something else than a message, so it isn't there to be sent again with the next one. */
function emptied() {
  drafts.write(place, '', data)
  take({ text: '', data })
}
/** It came to nothing: his words are there again, unless he has written others. */
export function again(text) {
  if (box.value) return
  box.value = text
  keep()
}
/** Set by the page: hands what he wrote to the question that is open in this task. */
let question = () => null
export const onQuestion = f => (question = f)
/** True when it was meant for the question, whether or not it could be answered. */
async function answered(text) {
  const card = question()
  if (!card) return false
  const said = await card.typed(text)
  if (said === null) {
    // It isn't an answer this question takes, so it is a message, and he hears why the question still stands.
    tip('This waits behind the question above, which takes only its own answers.')
    return false
  }
  if (said) tip(said)
  else emptied()
  return true
}
let tipping = 0
/** One line that goes away, with at most one thing to press. */
export function tip(words, act, run) {
  clearTimeout(tipping)
  $('tip').replaceChildren(h('span', {}, words), act ? h('button', { type: 'button', onclick: () => ($('tip').replaceChildren(), run()) }, act) : '')
  tipping = setTimeout(() => $('tip').replaceChildren(), act ? 10_000 : 6000)
}

// ---- who gets it
const named = m => (typeof m === 'string' ? { id: m, name: m } : { id: m.id, name: m.name || m.id })
/** For a new task: what he picked, or the first plan that is ready. */
export function choice() {
  // What he picked himself stays, and says so when it is used up. Otherwise one that can start now.
  const wanted = isNew() ? data.engine : drafts.now('new').data.engine
  const engine = ready().find(e => e.id === wanted) || ready().find(e => !until(e)) || ready()[0]
  if (!engine) return wanted ? pick(data) : {}
  const model = engine.models?.map(named).find(m => m.id === data.model)
  return { engine: engine.id, ...(model && { model: model.id }) }
}
/** For all new tasks from now on, wherever he is. */
export function use(engine) {
  const had = drafts.now('new')
  drafts.write('new', had.text, { ...had.data, engine, model: '' })
  if (isNew()) set({ engine, model: '' })
  touch()
}
function set(what) {
  if (isNew()) {
    data = { ...data, ...what }
    keep()
  } else call('task.set', { id: place, ...what }).catch(e => tip(e.message))
  drawFoot()
}
function models(e) {
  const at = isNew() ? choice() : task() || {}
  const all = (S.engines || []).flatMap(e =>
    !ready().includes(e)
      ? [offer(e)]
      : [{ title: e.name, right: usage(e), small: 'Its usual model', now: at.engine === e.id && !at.model, sign: at.engine === e.id && !at.model ? '✓' : '', run: () => set({ engine: e.id, model: '' }) },
         ...(e.models || []).map(named).map(m => ({ title: m.name, now: at.engine === e.id && at.model === m.id, sign: at.engine === e.id && at.model === m.id ? '✓' : '', run: () => set({ engine: e.id, model: m.id }) }))])
  if (box.value.trim()) all.push({ title: 'What leaves this computer', small: 'Look at all of it before you send', run: () => pages.screen('leaving') })
  pop(all, { under: e.currentTarget, label: 'Plan and model' })
  engines()
}
export function access(e) {
  const at = isNew() ? data.access || USUAL : task()?.access || 'guard'
  pop(Object.entries(ACCESS).map(([id, [title, small]]) => ({ title, small, now: id === at, sign: id === at ? '✓' : '', run: () => set({ access: id }) })), { under: e?.currentTarget || $('access'), label: 'What it may do' })
}
let footer = ''
export function drawFoot() {
  if (!place) return
  const t = task()
  const busy = t && /working|queued|asking/.test(t.state)
  const at = isNew() ? choice() : t || {}
  const engine = S.engines?.find(e => e.id === at.engine)
  const model = engine?.models?.map(named).find(m => m.id === at.model)?.name || at.model
  const who = !S.engines?.length ? null : [engine?.name || at.engine, model, until(engine) && usage(engine)].filter(Boolean).join(', ') || (none() ? 'Connect a plan' : 'Choose a plan')
  const may = ACCESS[isNew() ? data.access || USUAL : t?.access || 'guard'][0]
  const answers = !!question()?.ask.free
  const sign = JSON.stringify([who, may, busy, sending, S.on, isNew(), answers])
  if (sign === footer) return
  footer = sign
  const had = document.activeElement?.id
  $('foot').replaceChildren(...[
    who && h('button', { type: 'button', id: 'model', title: 'Plan and model', 'aria-haspopup': 'listbox', onclick: models }, who),
    h('button', { type: 'button', id: 'access', title: 'What it may do', 'aria-haspopup': 'listbox', onclick: access }, may),
    busy && !answers && h('button', { type: 'button', id: 'now', title: 'Hand it over now, not after this turn (Ctrl+Enter)', onclick: () => submit(true) }, 'Send now'),
    h('button', { type: 'submit', className: 'go', title: busy && !answers ? 'It gets this after the turn it is in' : null, disabled: sending || !S.on }, sending ? 'Sending' : answers ? 'Answer' : busy ? 'Queue' : 'Send', ' ', h('kbd', { 'aria-hidden': 'true' }, 'Enter')),
  ].filter(Boolean))
  if (had) $(had)?.focus()
}
export function draw() {
  drawChips()
  drawFoot()
  const t = task()
  box.placeholder = question()?.ask.free ? 'Answer the question above' : isNew() ? 'Give it work, or ask' : t && /working|queued/.test(t.state) ? 'Add to this while it works' : 'Reply'
}

// ---- @ $ and /
export const APPS = { gmail: 'Gmail', slack: 'Slack', notion: 'Notion', github: 'GitHub', calendar: 'Calendar' }
/** One mail, message or page out of his apps. He picks it, so the agent gets that one and no way in. */
async function inApp(service) {
  const name = APPS[service]
  const query = await askLine(`Find in ${name}`)
  if (!query) return
  tip(`Looking in ${name}, through your Codex plan`)
  const got = await call('app.search', { service, query, limit: 8 }).catch(e => ({ items: [], why: e.message }))
  if (!got.items.length) return tip(line(got.why) || `${name} has nothing for “${query}”.`)
  $('tip').replaceChildren()
  pop(got.items.map(i => ({ title: line(i.title), small: line(i.text).slice(0, 140), run: () => (attach({ kind: 'app', service: i.service || service, id: i.id, title: line(i.title), time: i.time, text: i.text }), box.focus()) })), { under: $('access'), label: `Found in ${name}` })
}
/** Remembers for a task that isn't there yet what it may do. */
function mayUse(service, may) {
  const { [service]: _, ...rest } = data.apps || {}
  data = { ...data, apps: may ? { ...rest, [service]: may } : rest }
  if (!Object.keys(data.apps).length) delete data.apps
  keep()
  drawChips()
}
/** Lets this task into one of his apps, with the choice below the box. */
const letIn = service => {
  const of = isNew() ? (place.startsWith('new:') ? { project: place.slice(4) } : {}) : { task: place }
  return choose(service, of, $('access'), async (app, mode) => {
    box.focus()
    if (isNew()) return mayUse(service, { mode, binding: app.binding })
    const was = app.mode
    try {
      await allow(of, app, mode)
      tip(mode === 'none' ? `No access to ${APPS[service]} any more.` : `This task ${mode === 'ask' ? 'may read' : 'may only read'} ${APPS[service]}, from your next message on.`, was !== mode && 'Undo', () => allow(of, app, was).catch(e => tip(e.message)))
    } catch (e) {
      tip(e.message)
    }
  })
}
const typed = () => box.value.slice(0, box.selectionStart).match(/(^|\s)([@$/])([^\s@$/]*)$/)
const sets = {
  '@': async () => {
    const [all, groups] = await Promise.all([chrome.tabs.query({}), chrome.tabGroups.query({})])
    const web = all.filter(tabs.web)
    const tab = t => ({ kind: 'tab', tab: t.id, title: line(t.title), url: t.url })
    const apps = ready().some(e => tool(e.id) === 'codex') ? Object.entries(APPS).map(([id, name]) => ({ sign: '@', title: name, right: 'app', small: 'Find one thing in it, through your Codex plan', run: () => inApp(id) })).concat(Object.entries(APPS).map(([id, name]) => ({ sign: '@', title: `Let ${isNew() ? 'the new' : 'this'} task use ${name}`, right: 'access', small: 'You choose what it may do', also: id, run: () => letIn(id) })))
      : Object.entries(APPS).map(([id, name]) => ({ sign: '@', title: name, right: 'app', small: 'Reached through your Codex plan, which isn’t connected yet', run: () => pages.screen('setup', 'plans') }))
    return [
      ...web.sort((a, b) => (b.lastAccessed || 0) - (a.lastAccessed || 0)).map(t => ({ sign: '@', title: line(t.title) || t.url, right: new URL(t.url).host, also: t.url, thing: tab(t) })),
      ...groups.map(g => ({ g, tabs: web.filter(t => t.groupId === g.id) })).filter(x => x.tabs.length).map(({ g, tabs }) => ({ sign: '@', title: line(g.title) || 'Tab group', right: `${tabs.length} tabs`, thing: { kind: 'group', id: g.id, title: line(g.title), tabs: tabs.map(tab) } })),
      ...[...S.projects.values()].filter(p => !p.archived).map(p => ({ sign: '@', title: line(p.name), right: 'project', thing: { kind: 'project', id: p.id, title: line(p.name) } })),
      ...[...S.tasks.values()].filter(t => t.id !== place).sort((a, b) => b.changed - a.changed).map(t => ({ sign: '@', title: line(t.title), right: 'task', thing: { kind: 'task', id: t.id, title: line(t.title) } })),
    ].map(i => ({ ...i, run: () => attach(i.thing) })).concat(apps)
  },
  $: async () => (await skills()).map(s => ({ sign: '$', title: s.name || s.id, small: line(s.what || s.description), word: `$${s.name || s.id} `, run: () => {} })),
  '/': async () => [
    ...(await maybe('show.list').catch(() => null) || []).map(j => ({ title: j.name, small: 'Recorded job', run: () => pages.screen('show', j.name) })),
    ...commands(),
  ].map(c => ({ sign: '/', title: c.title, right: c.key, small: c.small, also: c.also, run: c.run })),
}
/** Notes, facts and saved pages, found by what is in them too. One letter says too little. */
async function kept(typed) {
  if (typed.length === 1) return []
  const picked = await maybe('memory.pick', { query: typed }).catch(() => null)
  const got = picked ?? (await maybe('memory.search', { query: typed, prefix: true, kinds: ['note', 'memory', 'snapshot'], limit: 12 }).catch(() => null))
  const KINDS = { note: ['note', 'note'], memory: ['fact', 'remembered'], fact: ['fact', 'remembered'], snapshot: ['page', 'saved page'], page: ['page', 'saved page'] }
  return (Array.isArray(got) ? got : got?.hits || got?.items || []).filter(d => KINDS[d.kind] && d.id).slice(0, 12).map(d => {
    const [kind, right] = KINDS[d.kind]
    const thing = { kind, id: d.id, title: line(d.title) || line(d.snippet).slice(0, 80), ...(d.url && { url: d.url }) }
    return { sign: '@', title: thing.title, right, small: line(d.snippet).slice(0, 140), thing, run: () => attach(thing) }
  })
}
const NAMES = { '@': 'Tabs, notes, projects and tasks', $: 'Skills', '/': 'Commands' }
let asked = 0
let shown = 0 // the letters the list is for
let early = [] // Enter, pressed before the list for his last letter was there: once to pick, and perhaps once more to send
async function suggest() {
  const mine = ++asked
  const m = typed()
  // A slash is a command only at the start: elsewhere it is part of a path or a date.
  if (!m || (m[2] === '/' && m.index + m[1].length > 0)) return (shown = mine), popped()?.under || unpop()
  const more = m[2] === '@' && kept(m[3])
  const items = best(m[3], await sets[m[2]](), 30).filter(i => i.thing || m[2] !== '@' || m[3].length > 1)
  if (mine !== asked) return
  offerAll(m[2], items)
  shown = mine
  const pressed = early
  early = []
  if (pressed.length) return pressed.forEach(e => popped()?.key(e) || submit())
  // Below what is there, so that nothing moves under his hand.
  const found = more && (await more)
  if (mine === asked && found?.length && (!items.length || popped()?.box === box)) offerAll(m[2], [...items.slice(0, 18), ...found])
}
function offerAll(sign, items) {
  if (!items.length) return unpop()
  const at = popped()?.box === box ? popped().at() : 0
  const list = pop(items.map((i, n) => ({ ...i, now: n === at, word: null, thing: null, run: () => {
    const [to, now] = [box.selectionStart, typed()]
    if (now) box.setRangeText(i.word || '', to - now[2].length - now[3].length, to, 'end')
    keep()
    box.focus()
    i.run()
  } })), { box, label: NAMES[sign] })
  // How much of the room each takes, for those he sees. A page is read for it, so not for all.
  if (sign === '@') items.forEach(async (i, n) => {
    if (!i.thing) return
    if (n > 7 && !/note|fact|page/.test(i.thing.kind)) return
    const s = S.away && /tab|group/.test(i.thing.kind) ? null : await size(i.thing)
    const at = s && popped() === list && list.node.children[n]?.querySelector('time')
    if (at) at.textContent = `${i.right}, ${share(s.bytes)}`
  })
}

box.addEventListener('input', () => {
  keep()
  suggest()
})
box.addEventListener('blur', () => popped() && !popped().under && unpop())
box.addEventListener('keydown', e => {
  if (/^(Enter|Tab)$/.test(e.key) && !e.shiftKey && !e.isComposing && shown !== asked) return e.preventDefault(), void early.push(e)
  if (popped()?.key(e) || e.isComposing) return
  if (e.key === 'Enter' && !e.shiftKey && !e.altKey) {
    if (e.ctrlKey && e.shiftKey) return
    e.preventDefault()
    submit(e.ctrlKey || e.metaKey)
  } else if (e.key === 'Backspace' && !box.value && along().length) {
    e.preventDefault()
    detach(along().at(-1))
  }
})
form.addEventListener('submit', e => (e.preventDefault(), submit()))
