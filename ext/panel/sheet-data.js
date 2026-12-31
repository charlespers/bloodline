// What a table's cells amount to: their order, which rows he wants to see, and the table as text for another program.
import { line } from './dom.js'

/** Whether a request reads like a table: "the ten best…", "compare…", "a table of…". */
export const like = text => /^\s*((the|find|list|show)\s+(me\s+)?)?((\d{1,3}|three|four|five|six|seven|eight|nine|ten|twelve|fifteen|twenty|top)\s+(\S+\s+)?(best|cheapest|top|largest|fastest|biggest|most|newest)|(best|cheapest)\s+\S+\s+\S+\s+(under|below)|compare\s+\S+.*(,|\band\b)|(a\s+)?table\s+(of|with)\s+\S)/i.test(text)
export const words = text => String(text).toLowerCase().match(/\d+(?:[.,]\d+)*|[^\W\d_]+/gu) || []
/** A quote as it is read, without signs nobody sees. Its lines stay. */
export const plain = text => String(text).split('\n').map(line).join('\n')
export const brief = (text, n) => (text.length > n ? text.slice(0, n - 1).trimEnd() + '…' : text)
/** The first number in a text, however its thousands and decimals are written: 1,299.00 and 1.299,00 and 1 299. */
export function amount(text) {
  const m = String(text).match(/\d+(?:[.,\u00a0\u202f ]\d{3})*(?:[.,]\d+)?/)
  if (!m) return null
  let t = m[0].replace(/[\u00a0\u202f ]/g, '')
  const last = Math.max(t.lastIndexOf('.'), t.lastIndexOf(','))
  if (last >= 0) {
    const sign = t[last]
    const other = sign === '.' ? ',' : '.'
    // One sign with three digits after it, or the same one twice, groups thousands.
    const groups = !t.includes(other) && (t.split(sign).length > 2 || (t.length - last === 4 && !/^0/.test(t)))
    t = groups ? t.replaceAll(sign, '') : t.replaceAll(other, '').replace(sign, '.')
  }
  const n = Number(t) * ({ k: 1e3, thousand: 1e3, m: 1e6, million: 1e6, bn: 1e9, billion: 1e9 }[String(text).slice(m.index + m[0].length).match(/^\s?(k|thousand|m|million|bn|billion)\b/i)?.[1].toLowerCase()] || 1)
  return /[-−]\s?[$€£]?\s?$/.test(String(text).slice(0, m.index)) ? -n : n
}
function fits(rule, column, cell) {
  if (!cell || (cell.s === 'wait' && !cell.v.length)) return 'waits'
  if (!cell.v.length) return null
  // Where pages disagree it fits if one of them says so: he sees both.
  const each = cell.v.map(v => {
    const [n, limit] = [amount(v.v), amount(rule.v)]
    if (rule.op === '<') return n === null || limit === null ? null : n <= limit
    if (rule.op === '>') return n === null || limit === null ? null : n >= limit
    if (rule.op === 'yes' || rule.op === 'no') return typeof v.y === 'boolean' ? v.y === (rule.op === 'yes') : null
    if (rule.op === '=' && column.kind === 'number') return n === limit
    const has = words(rule.v).every(w => words(v.v).includes(w))
    return rule.op === 'not' ? !has : has
  })
  return each.includes(true) ? true : each.includes(null) ? null : false
}
/** true, false, null when a cell isn't known, or "waits" while one is still to come. */
export function passes(sheet, row) {
  let out = true
  for (const rule of sheet.rules) {
    const column = sheet.columns.find(c => c.id === rule.c && !c.gone)
    if (!column) continue
    const one = fits(rule, column, row.cells[column.id])
    if (one === false) return false
    if (one === null || (one === 'waits' && out === true)) out = one
  }
  return out
}
export function sorted(sheet, rows) {
  const column = sheet.columns.find(c => c.id === sheet.sort?.c && !c.gone)
  if (!column) return rows
  const of = r => {
    const v = r.cells[column.id]?.v[0]
    if (!v) return null
    return column.kind === 'number' ? amount(v.v) : column.kind === 'yesno' ? (v.y ? 0 : 1) : v.v.toLowerCase()
  }
  const sign = sheet.sort.down ? -1 : 1
  // What isn't known stands last either way.
  return rows.map(r => [r, of(r)]).sort(([, a], [, b]) => (a === null) - (b === null) || (a === null ? 0 : sign * (typeof a === 'number' ? a - b : a.localeCompare(b)))).map(([r]) => r)
}

/** Text of a page that a spreadsheet would take for a formula could fetch an address or worse. It stays text. */
const tame = text => (/^[=+\-@\t\r]/.test(text) && !/^[-+]?[\d.,]+%?$/.test(text) ? "'" + text : text)
const escape = text => text.replace(/[&<>"]/g, c => `&#${c.charCodeAt(0)};`)
/** All of it as CSV with the sources, and as it is pasted into a sheet: plain, and with each value linked to its page. */
export function table(sheet, columns, rows) {
  const value = (r, c) => tame((r.cells[c.id]?.v || []).map(v => (c.kind === 'yesno' && typeof v.y === 'boolean' ? (v.y ? 'Yes' : 'No') : line(v.v))).join(' / '))
  const page = (r, c) => r.cells[c.id]?.v[0]?.from[0]?.page || ''
  const web = url => /^https?:\/\//.test(url)
  const names = ['Name', ...columns.map(c => tame(line(c.name)))]
  const quoted = text => (/[",\n]/.test(text) ? `"${text.replaceAll('"', '""')}"` : text)
  const csv = [[...names, ...names.slice(1).map(n => `${n}: source`)], ...rows.map(r => [tame(line(r.name)), ...columns.map(c => value(r, c)), ...columns.map(c => page(r, c))])]
  const text = [names, ...rows.map(r => [tame(line(r.name)), ...columns.map(c => value(r, c))])]
  const link = (r, c) => (value(r, c) && web(page(r, c)) ? `<a href="${escape(page(r, c))}">${escape(value(r, c))}</a>` : escape(value(r, c)))
  return {
    csv: csv.map(l => l.map(quoted).join(',')).join('\r\n') + '\r\n',
    text: text.map(l => l.join('\t')).join('\n'),
    html: `<table><tr>${names.map(n => `<th>${escape(n)}</th>`).join('')}</tr>${rows.map(r => `<tr><td>${escape(tame(line(r.name)))}</td>${columns.map(c => `<td>${link(r, c)}</td>`).join('')}</tr>`).join('')}</table>`,
  }
}
