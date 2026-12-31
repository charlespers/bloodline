// A table that fills itself, in a page of its own. What stands in it comes from the daemon and from web pages, and is only ever text.
import { call, connect, disconnect, onChange, onForgot, onState, watch } from './link.js'
import { $, address, clock, h, keyed, line, paint, steady } from './panel/dom.js'
import { brief, passes, plain, sorted, table, words } from './panel/sheet-data.js'

let id = new URLSearchParams(location.search).get('id')
let sheet = null
let rows = new Map()
let picked = null // { row, column } whose source is shown
let unknown = false // show the rows of which it isn't known whether they fit
let on = false
let during = null // changes that come while the table is being loaded
let problem = ''

// ---- drawing, once a frame, and never while a button of the mouse is down
let asked = 0
let pressed = false
let missed = false
function touch() {
  asked ||= requestAnimationFrame(() => {
    asked = 0
    if (pressed) return (missed = true)
    draw()
  })
}
addEventListener('pointerdown', () => (pressed = true), true)
for (const end of ['pointerup', 'pointercancel', 'blur']) addEventListener(end, () => setTimeout(() => {
  pressed = false
  if (missed) touch()
  missed = false
}), true)

let tipping = 0
function tip(text, act, run) {
  clearTimeout(tipping)
  $('tip').replaceChildren(h('span', {}, text), act ? h('button', { type: 'button', onclick: () => ($('tip').replaceChildren(), run()) }, act) : '')
  tipping = setTimeout(() => $('tip').replaceChildren(), act ? 12_000 : 6000)
}
const send = (op, arg, how) => call(op, { id, ...arg }, how).catch(e => (tip(e.message), Promise.reject(e)))
const quietly = p => p.catch(() => {})

const columns = () => sheet.columns.filter(c => !c.gone)
const all = () => [...rows.values()].filter(r => !r.gone).sort((a, b) => a.n - b.n)
const busy = () => sheet.state === 'working'
function shown() {
  const fits = all().map(r => [r, passes(sheet, r)])
  return { rows: sorted(sheet, fits.filter(([, f]) => f === true || f === 'waits' || (f === null && unknown)).map(([r]) => r)), out: fits.filter(([, f]) => f === false).length, unsure: fits.filter(([, f]) => f === null).length }
}

function draw() {
  if (!sheet) return
  if (!built) build()
  document.title = line(sheet.title) || 'Table'
  if (document.activeElement !== $('title')) $('title').textContent = line(sheet.title)
  document.body.classList.toggle('busy', busy())
  const cells = all().flatMap(r => columns().map(c => r.cells[c.id]))
  const done = cells.filter(c => c && c.s !== 'wait').length
  const none = cells.filter(c => c?.s === 'none').length
  const waits = cells.length - done
  const further = all().some(r => r.step < 3 && Object.values(r.cells).some(c => c.s === 'none'))
  $('how').className = /stuck/.test(sheet.state) ? 'bad' : ''
  $('how').textContent = line(problem || (busy() ? (!all().length ? 'Searching the web for rows' : all().some(r => r.again) ? 'Reading the pages again' : `${done} of ${cells.length} cells`) : sheet.state === 'done' ? `${done - none} of ${cells.length} cells found` : sheet.line))
  const u = sheet.used
  $('how').title = u.calls ? `${sheet.engine.startsWith('claude') ? 'Claude Code' : 'Codex'}, ${line(sheet.model) || 'its usual model'}: ${u.calls} questions, ${u.searches} searches, ${(u.input + u.output).toLocaleString()} tokens. ${u.pages} pages read.` : ''
  const next = busy() ? ['Stop', 'sheet.stop'] : waits || sheet.want || !columns().length ? ['Go on', 'sheet.fill'] : none && further ? ['Look further', 'sheet.fill', { how: 'further' }] : null
  $('go').hidden = !next
  if (next) {
    $('go').textContent = next[0]
    $('go').title = next[0] === 'Look further' ? `Searches the web for ${none} more cell${none === 1 ? '' : 's'}` : ''
    $('go').onclick = () => quietly(send(next[1], next[2]))
  }
  for (const b of ['copy', 'csv']) $(b).hidden = !done
  $('refresh').hidden = busy() || !done
  $('drop').hidden = false
  $('ask').hidden = false
  only()
  grid()
  source()
}
const WORDS = { '<': 'up to', '>': 'from', '=': 'is', yes: 'yes', no: 'no', has: 'has', not: 'without' }
function only() {
  const { rows: seen, out, unsure } = shown()
  const rules = sheet.rules.map((r, i) => ({ r, i, c: columns().find(c => c.id === r.c) })).filter(x => x.c)
  const sign = JSON.stringify([rules, seen.length, out, unsure, unknown])
  if ($('only')._sign === sign) return
  $('only')._sign = sign
  if (!rules.length) return $('only').replaceChildren()
  $('only').replaceChildren(
    h('span', {}, `Showing ${seen.length} of ${all().length}`),
    ...rules.map(({ r, i, c }) => h('span', {}, `Only ${line(c.name)}: ${WORDS[r.op]}${/yes|no$/.test(r.op) ? '' : ` ${line(r.v)}`} `, h('button', { type: 'button', onclick: () => quietly(send('sheet.set', { rules: sheet.rules.filter((_, j) => j !== i) })) }, 'Take this out'))),
    unsure ? h('span', {}, `Not known of ${unsure} `, h('button', { type: 'button', onclick: () => ((unknown = !unknown), touch()) }, unknown ? 'Hide them' : 'Show them')) : '',
  )
}

// ---- the grid
const said = (c, v) => (c.kind === 'yesno' && typeof v.y === 'boolean' ? `${v.y ? 'Yes' : 'No'} · ${line(v.v)}` : line(v.v))
function cell(r, c) {
  const x = r.cells[c.id]
  const at = { tabIndex: -1, 'data-c': c.id, 'aria-selected': String(picked?.row === r.id && picked?.column === c.id) }
  if (!x || (x.s === 'wait' && !x.v.length)) return h('td', { ...at, className: 'waits', 'aria-label': 'Not looked for yet' })
  const small = []
  if (x.s === 'none') small.push(h('span', { className: 'none' }, 'Not found'))
  if (x.was) small.push(h('small', {}, `Was ${line(x.was.v)}`))
  if (x.old) small.push(h('small', {}, `As of ${clock(x.at)}`))
  if (x.v.length > 1) small.push(h('small', {}, 'The pages disagree'))
  const kind = [c.kind === 'number' && 'number', x.v.length > 1 && 'differ', x.was && 'changed'].filter(Boolean).join(' ')
  const first = x.v[0]?.from[0]
  return h('td', { ...at, className: kind, dir: 'auto', title: 'Press to see where this is from' }, x.v.map(v => h('span', { className: 'said' }, brief(said(c, v), 160))), small, first && h('a', { className: 'out', tabIndex: -1, href: safe(first.url), target: '_blank', rel: 'noopener noreferrer', title: 'Open at the sentence', 'aria-label': 'Open at the sentence', onclick: e => e.stopPropagation() }, '↗'))
}
const safe = url => (/^https?:$/.test(address(url)?.protocol) ? url : null)
const mark = r => JSON.stringify([r.name, r.why, r.urls[0], r.cells, columns(), picked?.row === r.id && picked.column])
const drawRow = steady(mark, r => {
  const bare = !Object.values(r.cells).some(c => c.s === 'ok')
  const host = r.why && bare ? h('small', { className: 'bad' }, line(r.why)) : r.urls[0] && h('small', {}, address(r.urls[0])?.host.replace(/^www\./, ''))
  const tr = h('tr', { 'data-r': r.id }, h('th', { scope: 'row', tabIndex: -1, dir: 'auto' }, line(r.name), host,
    h('button', { type: 'button', className: 'out', tabIndex: -1, title: 'Take this row out', 'aria-label': `Take ${line(r.name)} out`, onclick: () => gone({ row: r.id }, line(r.name)) }, '×')), columns().map(c => cell(r, c)), h('td', { className: 'more' }))
  return tr
})
const gone = (what, name) => quietly(send('sheet.set', { ...what, gone: true }).then(() => tip(`${name} is out.`, 'Undo', () => quietly(send('sheet.set', { ...what, gone: false })))))
function build() {
  const add = h('input', { placeholder: 'Add a column', 'aria-label': 'Add a column', dir: 'auto', onkeydown: e => {
    if (e.key !== 'Enter' || e.isComposing || !add.value.trim()) return
    const name = add.value
    add.value = ''
    send('sheet.add', { column: name }, { again: true }).catch(() => (add.value ||= name))
  } })
  const more = h('textarea', { rows: 1, placeholder: 'Add a row: a name or an address. Or paste several.', 'aria-label': 'Add rows', dir: 'auto', onkeydown: e => {
    if (e.key !== 'Enter' || e.shiftKey || e.isComposing) return
    e.preventDefault()
    put()
  }, onpaste: () => setTimeout(() => more.value.trim().includes('\n') && put()) })
  const put = () => {
    const text = more.value
    if (!text.trim()) return
    more.value = ''
    send('sheet.add', { rows: text.split('\n').filter(l => l.trim()) }, { again: true }).then(r => r.rows || tip('That is in the table already.'), () => (more.value ||= text))
  }
  const names = h('tr')
  const body = h('tbody')
  const foot = h('td')
  $('talk').replaceChildren(h('div', { id: 'only' }), h('table', { id: 'grid', role: 'grid' }, h('thead', {}, names), body, h('tfoot', {}, h('tr', { className: 'rows' }, foot))))
  foot.append(more)
  names.append(h('th', { scope: 'col' }, h('button', { type: 'button', onclick: () => quietly(send('sheet.set', { sort: null })), title: 'As it was found' }, 'Name')), h('th', { className: 'more' }, add))
  body.addEventListener('click', e => {
    const td = e.target.closest('td[data-c]')
    if (td && !e.target.closest('a, button')) pick(td)
  })
  body.addEventListener('keydown', keys)
  body.addEventListener('focusin', e => e.target.matches('td, th') && body.querySelectorAll('[tabindex="0"]').forEach(x => x !== e.target && (x.tabIndex = -1)))
  built = { names, body, foot }
}
let built = null
const headCell = steady(c => JSON.stringify([c.name, c.kind, sheet.sort]), c => {
  const by = sheet.sort?.c === c.id ? (sheet.sort.down ? ' ↓' : ' ↑') : ''
  return h('th', { scope: 'col', 'data-h': c.id, 'aria-sort': by ? (sheet.sort.down ? 'descending' : 'ascending') : null },
    h('button', { type: 'button', className: c.kind === 'number' ? 'number' : '', dir: 'auto', title: 'Sort', onclick: () => quietly(send('sheet.set', { sort: { c: c.id, down: !!by && !sheet.sort.down } })) }, line(c.name) + by),
    h('button', { type: 'button', className: 'out', title: 'Take this column out', 'aria-label': `Take ${line(c.name)} out`, onclick: () => gone({ column: c.id }, line(c.name)) }, '×'))
})
function grid() {
  const { names, body, foot } = built
  const middle = names._middle ??= new Map()
  const now = columns()
  for (const [k, node] of middle) if (!now.some(c => c.id === k)) node.remove(), middle.delete(k)
  now.forEach((c, i) => {
    const was = middle.get(c.id)
    const node = headCell(c, was)
    if (was && node !== was) was.replaceWith(node)
    // One that comes back stands where it was.
    if (names.children[i + 1] !== node) names.insertBefore(node, names.children[i + 1])
    middle.set(c.id, node)
  })
  foot.colSpan = now.length + 2
  const focus = body.contains(document.activeElement) && document.activeElement.closest('td, th')
  const at = focus && [focus.parentNode.dataset.r, focus.cellIndex]
  keyed(body, shown().rows, r => r.id, drawRow)
  if (at && !body.contains(document.activeElement)) body.querySelector(`[data-r="${at[0]}"]`)?.cells[at[1]]?.focus()
  if (!body.querySelector('[tabindex="0"]')) {
    const first = body.querySelector('td[data-c]')
    if (first) first.tabIndex = 0
  }
}
function keys(e) {
  const here = e.target.closest('td, th')
  if (!here || e.target !== here || e.ctrlKey || e.metaKey || e.altKey) return
  const tr = here.parentNode
  const to = { ArrowRight: here.nextElementSibling, ArrowLeft: here.previousElementSibling, ArrowDown: tr.nextElementSibling?.cells[here.cellIndex], ArrowUp: tr.previousElementSibling?.cells[here.cellIndex], Home: tr.cells[0], End: tr.cells[tr.cells.length - 2] }[e.key]
  if (e.key === 'Enter') {
    e.preventDefault()
    return here.dataset.c && (picked?.row === tr.dataset.r && picked.column === here.dataset.c ? here.querySelector('a')?.click() : pick(here))
  }
  if (e.key === 'Delete' && here.tagName === 'TH') return gone({ row: tr.dataset.r }, line(rows.get(tr.dataset.r)?.name))
  if (!to || to.classList.contains('more')) return
  e.preventDefault()
  to.tabIndex = 0
  to.focus()
  if (picked && to.dataset.c) pick(to)
}

// ---- where a cell is from
function pick(td) {
  picked = { row: td.parentNode.dataset.r, column: td.dataset.c }
  td.tabIndex = 0
  td.focus()
  touch()
}
/** The quote with the words of the value marked. */
function marked(quote, value) {
  const want = new Set(words(value))
  const out = []
  let from = 0
  for (const m of quote.matchAll(/\d+(?:[.,]\d+)*|[^\W\d_]+/gu)) {
    if (!want.has(m[0].toLowerCase())) continue
    out.push(quote.slice(from, m.index), h('mark', {}, m[0]))
    from = m.index + m[0].length
  }
  return [...out, quote.slice(from)]
}
function source() {
  const box = $('source')
  const r = picked && rows.get(picked.row)
  const c = picked && columns().find(c => c.id === picked.column)
  box.hidden = !r || !c || r.gone
  if (box.hidden) return (box._sign = '')
  const x = r.cells[c.id]
  const sign = JSON.stringify([r.id, r.name, c, x, r.step])
  if (box._sign === sign) return
  box._sign = sign
  box.replaceChildren(
    h('h2', {}, h('b', { dir: 'auto' }, line(r.name)), line(c.name)),
    ...(x?.v.length ? x.v.flatMap(v => v.from.map(s => [
      h('blockquote', { dir: 'auto' }, marked(plain(s.quote), v.v)),
      h('p', {}, safe(s.url) && h('a', { href: s.url, target: '_blank', rel: 'noopener noreferrer' }, 'Open at the sentence'), ` · ${line(s.title) || address(s.page)?.host} · ${address(s.page)?.host} · read ${clock(x.at)}`),
    ])).flat() : [h('p', {}, !x || x.s === 'wait' ? 'This is still to be looked for.' : `No page that was read says this. ${r.step < 3 ? 'Look further searches the web for it.' : 'The web was searched for it too.'}${r.why ? ` ${line(r.why)}` : ''}`)]),
    x?.old && h('p', {}, 'At the last refresh this page could not be read. The value is from before.') || '',
    x?.was && h('p', {}, `Before ${clock(x.at)} it said: ${line(x.was.v)}`) || '',
    h('button', { type: 'button', 'aria-label': 'Close', title: 'Close (Escape)', onclick: close }, '×'))
}
function close() {
  const at = picked
  picked = null
  touch()
  if (at) document.querySelector(`[data-r="${at.row}"] [data-c="${at.column}"]`)?.focus()
}
addEventListener('keydown', e => {
  if (e.key === 'Escape' && picked && !e.defaultPrevented) close()
})

// ---- what can be done with all of it
$('refresh').onclick = () => quietly(send('sheet.fill', { how: 'refresh' }))
$('copy').onclick = async () => {
  const { text, html } = table(sheet, columns(), shown().rows)
  await navigator.clipboard.write([new ClipboardItem({ 'text/plain': new Blob([text], { type: 'text/plain' }), 'text/html': new Blob([html], { type: 'text/html' }) })])
  tip(`Copied ${shown().rows.length} rows. Paste them into a sheet.`)
}
$('csv').onclick = () => {
  const a = h('a', { href: URL.createObjectURL(new Blob(['\ufeff', table(sheet, columns(), shown().rows).csv], { type: 'text/csv' })), download: `${line(sheet.title).replace(/[^\p{L}\p{N} -]/gu, '') || 'table'}.csv` })
  a.click()
  setTimeout(() => URL.revokeObjectURL(a.href), 10_000)
}
$('drop').onclick = () => {
  const [was, title] = [id, line(sheet.title)]
  quietly(send('sheet.drop').then(() => {
    nothing(`“${title}” is deleted. For a day it can come back.`, h('button', { type: 'button', className: 'btn', onclick: () => quietly(call('sheet.drop', { id: was, undo: true }).then(() => open(was))) }, 'Bring it back'))
  }))
}
$('title').onkeydown = e => {
  if (e.key === 'Enter') e.preventDefault(), $('title').blur()
  if (e.key === 'Escape') $('title').textContent = line(sheet.title), $('title').blur()
}
$('title').onblur = () => {
  const title = line($('title').textContent)
  if (sheet && title && title !== line(sheet.title)) quietly(send('sheet.set', { title }))
}
$('ask').onsubmit = async e => {
  e.preventDefault()
  const text = $('box').value.trim()
  if (!text || $('ask').ariaBusy === 'true') return
  $('ask').ariaBusy = 'true'
  $('ask').querySelector('button').textContent = 'Working on it'
  try {
    const got = await send('sheet.ask', { text })
    if ($('box').value.trim() === text) $('box').value = ''
    if (got.say) tip(line(got.say))
  } catch {}
  $('ask').ariaBusy = 'false'
  $('ask').querySelector('button').textContent = 'Do it'
}

// ---- one that isn't there
function nothing(words, ...more) {
  id = sheet = picked = built = during = null
  rows.clear()
  $('title').textContent = document.title = 'Table'
  $('title').removeAttribute('contenteditable')
  $('how').textContent = ''
  for (const x of ['go', 'refresh', 'copy', 'csv', 'drop', 'ask', 'source']) $(x).hidden = true
  document.body.classList.remove('busy')
  $('talk').replaceChildren(h('p', { className: 'nothing' }, words, ' ', ...more))
}
async function open(next) {
  id = next
  history.replaceState(null, '', `sheet.html?id=${encodeURIComponent(id)}`)
  built = null
  $('talk').replaceChildren(h('p', { className: 'nothing' }, 'Opening'))
  $('title').setAttribute('contenteditable', 'plaintext-only')
  await load()
}

// ---- from the daemon: watch first, then load, and do what came meanwhile once more
async function load() {
  if (!id || !on) return
  const mine = (during = [])
  try {
    await watch('sheet:' + id)
    const got = new Map()
    let head, after = 0, more = true
    while (more) {
      const part = await call('sheet.get', { id, after })
      head = part.sheet
      more = part.more
      for (const r of part.rows) got.set(r.id, r), (after = r.n)
    }
    if (during !== mine) return
    ;[sheet, rows, during, problem] = [head, got, null, '']
    mine.forEach(take)
    touch()
  } catch (e) {
    if (during !== mine) return
    during = null
    if (e.code === 'missing') nothing('This table isn’t here any more. You start a new one in the panel, under Tables.')
    else if (e.code !== 'off') problem = e.message, touch()
  }
}
function take(m) {
  if (m.scope !== 'sheet:' + id) return
  if (during) return void during.push(m)
  if (m.kind === 'row') m.now ? rows.set(m.id, m.now) : rows.delete(m.id)
  else if (m.now) sheet = m.now
  else return load()
  touch()
}
onChange(take)
onForgot(load)
onState(s => {
  on = s.on
  $('off').hidden = !s.why
  $('off').textContent = s.why?.message || ''
  if (on) load()
})
paint(JSON.parse(localStorage.theme || '{}'))
// A page nobody sees lets go after a while, so that the daemon can end when it has nothing to do.
let away = 0
document.addEventListener('visibilitychange', () => {
  clearTimeout(away)
  if (document.visibilityState === 'visible') connect()
  else away = setTimeout(disconnect, 60_000)
})
connect()
id ? open(id) : nothing('You start a table in the panel, under Tables.')
