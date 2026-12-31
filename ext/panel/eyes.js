// What the first page has to know of watched pages. The rest is in eye.js, loaded when he opens it.
import { page } from './commands.js'
import { line } from './dom.js'
import { S } from './state.js'

/** Those he asked for in words, which a routine looks at. */
export const said = () => [...S.routines.values()].filter(r => r.kind === 'page' && r.trigger?.notify_only && r.enabled)

/** Rows for "News": what happened, until he has opened it. */
export const rows = () => [...S.eyes.values()].filter(e => e.fresh && e.told).map(e => ({ id: 'eye:' + e.id, eye: e.id, title: line(e.name), state: 'done', line: line(e.told.text), changed: e.told.at, seen: 0 })).sort((a, b) => b.changed - a.changed)
/** The row that leads to all of them. */
export function watched() {
  const all = [...S.eyes.values(), ...said()]
  const lost = all.filter(e => e.lost?.said).length
  return all.length ? { title: `${all.length} watched`, right: lost ? `${lost} can’t be seen` : '', run: () => page.screen('eye') } : null
}
