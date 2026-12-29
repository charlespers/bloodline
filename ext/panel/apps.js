// What a task or a project may do in his mail, chats and calendar. He says so where he needs it, and the accounts are those of his Codex plan.
import { call } from '../link.js'
import { APPS, tip } from './composer.js'
import { $, h, keyed, line, steady } from './dom.js'
import { pop } from './pop.js'

export const MODES = { none: 'No access', read: 'May read', ask: 'May read, asks to change' }
/** Lets go of a permission, or gives one. `of` is { task } or { project }. */
export const allow = (of, { service, binding }, mode) => call('app.allow', { ...of, service, mode, ...(mode !== 'none' && { binding }) })

/** Asks him what a task may do in one app, below `under`, and hands `done(app, mode)` what he picks. */
export async function choose(service, of, under, done) {
  const name = APPS[service]
  tip(`Looking at ${name}, through your Codex plan`)
  const all = await call('app.list', of).catch(e => tip(e.message))
  const app = all?.find(a => a.service === service)
  if (!app) return
  if (!app.binding) return tip(`${name}: ${line(app.why)} Connect it in Codex or ChatGPT, under Apps.`)
  $('tip').replaceChildren()
  pop([['read', 'Looks things up and changes nothing'], ['ask', 'You see each change before it goes out'], ['none', '']].map(([mode, small]) => ({
    title: MODES[mode], small, now: app.mode === mode, sign: app.mode === mode ? '✓' : '', run: () => done(app, mode),
  })), { under, label: `What it may do in ${name}` })
}

/** All apps with what a project allows, for its page. Asking for them starts Codex, so only when he opens it. */
export function table(of) {
  const rows = h('div')
  const said = h('p', { className: 'nothing', role: 'status', hidden: true })
  const row = steady(a => JSON.stringify(a), a => h('div', { className: 'field', 'data-app': a.service }, h('span', { className: 'name' }, APPS[a.service] || line(a.service)),
    a.binding ? h('select', { 'aria-label': `What tasks may do in ${APPS[a.service]}`, onchange: async e => {
      const mode = e.target.value
      try {
        await allow(of, a, mode)
        a.mode = mode
        tip(mode === 'none' ? 'Taken back.' : 'Applies to personal tasks here from your next message.')
      } catch (err) {
        e.target.value = a.mode
        tip(err.message)
      }
    } }, Object.entries(MODES).map(([mode, words]) => h('option', { value: mode, selected: mode === a.mode }, words))) : h('span', { className: 'dim' }, line(a.why))))
  async function load() {
    said.hidden = false
    said.textContent = 'Asking Codex which apps are connected'
    const all = await call('app.list', of).catch(e => ((said.textContent = e.message), null))
    if (!all) return
    said.hidden = true
    keyed(rows, all, a => a.service, row)
  }
  return h('details', { className: 'apps', ontoggle: e => e.target.open && load() }, h('summary', {}, 'Mail, chats and calendar'), h('p', {}, 'Applies to personal tasks here, now and later. Not to tasks started by pages or agents.'), rows, said)
}
