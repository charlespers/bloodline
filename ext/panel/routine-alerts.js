// Display the latest unread change even if the panel reopened on yesterday's conversation.
import { maybe, onChange, onState } from '../link.js'
import { page } from './commands.js'
import { $, ago, h, keyed, line, steady } from './dom.js'
import { S, listen, touch } from './state.js'

const off = $('off')
const changes = h('div', { id: 'changes', role: 'status' })
const notices = h('div', { style: 'grid-area:off' }, changes)
off.before(notices)
notices.append(off)
const latest = new Map()
const take = a => {
  if (a?.kind !== 'change' || latest.get(a.routine)?.at >= a.at) return
  latest.set(a.routine, a)
  touch()
}
onChange(m => m.scope === 'routines' && m.kind === 'alert' && take(m.now))
onState(({ on }) => {
  latest.clear()
  if (on) maybe('routine.alerts', { limit: 500 }).then(rows => rows?.forEach(take)).catch(() => {})
})
addEventListener('storage', e => e.key?.startsWith('seen:') && touch())
listen(() => {
  const unread = [...latest.values()].filter(a => S.routines.has(a.routine) && localStorage['seen:' + a.routine] !== a.id)
  unread.sort((a, b) => b.at - a.at)
  keyed(changes, unread.slice(0, 1), a => a.id, steady(a => ago(a.at) + ':' + unread.length, a => {
    const seen = () => {
      localStorage['seen:' + a.routine] = a.id
      touch()
    }
    const show = () => { seen(); page.screen('routines', a.routine) }
    return h('div', { style: 'display:flex;align-items:center;padding:6px var(--side);background:var(--pick);gap:8px' },
      h('button', { type: 'button', style: 'flex:1;text-align:start;overflow-wrap:anywhere', onclick: show },
        h('strong', {}, 'Page changed · ', ago(a.at), unread.length > 1 && ` · ${unread.length} unread`), h('br'), h('bdi', {}, line(a.message).slice(0, 300))),
      h('button', { type: 'button', onclick: seen }, 'Dismiss'))
  }))
})
