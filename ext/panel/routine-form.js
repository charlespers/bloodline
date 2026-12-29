// Setting up a routine: he says it in one box, sees what was understood, and puts right what is wrong. Changing one uses the same fields.
import { call } from '../link.js'
import { reading } from '../pages.js'
import { askLine } from './commands.js'
import { h, line } from './dom.js'
import { tip } from './composer.js'
import * as drafts from './drafts.js'
import { digests } from './due.js'
import { offers, ready } from './plans.js'
import { fits, pop } from './pop.js'
import { describe, shape } from './records.js'
import { attempt, limits, several } from './routines.js'
import { editable, interval, read, web as full, when, words } from './say.js'
import { S, tool, touch } from './state.js'
import { looked, web } from './tabs.js'

const WAIT = 120
const ACCESS = { guard: ['Asks first', 'Asks before it sends, pays, posts or deletes'], read: ['Reads only', 'Reads the addresses named here and changes nothing'], full: ['Full access', 'Does everything without asking, also when you aren’t there'] }
const LINKS = { claude: 'https://www.anthropic.com/legal/consumer-terms', codex: 'https://openai.com/policies/row-terms-of-use/', agy: 'https://antigravity.google/terms' }
const RULES = {
  claude: 'Anthropic’s terms don’t allow automated use of a personal plan, except where Anthropic permits it. Claude Code’s own rules expect ordinary, individual use.',
  codex: 'OpenAI’s terms don’t allow taking data or answers out of a personal plan automatically.',
  agy: 'Google’s terms allow running its own tool as it comes, and nothing that passes the plan on.',
}
/** A plan as a routine sees it: its name, and the vendor's rule for work without him. Without a rule nobody's terms are touched. */
export function plan(id) {
  const e = Array.isArray(S.engines) && S.engines.find(e => e.id === id)
  return { name: line(e?.name || id || 'None'), rule: RULES[tool(id)] || '' }
}
const EXAMPLE = 'every weekday at 8 look at example.com/status and tell me if anything changed'
const BRIEF = { name: 'Evening brief', instructions: 'Collects what quiet routines found.', schedule: 'every day at 18:00', trigger: { digest: true }, engine: 'none', access: 'read' }

/** `routine` is the one to change; without it he makes a new one. */
export function form({ routine = null, close, made }) {
  const place = 'routine'
  const own = new Set() // the fields he has set himself: the sentence doesn't change them any more
  const d = routine ? { ...structuredClone(routine), does: routine.instructions, start: null } : { kind: 'time', trigger: {}, access: 'guard', delivery: 'task', project: null, model: null }
  d.budget ||= {}
  let got = { assumed: [], unclear: [], missing: [] } // what the sentence gave
  let next = null // the next times, or the Fault that says why there are none
  let perDay = 0
  let pages
  let from = '' // where an address came from that he didn't write
  let failed = null // { field, words }: what the daemon said to it
  let sending = false
  let timer = 0
  const needsPage = () => d.kind === 'page' || (d.kind === 'time' && (got.missing.includes('url') || 'url' in d.trigger))
  const set = (field, value, rest) => {
    own.add(field)
    failed = null
    Object.assign(d, value === undefined ? rest : { [field]: value })
    draw()
  }

  const say = h('textarea', { className: 'say', rows: 2, 'aria-label': 'What should happen, and when', placeholder: EXAMPLE, dir: 'auto', spellcheck: true, oninput: () => (drafts.write(place, say.value), sentence()), onkeydown: e => {
    if (e.key !== 'Enter' || e.shiftKey || e.isComposing) return
    e.preventDefault()
    const first = wrong()[0]
    if (first) (inputs[first.field] || go).focus()
    else go.focus()
  } })
  const input = (field, label, more) => h('input', { 'aria-label': label, dir: 'auto', autocomplete: 'off', spellcheck: false, ...more })
  const inputs = {
    when: input('when', 'When it runs', { oninput: e => time(e.target.value) }),
    url: input('url', 'Address of the page', { placeholder: 'https://', oninput: e => ((from = ''), own.add('url'), (d.trigger = { ...d.trigger, url: e.target.value.trim() }), (failed = null), draw()) }),
    folder: input('folder', 'Folder', { placeholder: '~/Downloads', oninput: e => (own.add('folder'), (d.trigger = { ...d.trigger, folder: e.target.value.trim() }), (failed = null), draw()) }),
    glob: input('glob', 'Names of the files', { placeholder: 'All files, or a pattern like *.pdf', oninput: e => (own.add('glob'), (d.trigger = { ...d.trigger, glob: e.target.value.trim() || '*' }), draw()) }),
    does: h('textarea', { rows: 2, 'aria-label': 'What it does', dir: 'auto', oninput: e => set('does', e.target.value) }),
    name: input('name', 'Name', { oninput: e => set('name', e.target.value) }),
  }
  const choose = (label, run) => h('button', { type: 'button', className: 'choose', 'aria-haspopup': 'listbox', title: label, 'aria-label': label, onclick: run })
  const buttons = {
    task: choose('Which task', e => pop([
      { title: 'After every task', now: !d.trigger.task && !d.trigger.project, run: () => after({}) },
      ...[...S.projects.values()].filter(p => !p.archived).map(p => ({ title: `After each task in ${line(p.name)}`, run: () => after({ project: p.id }) })),
      ...[...S.tasks.values()].sort((a, b) => b.changed - a.changed).slice(0, 40).map(t => ({ title: line(t.title), right: 'once', now: d.trigger.task === t.id, run: () => after({ task: t.id, once: true }) })),
    ], { under: e.currentTarget, label: 'Which task' })),
    gate: choose('When the agent starts', e => pop([
      { title: 'Only when the page changed', small: 'Looking costs nothing. The agent gets just the change', now: d.kind === 'page', run: () => gate(true) },
      { title: 'Every time', small: 'Uses your plan each time', now: d.kind === 'time', run: () => gate(false) },
    ], { under: e.currentTarget, label: 'When the agent starts' })),
    plan: choose('Plan and model', e => pop([
      ...ready().flatMap(p => [{ title: line(p.name), small: 'Its usual model', now: d.engine === p.id && !d.model, run: () => set('engine', undefined, { engine: p.id, model: null }) },
        ...(p.models || []).map(m => ({ id: m.id || m, name: m.name || m })).map(m => ({ title: m.name, now: d.engine === p.id && d.model === m.id, run: () => set('engine', undefined, { engine: p.id, model: m.id }) }))]),
      ...offers(),
    ], { under: e.currentTarget, label: 'Plan and model' })),
    access: choose('What it may do', e => pop(Object.entries(ACCESS).map(([id, [title, small]]) => ({ title, small, now: d.access === id, run: () => set('access', id) })), { under: e.currentTarget, label: 'What it may do' })),
    result: choose('Where the result goes', e => pop([
      { title: 'A new task each time', now: d.delivery === 'task', run: () => set('delivery', 'task') },
      { title: 'One task of its own', small: 'All results in one place, and it remembers the ones before', now: d.delivery === 'own', run: () => set('delivery', 'own') },
      { title: 'The brief', small: brief() ? `Collected ${words(brief().schedule).replace(/^E/, 'e')}` : 'All quiet results in one text, each day at 18:00', now: d.delivery === 'digest', run: () => set('delivery', 'digest') },
      ...[...S.tasks.values()].filter(t => t.engine === d.engine).sort((a, b) => b.changed - a.changed).slice(0, 20).map(t => ({ title: `Into: ${line(t.title)}`, now: d.delivery === 'append' && d.target_task === t.id, run: () => set('delivery', undefined, { delivery: 'append', target_task: t.id, access: t.access, model: t.model }) })),
    ], { under: e.currentTarget, label: 'Where the result goes' })),
    answer: choose('What it answers with', async e => {
      const under = e.currentTarget
      const all = await call('schema.list').catch(() => [])
      pop([
        { title: 'Text', now: !d.trigger.schema, run: () => answers(null) },
        ...all.map(s => ({ title: `Rows: ${line(s.name)}`, small: describe(s), now: d.trigger.schema === s.name, run: () => answers(s.name) })),
        { sign: '+', title: 'Rows of a new table', small: 'Each row is checked before it is kept', run: async () => {
          const said = await askLine('Prices: name, price number, link')
          const made = said && shape(said)
          if (said && !made) return tip('Write its name, a colon, and the columns. For example: Prices: name, price number, link.')
          const s = made && (await attempt('schema.put', made))
          if (s) answers(s.name)
        } },
      ], { under, label: 'What it answers with' })
    }),
    project: choose('Project', e => pop([{ title: 'No project', now: !d.project, run: () => set('project', '') }, ...[...S.projects.values()].filter(p => !p.archived).map(p => ({ title: line(p.name), small: p.folder, now: d.project === p.id, run: () => set('project', p.id) }))], { under: e.currentTarget, label: 'Project' })),
    missed: choose('If the computer was off', () => set('catch_up', d.catch_up === false)),
  }
  const number = (field, label) => h('input', { type: 'number', min: 1, 'aria-label': label, oninput: e => {
    const had = budget() // the usual ones, until he sets one
    own.add('budget')
    d.budget = { ...had, [field]: e.target.value > 0 ? +e.target.value : undefined }
    draw()
  } })
  const caps = { minutes_run: number('minutes_run', 'Minutes'), runs_day: number('runs_day', 'Runs in a day'), tokens_run: number('tokens_run', 'Tokens') }

  // ---- the rows
  const hint = {}
  const field = (name, label, ...kids) => {
    hint[name] = h('small', { role: 'status' })
    return h('div', { className: 'field' }, h('span', { className: 'name' }, label), kids, hint[name])
  }
  const suggest = h('div', { className: 'offers' })
  const fields = {
    when: field('when', 'When', inputs.when),
    url: field('url', 'Page', inputs.url, suggest),
    folder: field('folder', 'Folder', inputs.folder),
    glob: field('glob', 'Files', inputs.glob),
    task: field('task', 'After', buttons.task),
    gate: field('gate', 'Starts', buttons.gate),
    does: field('does', 'Does', inputs.does),
    engine: field('engine', 'Plan', h('span', {}, buttons.plan, ', ', buttons.access)),
  }
  const more = h('details', {}, h('summary', { className: 'more' }),
    field('name', 'Name', inputs.name), field('result', 'Result', buttons.result),
    field('answer', 'Answers', buttons.answer),
    field('limits', 'Limits', h('span', {}, 'Stop a run after ', caps.minutes_run, ' min'), h('span', {}, 'Stop a run at ', caps.tokens_run, ' tokens'), h('span', {}, 'Pause after ', caps.runs_day, ' runs in a day')),
    field('missed', 'If missed', buttons.missed), field('project', 'Project', buttons.project))
  const go = h('button', { type: 'button', className: 'btn go', onclick: () => submit() })
  const what = h('small', { role: 'status', style: 'align-self: center' })
  const rule = h('p', { className: 'dim', style: 'margin-block: 10px; font-size: 12px' })
  const body = h('div', { className: 'work', style: 'padding: 6px 0 0' }, Object.values(fields), more, rule, h('div', { className: 'acts' }, go, h('button', { type: 'button', className: 'btn', onclick: () => leave() || close() }, routine ? 'Leave it as it was' : 'Clear'), what))
  const box = h('div', { onkeydown: e => {
    if (!(e.ctrlKey || e.metaKey) || e.key !== 'Enter' || e.shiftKey) return
    e.preventDefault()
    e.stopPropagation()
    submit()
  } }, routine ? null : say, body)
  const busy = () => !!routine || !!say.value.trim()

  // ---- what the sentence says
  function sentence() {
    if (!say.value.trim()) {
      own.clear()
      from = ''
    }
    got = read(say.value, { tasks: [...S.tasks.values()].map(t => ({ id: t.id, title: t.title })), projects: [...S.projects.values()].filter(p => !p.archived).map(p => ({ id: p.id, title: p.name })) })
    if (own.has('gate') && ['page', 'time'].includes(got.kind)) got.kind = d.kind
    d.kind = got.kind
    if (!own.has('when')) [d.schedule, d.start] = [got.schedule, got.start]
    const mine = Object.fromEntries(['url', 'folder', 'glob'].filter(k => own.has(k)).map(k => [k, d.trigger[k]]))
    if (own.has('answer') && d.trigger.schema) mine.schema = d.trigger.schema
    d.trigger = own.has('task') ? d.trigger : { ...got.trigger, ...mine }
    if (own.has('when')) d.once ? (d.trigger.once = true) : delete d.trigger.once
    if (!own.has('does')) d.does = got.does
    if (!own.has('name')) d.name = got.name
    failed = null
    if (!own.has('url')) {
      from = ''
      pages = undefined
      if (needsPage() && !d.trigger.url) guess(got.subject)
      else { guessed = null; suggest.replaceChildren() }
    }
    ask()
    draw()
    touch()
  }
  /** The field for the time takes the same words as the sentence. */
  function time(text) {
    own.add('when')
    failed = null
    const t = when(text)
    got = { ...got, assumed: t.assumed, unclear: t.unclear, missing: got.missing.filter(m => m !== 'when') }
    ;[d.schedule, d.start, d.once] = [t.schedule, t.start, t.once]
    if (t.rest.replace(/[\s\u0001,.]/g, '') && !t.unclear.length) (got.unclear = [{ words: line(t.rest.replace(/\u0001/g, ' ')), why: 'I don’t know this part.' }]), (d.schedule = null)
    const { once, ...rest } = d.trigger
    d.trigger = d.once ? { ...rest, once: true } : rest
    ask()
    draw()
  }
  function ask() {
    clearTimeout(timer)
    next = null
    perDay = 0
    if (!d.schedule) return
    const schedule = d.schedule
    timer = setTimeout(async () => {
      const every = interval(schedule)
      let times
      if (d.start) times = [0, 1, 2].map(i => d.start + i * every)
      else {
        const all = await call('routine.preview', { schedule, count: 20, ...(d.tz && { tz: d.tz }) }, { soon: true }).catch(e => e)
        if (d.schedule !== schedule) return
        times = all.next?.map(t => t.at)
        if (!times) next = all
        else if (times.length > 1) perDay = every ? 86400 / every : times.filter(t => t < times[0] + 86400).length
      }
      if (times) next = times.slice(0, d.trigger.once ? 1 : 3)
      draw()
    }, WAIT)
  }

  // ---- the page he means, when he only said "the status page"
  let guessed = null
  async function guess(subject) {
    const request = guessed = {}
    suggest.replaceChildren()
    const stale = () => guessed !== request || own.has('url') || d.trigger.url
    const use = (t, sure) => {
      if (stale()) return
      pages = capture.pages
      d.trigger = { ...d.trigger, url: t.url }
      from = sure ? `From your open tab “${line(t.title).slice(0, 60)}”.` : ''
      if (!sure) own.add('url')
      if (!own.has('name')) d.name = got.name
      suggest.replaceChildren()
      failed = null
      draw()
      if (!sure) inputs.url.focus()
    }
    const capture = await reading(() => Promise.all([looked(), chrome.tabs.query({})])).catch(() => null)
    if (!capture || stale()) return
    const [mine, open] = capture.got
    if (subject === 'this' && web(mine) && !mine.incognito) return use(mine, true)
    const tabs = open.filter(t => web(t) && !t.incognito).sort((a, b) => (b.id === mine?.id) - (a.id === mine?.id) || (b.lastAccessed || 0) - (a.lastAccessed || 0))
    const like = subject && subject !== 'this' ? tabs.filter(t => fits(subject, `${t.title} ${t.url}`)) : []
    if (new Set(like.map(t => t.url)).size === 1) return use(like[0], true)
    const show = list => suggest.replaceChildren(...list.map(t => h('button', { type: 'button', title: t.url, onclick: () => use(t) }, line(t.title) || t.url, h('span', {}, `  ${new URL(t.url).host}`))))
    show([...new Set([...like, ...tabs])].slice(0, 5))
    const before = subject && (await call('history.search', { query: subject, kinds: ['history', 'bookmark'], limit: 5 }).catch(() => null))
    if (stale() || !before?.hits?.length) return
    const seen = new Set()
    show([...like, ...before.hits.filter(web), ...tabs].filter(t => !seen.has(t.url) && seen.add(t.url)).slice(0, 6))
  }
  function after({ task, project, once }) {
    own.add('task')
    d.trigger = { ...(d.trigger.schema && { schema: d.trigger.schema }), ...(d.trigger.states && { states: d.trigger.states }), ...(task && { task }), ...(project && { project }), ...(once && { once }) }
    got.missing = got.missing.filter(m => m !== 'task')
    draw()
  }
  function answers(schema) {
    own.add('answer')
    const { schema: _, ...rest } = d.trigger
    d.trigger = schema ? { ...rest, schema } : rest
    draw()
  }
  function gate(on) {
    own.add('gate')
    const url = d.trigger.url || d.does.match(/https?:\/\/[^\s,;)>"”]+/)?.[0]
    d.kind = on ? 'page' : 'time'
    d.trigger = { ...(d.trigger.schema && { schema: d.trigger.schema }), ...(d.trigger.once && { once: true }), ...(url && { url }) }
    if (!on && url) d.does = d.does.replace(url, 'this page')
    draw()
  }
  const brief = () => [...S.routines.values()].find(r => digests(r) && r.enabled)

  // ---- what is wrong with it
  function wrong() {
    const out = got.unclear.map(u => ({ field: ['page', 'time'].includes(d.kind) ? 'when' : 'does', words: `“${u.words}”: ${u.why}` }))
    if (!out.length && ['page', 'time'].includes(d.kind) && !d.schedule) out.push({ field: 'when', words: 'When should it run? For example: every weekday at 8, every 2 hours, on the 1st at 9, tomorrow at 7.' })
    if (next instanceof Error && next.code !== 'off') out.push({ field: 'when', words: next.message })
    if (needsPage()) {
      const value = d.trigger.url || ''
      const url = URL.parse(/^localhost:\d+/i.test(value) ? full(value) : value)
      if (!url || !web({ url: url.href }) || url.username || url.password || /\s/.test(value)) out.push({ field: 'url', words: value ? 'Give a web address without spaces or a sign-in.' : 'Which page is it? Pick one, or paste its address.' })
    }
    if (d.kind === 'file' && !d.trigger.folder) out.push({ field: 'folder', words: 'Which folder?' })
    if (d.kind === 'task' && got.missing.includes('task')) out.push({ field: 'task', words: got.subject ? `No task here is called “${line(got.subject)}”. Pick one.` : 'Which task?' })
    if (!d.does?.trim()) out.push({ field: 'does', words: 'What should the agent do then?' })
    if (!digests(d) && !d.engine) out.push({ field: 'engine', words: 'Connect a plan first. The agent runs on it.' })
    if (failed) out.push(failed)
    return out
  }
  const put = (node, value) => document.activeElement !== node && node.value !== (value ?? '') && (node.value = value ?? '')
  let drawn = ''
  function draw() {
    body.hidden = !busy()
    if (body.hidden) return
    if (!routine && !own.has('engine')) {
      const at = ready().find(e => e.id === drafts.now('new').data.engine) || ready()[0]
      d.engine = at?.id || null
      if (d.model && !at?.models?.some(m => (m.id || m) === d.model)) d.model = null
    }
    const bad = wrong()
    const sign = JSON.stringify([d, bad, got.assumed, next?.message || next, perDay, from, sending, S.engines?.map(e => [e.id, e.enabled]), S.projects.size, [...own], routine && 1])
    if (sign === drawn && document.activeElement !== inputs.when) return
    drawn = sign
    const show = { when: ['time', 'page'], url: ['page'], folder: ['file'], glob: ['file'], task: ['task'], gate: ['time', 'page'] }
    for (const [k, node] of Object.entries(fields)) node.hidden = show[k] ? !show[k].includes(d.kind) : digests(d)
    fields.url.hidden = !needsPage()
    fields.does.hidden = digests(d)
    fields.gate.hidden ||= !(d.trigger.url || /https?:\/\//.test(d.does || ''))
    put(inputs.when, d.schedule ? spoken(d) : own.has('when') || !got.unclear.length ? inputs.when.value : '')
    for (const k of ['url', 'folder', 'glob']) put(inputs[k], k === 'glob' && d.trigger.glob === '*' ? '' : d.trigger[k])
    put(inputs.does, d.does)
    put(inputs.name, d.name)
    for (const [k, node] of Object.entries(caps)) document.activeElement !== node && (node.value = budget()[k] ?? '')
    buttons.task.textContent = d.trigger.task ? line(S.tasks.get(d.trigger.task)?.title || 'A task') : got.missing.includes('task') ? 'Pick a task' : d.trigger.project ? `Each task in ${line(S.projects.get(d.trigger.project)?.name)}` : 'Every task'
    buttons.gate.textContent = d.kind === 'page' ? 'Only when the page changed' : 'Every time'
    buttons.plan.textContent = [plan(d.engine).name, d.model].filter(Boolean).join(', ')
    if (!d.engine) buttons.plan.textContent = 'Connect a plan'
    buttons.access.textContent = ACCESS[d.access][0]
    buttons.result.textContent = d.delivery === 'append' ? `Into “${line(S.tasks.get(d.target_task)?.title || 'a task')}”` : { task: 'A new task each time', own: 'One task of its own', digest: 'The brief' }[d.delivery]
    buttons.answer.textContent = d.trigger.schema ? `Rows: ${line(d.trigger.schema)}` : 'Text'
    buttons.missed.textContent = d.catch_up === false ? 'Leaves it out' : 'Runs once when the computer is on again'
    buttons.project.textContent = d.project ? line(S.projects.get(d.project)?.name) : 'No project'
    more.firstChild.textContent = `Name, result, limits: ${[line(d.name), buttons.result.textContent.toLowerCase(), limits(budget()).split('. ')[0].toLowerCase().replace(/\.$/, '')].filter(Boolean).join(', ')}`

    const words = {
      // The line is there from the start, so that nothing moves away under the mouse when the times arrive.
      when: [next?.length ? `Next: ${d.trigger.once ? `${several(next)}, once` : several(next)}` : d.schedule && !next && '\u00a0', ...got.assumed].filter(Boolean),
      url: [from, d.kind === 'time' && d.trigger.url && d.access !== 'full' && 'It can read this page each time. “Allow for this routine” also lets it read other pages on this site. That choice never allows sign-ins or sends.'],
      task: [d.trigger.task && (d.trigger.once ? 'Once, the next time it’s done.' : 'Each time it’s done.')],
      glob: d.kind === 'file' ? got.assumed : [],
      gate: [d.kind === 'page' ? 'Looking uses no plan. The agent starts only when the text is different, and gets the change.' : perDay > 24 ? '' : 'The agent starts each time, on your plan.'],
      engine: [perDay > 24 && d.kind === 'time' && `About ${Math.round(perDay)} runs a day, each one on your plan.`],
      result: [d.delivery === 'digest' && `You find it under Routines${brief() ? '' : '. A routine “Evening brief” is made for it, each day at 18:00'}.`],
      limits: [caps.runs_day.value && 'Then it stays off until you turn it on.'],
      answer: [d.trigger.schema && 'Rows that don’t fit are not kept, and the run says which.'], missed: [], project: [], name: [], folder: [d.trigger.folder && 'Files that are there now don’t count. New ones start it as they come.'], does: [],
    }
    for (const [k, node] of Object.entries(hint)) {
      const mine = bad.filter(b => b.field === k)
      node.className = mine.length ? 'bad' : k === 'engine' && words.engine[0] || (k === 'when' && got.assumed.length) ? 'note' : ''
      node.textContent = [...mine.map(b => b.words), ...(mine.length && k !== 'when' ? [] : words[k])].filter(Boolean).join(' ')
      inputs[k]?.classList.toggle('wrong', !!mine.length && (k !== 'does' || !!d.does))
    }
    const { rule: terms, name } = plan(d.engine)
    // Said in full until he has turned one on with this plan. After that he knows.
    const told = [...S.routines.values()].some(r => r.engine === d.engine && r.plan_ok)
    rule.replaceChildren(...(digests(d) || !terms ? [] : told ? [`It runs on your ${name} plan, also when you aren’t there.`]
      : [`It runs on your own ${name} plan, also when you aren’t there. ${terms} If that fits what you have in mind, turn it on. `, h('a', { href: LINKS[tool(d.engine)] }, 'Read the terms')]))
    go.replaceChildren(sending ? 'Saving' : routine ? 'Save' : 'Turn it on', h('kbd', { 'aria-hidden': 'true' }, 'Ctrl+Enter'))
    go.setAttribute('aria-disabled', String(sending || !!bad.length))
    const nextNote = next?.length ? (d.trigger.once ? `Runs once: ${several(next)}.` : `Next run: ${several(next.slice(0, 1))}, repeats.`) : ''
    what.textContent = bad.length ? { when: 'It needs a time.', url: 'It needs the page.', folder: 'It needs a folder.', task: 'It needs a task.', does: 'It needs to know what to do.', engine: 'It needs a plan.' }[bad[0].field] || '' : nextNote
  }
  /** Limits that a routine which runs as planned never meets. */
  const budget = () => (routine || own.has('budget') ? d.budget : { minutes_run: 30, runs_day: Math.max(20, Math.ceil((d.kind === 'page' ? 0 : perDay) * 2)) })

  // ---- keeping it
  async function submit() {
    const bad = wrong()
    if (sending) return
    if (bad.length) return void ((inputs[bad[0].field] || buttons[{ engine: 'plan' }[bad[0].field] || bad[0].field])?.focus())
    if (!S.on) return tip('Bloodline isn’t running, so nothing was saved. Your text stays here.')
    sending = true
    draw()
    try {
      const all = { name: line(d.name) || 'Routine', instructions: d.does.trim(), engine: d.engine, model: d.model || '', access: d.access, plan_ok: true, delivery: d.delivery, target_task: d.delivery === 'append' ? d.target_task : '', project: d.project || '', budget: JSON.parse(JSON.stringify(budget())), catch_up: d.catch_up !== false, ...(d.schedule && d.kind !== 'task' && { schedule: d.schedule }), ...(d.tz && { tz: d.tz }) }
      const start = own.has('when') || !routine ? d.start : null
      const trigger = { ...d.trigger }
      if (needsPage() && /^localhost:/i.test(trigger.url)) trigger.url = full(trigger.url)
      if (d.kind === 'time' && trigger.url) {
        all.instructions += '\nPage: ' + trigger.url
        delete trigger.url
      }
      let r
      let fresh = true // also with another trigger: then what was saved of the page is gone
      if (d.delivery === 'digest' && !brief()) await call('routine.put', { ...BRIEF }, { again: true })
      if (routine && routine.kind === d.kind && JSON.stringify(routine.trigger) === JSON.stringify(trigger)) {
        fresh = false
        const same = (k, v) => JSON.stringify(routine[k] ?? '') === JSON.stringify(v)
        r = await call('routine.set', { id: routine.id, plan_ok: true, ...Object.fromEntries(Object.entries(all).filter(([k, v]) => !same(k, v))) }, { again: true, pages })
      } else r = await call('routine.put', { ...all, kind: d.kind, trigger, enabled: routine ? routine.enabled : true, ...(routine && { id: routine.id }) }, { again: true, pages })
      if (start) await call('routine.set', { id: r.id, next_due: start }, { again: true })
      S.routines.set(r.id, r)
      drafts.write(place, '')
      say.value = ''
      // The first look is what later ones are compared with. Made now, a page that can't be read shows now and not on Monday.
      if (d.kind === 'page' && fresh) {
        tip('Looking at the page for the first time.')
        const run = await call('routine.run', { id: r.id }).catch(e => ({ status: 'failed', error: e.message }))
        tip(run.status === 'baseline' ? 'It’s on. It saved how the page looks now, and compares with that.' : run.status === 'failed' ? `It’s on, but the page can’t be read. ${line(run.error)}` : 'It’s on.')
      } else tip(routine ? 'Saved.' : 'It’s on.')
      // Without the timer nothing wakes the daemon, and he should know before Monday.
      if (r.systemd_warning && !/trial/.test(r.systemd_warning)) tip(`It’s on, but only while bloodline runs. ${line(r.systemd_warning)}`)
      made(r.id)
    } catch (e) {
      failed = { field: /folder/i.test(e.message) ? 'folder' : /schedule|date|time/i.test(e.message) ? 'when' : /address/i.test(e.message) ? 'url' : 'does', words: e.message }
    } finally {
      sending = false
      draw()
    }
  }
  /** True when there was something to clear. The sentence is kept as an undo. */
  function leave() {
    if (routine || !say.value) return false
    const had = say.value
    say.value = ''
    drafts.write(place, '')
    sentence()
    tip('Cleared.', 'Undo', () => ((say.value = had), drafts.write(place, had), sentence(), say.focus()))
    say.focus()
    return true
  }

  if (routine) {
    const saved = d.kind === 'time' && d.does.match(/\nPage: (https?:\/\/\S+)$/)
    if (saved) {
      d.trigger.url = saved[1]
      d.does = d.does.slice(0, saved.index)
    }
    d.start = null
    ask()
  } else {
    say.value = drafts.now(place).text
    drafts.newest(place).then(n => n && !say.value && ((say.value = n.text), sentence()))
    if (say.value) sentence()
  }
  draw()
  return {
    box, draw, busy, leave,
    field: () => (routine ? inputs.does : say),
    focus: () => (routine ? inputs.does : say).focus(),
    end: () => clearTimeout(timer),
  }
}
/** The schedule as he would write it, so that what stands in the field can be changed there. */
function spoken(d) {
  const at = d.start || (interval(d.schedule) >= 86400 && d.next_due)
  if (!at) return editable(d.schedule)
  const day = new Date(at * 1000)
  return `${words(d.schedule)}${interval(d.schedule) % 604800 ? '' : ` on ${day.toLocaleDateString('en', { weekday: 'long' })}`} at ${day.toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' })}`
}
