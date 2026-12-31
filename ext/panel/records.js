// Rows that were checked against a table he described: shown as one, and copied for a spreadsheet.
import { call } from '../link.js'
import { tip } from './composer.js'
import { h, line } from './dom.js'
import { moment } from './due.js'
import { touch } from './state.js'

const text = v => (v == null ? '' : typeof v === 'object' ? JSON.stringify(v) : String(v))
export const columns = (rows, fields) => [...new Set([...(fields || []), ...rows.flatMap(r => Object.keys(r || {}))])]
/** Comma-separated, as spreadsheets read it. Text from a page that would be a formula there gets a ' in front, and he is told. */
export function csv(rows, names) {
  let made = 0
  const cell = v => {
    let t = text(v)
    if (typeof v === 'string' && /^[=+\-@\t\r]/.test(t)) (t = `'${t}`), made++
    return /[",\n\r]/.test(t) ? `"${t.replace(/"/g, '""')}"` : t
  }
  return { text: [names.map(cell), ...rows.map(r => names.map(n => cell(r[n])))].map(r => r.join(',')).join('\r\n') + '\r\n', made }
}
/** Rows as a table, with the button to copy them. */
export function table(rows, fields) {
  const names = columns(rows, fields)
  const number = n => rows.every(r => r[n] == null || typeof r[n] === 'number')
  const link = v => typeof v === 'string' && /^https?:\/\/\S+$/.test(v)
  async function copy() {
    const { text, made } = csv(rows, names)
    await navigator.clipboard.writeText(text)
    tip(`Copied ${rows.length} row${rows.length === 1 ? '' : 's'}.${made ? ` ${made} cell${made === 1 ? '' : 's'} got a ' in front, so that a spreadsheet takes ${made === 1 ? 'it' : 'them'} as text and not as a formula.` : ''}`)
  }
  return h('div', {}, h('div', { className: 'table', tabIndex: 0, role: 'group', 'aria-label': 'Rows' }, h('table', {}, h('thead', {}, h('tr', {}, names.map(n => h('th', { className: number(n) ? 'end' : null, dir: 'auto' }, line(n))))),
    h('tbody', {}, rows.map(r => h('tr', {}, names.map(n => h('td', { className: number(n) ? 'end' : null, dir: 'auto' }, link(r[n]) ? h('a', { href: r[n] }, r[n]) : text(r[n])))))))),
    h('button', { type: 'button', className: 'btn', style: 'margin-top: 8px', onclick: copy }, 'Copy as CSV'))
}

/** "Prices: name, price number, link" → the table as the daemon keeps it. */
export function shape(said) {
  const [, name, rest] = line(said).match(/^([^:]+):\s*(.+)$/) || []
  if (!rest) return null
  const TYPES = [[/\s+(?:numbers?|prices?|amounts?)$/i, 'number'], [/\s+(?:dates?|days?)$/i, 'date'], [/\s+(?:links?|url|addresse?s?)$/i, 'url'], [/\s+(?:yes\/no|yes or no)$/i, 'boolean'], [/\s+text$/i, 'string']]
  const fields = rest.split(/\s*,\s*|\s+and\s+/).filter(Boolean).map(f => {
    const [end, type] = TYPES.find(([end]) => end.test(f)) || [null, /^(link|url)$/i.test(f) ? 'url' : /^(price|amount|count|number)$/i.test(f) ? 'number' : /^date$/i.test(f) ? 'date' : 'string']
    return { name: end ? f.replace(end, '') : f, type }
  })
  return { name: name.trim(), fields }
}
const SAYS = { string: 'text', number: 'number', integer: 'whole number', boolean: 'yes or no', url: 'link', date: 'date' }
export const describe = s => s.fields.map(f => (f.type === 'string' ? f.name : `${f.name} (${SAYS[f.type] || f.type})`)).join(', ')

/** The saved rows of a routine, of a task, or of a project's tasks and routines. */
export function records({ routine, task, project, routines }) {
  const list = h('div')
  const box = h('section', { hidden: true, 'aria-label': 'Records' }, h('h2', {}, 'Records', h('span')), list)
  let seen = ''
  async function load() {
    const [batches, schemas] = await Promise.all([call('record.list', { ...(routine && { routine }), ...(task && { task }), limit: project ? 500 : 50 }, { soon: true }), call('schema.list', {}, { soon: true })]).catch(() => [[], []])
    const mine = project ? batches.filter(b => project().has(b.task) || routines().has(b.routine)) : batches
    const sign = mine.map(b => b.id).join()
    if (sign === seen) return
    seen = sign
    box.hidden = !mine.length
    box.firstChild.lastChild.textContent = mine.length
    list.replaceChildren(...mine.map((b, i) => {
      const s = schemas.find(s => s.id === b.schema_id)
      const node = h('details', { className: 'run', 'data-batch': b.id }, h('summary', { className: 'row one' }, h('span', { className: 'mark' }), h('b', { dir: 'auto' }, line(s?.name) || 'Rows', h('span', { className: 'dim' }, `, ${moment(b.made)}`)), h('time', {}, `${b.row_count} row${b.row_count === 1 ? '' : 's'}`)))
      node.addEventListener('toggle', async () => {
        if (!node.open || node.children[1]) return
        const got = await call('record.get', { id: b.id }).catch(e => (tip(e.message), null))
        if (got && !node.children[1]) node.append(h('div', {}, got.rows.length ? table(got.rows, s?.fields.map(f => f.name)) : 'No rows this time.'))
      })
      if (!i && !project) node.open = true
      return node
    }))
    touch()
  }
  load()
  return { box, load }
}
