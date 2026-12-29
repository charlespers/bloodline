// How much of the room a message has is taken by what goes along. The daemon takes 64 KB, and the first 16 KB of each thing.
import { maybe } from '../link.js'
import * as tabs from './tabs.js'

const [ITEM, ROOM] = [16 * 1024, 64 * 1024]
const known = new Map() // what → { at, size }: pages are read once for the list, the chip and the total
const code = new TextEncoder()
/** As the daemon writes it down: in quotes, with < and > spelled out. */
const weigh = text => {
  const all = code.encode(text)
  const part = new TextDecoder().decode(all.slice(0, ITEM))
  return { bytes: code.encode(JSON.stringify(part)).length + 5 * (part.match(/[<>]/g)?.length || 0) + 80, cut: all.length > ITEM }
}
const text = {
  tab: async a => {
    const tab = await chrome.tabs.get(a.tab)
    return tabs.web(tab) ? tabs.text(tab) : null
  },
  app: async a => a.text,
  note: a => maybe('memory.note.get', { id: a.id }).then(n => n?.text),
  fact: a => maybe('memory.get', { id: a.id }).then(f => f?.body),
  page: a => maybe('history.get', { id: a.id }).then(p => p?.text),
  project: a => maybe('memory.project', { project: a.id }).then(p => p?.pack),
  task: a => maybe('task.get', { id: a.id, limit: 20 }).then(t => t?.messages.findLast(m => m.role === 'agent' && m.state === 'done')?.text ?? ''),
}
const name = a => [a.kind, a.id ?? a.tab, a.url, a.selection?.length].join('\n')
/** Whether it gave no answer a moment ago: a message need not wait for it again. */
export const silent = a => known.get(name(a))?.size === null
/** { bytes, cut }, or null when it can't be read: then only its name goes along. */
export async function size(a) {
  if (a.kind === 'group') {
    const all = await Promise.all(a.tabs.map(size))
    return { bytes: all.reduce((n, s) => n + (s?.bytes || 0), 0), cut: all.some(s => s?.cut) }
  }
  const key = name(a)
  const had = known.get(key)
  if (had && Date.now() - had.at < 20_000) return had.size
  const got = await text[a.kind]?.(a).catch(() => null)
  const now = got == null || got.pdf ? null : weigh((a.selection ? `Selection: ${a.selection}\nPage: ` : '') + got)
  known.set(key, { at: Date.now(), size: now })
  return now
}
export const share = bytes => `${Math.max(1, Math.round((bytes / ROOM) * 100))}%`
export const full = bytes => bytes > ROOM
