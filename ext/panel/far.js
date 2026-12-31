// A machine he already reaches. No passwords or keys in the panel.
import { call } from '../link.js'
import { clock, cursor, exact, h, keyed, line, steady } from './dom.js'
import { mark, row } from './list.js'
import { page } from './commands.js'
import { tip } from './composer.js'
import { plan } from './routine-form.js'
import { S, tool, touch } from './state.js'

export function open(root, id) {
  if (id?.startsWith('f')) return result(root, id)
  const box = h('div', { className: 'where there' })
  const name = h('input', { className: 'own', placeholder: 'Its ssh name', 'aria-label': 'Machine', required: true, maxLength: 64 })
  const engine = h('select', { className: 'btn', 'aria-label': 'Plan there' }, h('option', { value: 'claude' }, 'Claude Code'), h('option', { value: 'codex' }, 'Codex'))
  const status = h('p', { role: 'status' })
  const check = h('button', { type: 'submit', className: 'btn' }, 'Look')
  // What is left to do before it can be used: by us, in one press, or by him.
  const left = h('div', { className: 'acts' })
  function next(why, code) {
    status.textContent = why
    const command = why.match(/(?:ssh|npm) .+$/)?.[0]
    left.replaceChildren(...[
      (code === 'setup' || /^Not set up/.test(why)) && h('button', { type: 'button', className: 'btn go', onclick: () => submit(null, true) }, 'Set it up there'),
      command && h('button', { type: 'button', className: 'btn', onclick: async () => (await navigator.clipboard.writeText(command), tip('Copied. Paste it in a terminal, then press Look.')) }, 'Copy the command'),
      (code === 'setup' || /^Not set up/.test(why)) && h('small', { className: 'dim' }, `Copies bloodline to ~/.local/bin on ${name.value.trim()}, lets tasks use ${engine.selectedOptions[0].text} there, and keeps it running when you log out.`),
    ].filter(Boolean))
  }
  const rows = h('div')
  const manage = h('input', { type: 'checkbox' })
  const warning = h('label', { hidden: true }, manage, ' Dedicated sandbox. Allow paid wake-ups and automatic stops. Keep this controller awake to start it on time. Stopped data lasts 14 days.')
  let machines = []
  const show = steady(x => JSON.stringify(x), m => {
    const sleep = m.name.startsWith('bx_') ? [m.asleep ? 'Stopped' : 'Check time limit: boat info ' + m.name, line(m.usage)].filter(Boolean).join(' · ') : [
      !m.linger && 'stops when you log out there',
      !m.awake && 'may go to sleep',
    ].filter(Boolean).join(', ')
    return row({ sign: mark(m.why ? 'stuck' : 'idle'), title: m.name, right: m.engine === 'codex' ? 'Codex' : 'Claude Code', small: [m.why || (m.asleep ? 'Asleep' : 'Ready'), m.mb != null && m.mb < 2000 && `only ${m.mb} MB free`, sleep].filter(Boolean).join(', '),
      onclick: () => { name.value = m.name; engine.value = m.engine; warning.hidden = true; choose(m) } })
  })
  async function load() {
    try { machines = await call('far.list'); touch() } catch (e) { status.textContent = line(e.message) }
  }
  async function submit(e, setup) {
    e?.preventDefault()
    if (check.disabled) return
    check.disabled = true
    left.replaceChildren()
    status.textContent = setup ? 'Setting it up. The copy takes a moment.' : 'Looking'
    try {
      const m = await call('far.check', { name: name.value.trim(), engine: engine.value, dedicated: manage.checked, ...(setup && { setup }) })
      next(m.why || `${m.name} is ready.`)
      await load()
      choose(m)
    } catch (e) { next(line(e.message), e.code) }
    finally { check.disabled = false }
  }
  const task = h('form', { hidden: true })
  const text = h('textarea', { className: 'own', required: true, placeholder: 'What should it do?' })
  const schedule = h('input', { className: 'own', placeholder: 'Once, or every weekday at 9', 'aria-label': 'Schedule', oninput: () => { consent.hidden = !schedule.value.trim(); allow.checked = false } })
  const allow = h('input', { type: 'checkbox' })
  const limit = h('input', { className: 'btn', type: 'number', min: 1, required: true, value: 1, 'aria-label': 'Runs per day' })
  const rule = h('p')
  const consent = h('div', { hidden: true }, rule, h('label', {}, 'Runs per day ', limit), h('p', {}, h('label', {}, allow, ' Allow this routine to use my plan without me.')))
  const send = h('button', { type: 'submit', className: 'btn go' })
  const why = h('p', { role: 'status' })
  task.append(text, h('p', {}, schedule), consent, h('p', {}, 'It asks you before it sends anything. A stop reaches it when it is connected.'), send, why)
  let target
  function choose(m) {
    target = m
    task.hidden = !!m.why
    send.textContent = 'Run it on ' + m.name
    rule.textContent = plan(m.engine).rule
    allow.checked = false
    if (!m.why) {
      if (id?.startsWith('pin:')) task.replaceChildren(pin(id.slice(4), m))
      else if (id) task.replaceChildren(move(id, m.name, m.engine))
      else { text.focus(); cursor() }
    }
  }
  for (const input of [name, engine]) input.oninput = () => { task.hidden = true; warning.hidden = !name.value.trim().startsWith('bx_'); manage.checked = false }
  task.onsubmit = async e => {
    e.preventDefault()
    if (id || send.disabled || task.hidden) return
    if (schedule.value.trim() && !allow.checked) return (why.textContent = 'Check the plan and allow unattended use first.')
    const arg = { name: target.name, engine: target.engine, text: text.value.trim() }
    if (schedule.value.trim()) Object.assign(arg, { schedule: schedule.value.trim(), tz: Intl.DateTimeFormat().resolvedOptions().timeZone, plan_ok: allow.checked, budget: { runs_day: limit.valueAsNumber } })
    send.disabled = true
    try {
      await call('far.run', arg, { again: true })
      if (root.contains(task)) page.home()
    } catch (e) { why.textContent = line(e.message) }
    finally { send.disabled = false }
  }
  box.append(h('p', { className: 'dim' }, 'Work goes on there when this computer is off. Use a machine you trust and reach with ssh: it says itself what it did.'),
    h('form', { className: 'line', onsubmit: submit }, name, engine, check), warning, status, left, rows, task)
  root.replaceChildren(box)
  name.focus({ preventScroll: true })
  if (S.on) load()
  let on = S.on
  return { draw() { if (S.on && !on) load(); on = S.on; keyed(rows, machines, m => m.name, show) } }
}

function result(root, id) {
  const box = h('div', { className: 'where there' })
  const status = h('p', { role: 'status' })
  const stop = h('button', { className: 'btn', hidden: true, onclick: () => load({ stop: true }) }, 'Stop there')
  const more = h('button', { className: 'btn', hidden: true, onclick: () => load({ before: messages[0]?.id }) }, 'Earlier')
  const talk = h('div')
  const refresh = h('button', { className: 'btn', onclick: () => load({ wake: true }) }, 'Refresh')
  box.append(status, h('div', { className: 'acts' }, more, refresh, stop), talk)
  const back = h('div')
  box.append(back)
  root.replaceChildren(box)
  let last, messages = [], request = 0
  async function load(arg = {}) {
    const n = ++request
    try {
      const v = await call('far.get', { id, ...arg })
      if (request !== n) return
      refresh.textContent = 'Refresh'
      if (v.stopping) { status.textContent = 'Asked to stop. Wait for confirmation.'; return }
      messages = arg.before ? [...v.messages, ...messages] : v.messages
      more.hidden = !v.more
      const t = S.far.get(id)
      status.textContent = t && [t.title, t.state, t.line, t.next && 'Next ' + clock(t.next)].filter(Boolean).map(line).join(' · ')
      if (t && !t.scheduled && !back.hasChildNodes()) back.append(move(id))
      keyed(talk, messages, m => m.id, steady(m => m.text, m => h('section', {}, h('h2', {}, m.user ? 'Instructions there' : 'From ' + t?.far), h('pre', {}, exact(m.text || '')))))
    } catch (e) { if (n === request) { status.textContent = line(e.message); if (e.code === 'asleep') refresh.textContent = 'Wake and read' } }
  }
  return { draw() {
    const v = S.far.get(id)
    if (!v || last === v.changed) return
    last = v.changed
    stop.hidden = !v.next && !/working|queued|asking|stuck/.test(v.state)
    load()
  } }
}

function move(id, name, engine) {
  const box = h('div')
  const plan = h('select', { className: 'btn', hidden: !!name, 'aria-label': 'Plan here' }, ...['claude', 'codex'].map(value => h('option', { value }, value)))
  const text = h('textarea', { className: 'btn', placeholder: 'What should the new task do?' })
  const note = h('p', { role: 'status' })
  const preview = h('pre')
  const paid = (name || S.far.get(id)?.far)?.startsWith('bx_')
  const to = name ? name + ' · ' + engine : 'this machine'
  const check = h('button', { type: 'button', className: 'btn', onclick: () => run() }, 'Stop and review')
  const approve = h('button', { type: 'button', className: 'btn go', hidden: true, onclick: () => run({ review }) }, 'Continue on ' + to)
  const cancel = h('button', { type: 'button', className: 'btn', onclick: () => run({ cancel: true }) }, 'Cancel handoff')
  let review
  async function run(arg = {}) {
    check.disabled = approve.disabled = cancel.disabled = true
    note.textContent = 'Checking…'
    try {
      const v = await call('far.move', { id, name, engine: engine || plan.value, text: text.value.trim(), ...arg })
      if (!box.isConnected) return
      if (v.review) {
        review = v.review
        note.textContent = 'Stopped. Check the text below before continuing. Nothing can restart the old task while it waits.'
        preview.replaceChildren(...exact([v.context, v.base, v.patch].filter(Boolean).join('\n')))
        approve.hidden = false
      } else if (v.task) page.go({ id: v.task })
      else page.home()
    } catch (e) { note.textContent = line(e.message) }
    finally { check.disabled = approve.disabled = cancel.disabled = false }
  }
  text.oninput = plan.onchange = () => { approve.hidden = true }
  box.append(h('h2', {}, name ? 'Hand over · ' + line(S.tasks.get(id)?.title) : 'Take back'), plan, text,
    paid ? h('p', {}, 'Review and handoff may wake the sandbox and use paid hours.') : '',
    h('p', {}, 'Starts a new read-only turn. No sign-ins or permissions move. ', name ? 'Only tracked source changes go. Use the same project name and commit there.' : 'Project changes must still match. No remote files are opened here.'),
    h('div', { className: 'acts' }, check, cancel), note, preview, approve)
  return box
}

function pin(id, m) {
  const box = h('div')
  const note = h('p', { role: 'status' })
  const fail = e => { note.textContent = line(e.message) }
  box.append(note)
  const arg = { id, name: m.name }
  call('far.pin', arg).then(({ routine: r, review }) => {
    if (tool(r.engine) !== m.engine) return fail(new Error('Check ' + r.engine + ' on this machine first.'))
    const send = h('button', { type: 'button', className: 'btn go', onclick: async () => {
      send.disabled = true
      try {
        await call('far.pin', { ...arg, review, plan_ok: true })
        if (box.isConnected) page.home()
      } catch (e) { fail(e); send.disabled = false }
    } }, 'Allow ' + r.engine + ' without me on ' + m.name)
    box.append(h('h2', {}, line(r.name)), h('pre', {}, exact(r.instructions)), h('p', {}, [line(r.schedule), r.access, ...Object.entries(r.budget).map(([k,v]) => k.replaceAll('_', ' ') + ': ' + v)].join(' · ')),
      h('p', {}, plan(r.engine).rule), h('p', {}, 'Moves future runs to one new task. Notes stay here. This computer cannot run it again, even if the other one goes away.'), send)
  }).catch(fail)
  return box
}
