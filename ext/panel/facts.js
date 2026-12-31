// What bloodline saw of a request, each thing once. A row is left out only when the same value stands in another row beside it.
import { exact, h, line } from './dom.js'

const plain = /^(yes|ok|okay|allow|approve|go|continue|confirm|do it)$/i
const fact = (ask, name) => ask.facts?.find(f => f[0].toLowerCase() === name)?.[1]
/** What the button says: the act itself, so that a yes can't be to something else. */
export function says(ask, c) {
  if (ask.kind !== 'act' || c.key === 'no') return c.label
  const button = fact(ask, 'button')
  let label = plain.test(c.label) && button ? button : c.label
  // A page may call its button "Cancel" and send something all the same.
  if (/^(no|don.?t|cancel|close|back|later)\b/i.test(label)) label = `Press “${label}”`
  const to = fact(ask, fact(ask, 'method') ? 'request.to' : 'to')
  if (to && !label.toLowerCase().includes(to.toLowerCase()) && /^[\p{L}]+$/u.test(label)) label += ` to ${to.length > 60 ? to.slice(0, 57) + '…' : to}`
  return label
}
/** What it asks, in one line, for the list. */
export function headline(ask) {
  const yes = ask.choices?.find(c => c.key === 'yes')
  const command = ask.kind === 'act' && fact(ask, 'command')
  return line(command ? `Run ${command}` : yes && ask.facts?.[0]?.[0] === 'Method' && / to /.test(says(ask, yes)) ? `${says(ask, yes)}?` : ask.title)
}

const WHO = /^(to|cc|bcc|recipients?|email|payee|amount|total|price|sum)$/i
const ABOUT = /^(subject|title)$/i
const MESSAGE = /^(text|message|body|content|comment|reply)$/i
const rank = name => [WHO, ABOUT, MESSAGE].findIndex(r => r.test(name)) + 1 || 9
const last = name => name.split('.').at(-1).toLowerCase()
const text = v => (typeof v === 'string' ? v : JSON.stringify(v))
/** Each value in a body, named as the daemon names it. */
const flat = (v, name) => (v && typeof v === 'object' ? Object.entries(v).flatMap(([k, x]) => flat(x, Array.isArray(v) ? `${name}[${k}]` : `${name}.${k}`)) : [[name, text(v)]])
/** Whether the rows say everything the body does. One that has a name twice, or odd numbers, isn't what it reads as, so it stays. */
function told(body, rows) {
  let all
  try {
    const v = JSON.parse(body)
    if (JSON.stringify(v) !== body || typeof v !== 'object') return false
    all = flat(v, 'Request')
  } catch {
    all = [...new URLSearchParams(body)].map(([k, v]) => [`Request.${k}`, v])
    if (new URLSearchParams(all.map(([k, v]) => [k.slice(8), v])).toString() !== body) return false
  }
  const has = rows.map(r => r.name + '\n' + r.value)
  return all.length > 0 && all.every(([k, v]) => has.includes(k + '\n' + v))
}
/** The requests of several rows, one under the other. A body that says no more than the fields above it is left out. */
export function each(rows) {
  let from = 0
  return rows.filter((r, i) => {
    if (r.name === 'Row') from = i
    return r.name !== 'Body' || r.marks.length || !told(r.value, rows.slice(from, i))
  }).map(r => ({ ...r, name: r.name.replace(/^Request\./, '↳ ') }))
}
/** `sent` is what goes out, `rows` the rest. Only a request that is being held has both. `first` marks what has to stand open: who, what
 * about, the message, amounts, and whatever isn't as one would expect. */
export function sift({ facts = [], marks = [], job }, showAll = false) {
  const all = facts.map(([name, value], i) => ({ name, value: String(value), marks: marks.filter(m => m.fact === i).map(m => m.why) }))
  if (showAll || all[0]?.name !== 'Method' || all[1]?.name !== 'Address') return { held: false, act: [], sent: [], rows: all }
  const button = all.findIndex(f => f.name === 'Button')
  const [method, address] = all
  const request = all.slice(2, button < 0 ? undefined : button)
  const sent = request.filter(f => f.name !== 'Body' || !told(f.value, request))
  // No button or page to compare in a browser script. Always show the
  // destination. A field named "Account" must not look like the sign-in.
  if (job === 'cdp') {
    const rows = [method, address, ...sent].map(f => ({ ...f, first: true }))
    return { held: true, act: [], sent: rows, rows: [] }
  }
  const rows = []
  const page = button < 0 ? null : all[button + 1]
  for (const f of button < 0 ? [] : all.slice(button + 2)) {
    // Its name says nothing to him. What is in it stands with the rest, and is marked there when it is odd.
    if (f.name === 'Hidden field') continue
    // Keep the session identity open even when the page echoes it as a field.
    if (f.name === 'Account' && f.value !== 'Thread session' && f === all.findLast(r => r.name === 'Account')) {
      rows.push({ ...f, name: 'Signed in as', first: true })
      continue
    }
    // "yes" or "1" on the page and in the request need not be the same thing. A long value, or one of the same name, is.
    const same = [...sent.filter(r => last(r.name) === f.name.toLowerCase() || r.value.length > 5), ...(f.name === 'Destination' ? [address, { ...page, value: page?.value.split(/[?#]/)[0] }] : [])].find(r => r.value === f.value)
    if (!same) rows.push(f.name === 'Account' && f.value === 'Thread session' ? { ...f, value: 'None that you saved' } : f)
    else for (const why of f.marks) if (!same.marks.includes(why)) same.marks.push(why)
  }
  const name = n => (n = n.replace(/^Request\.(?=.)/, '').replace(/^Query\.(.+)/, '$1, in the address'))[0].toUpperCase() + n.slice(1)
  // The page shows one thing under this name and sends another.
  // The button may say the amount already.
  const says = v => button >= 0 && v.split(', ').every(x => all[button].value.includes(x))
  for (const f of rows) f.first ||= f.marks.length > 0 || f.name === 'Beside it' || (f.name === 'Amounts shown' && !says(f.value)) || sent.some(r => last(r.name) === f.name.toLowerCase())
  const out = sent.map(f => ({ ...f, name: name(f.name), rank: rank(last(f.name)), draft: MESSAGE.test(f.name.replace('Request.', '')) })).sort((a, b) => a.rank - b.rank)
  for (const f of out) f.first = f.marks.length > 0 || f.rank < 9 || f.name === 'Body'
  // Nothing in it that we know: then all of it is what he has to look at.
  if (!out.some(f => f.first)) for (const f of out) f.first = true
  const where = { ...address, name: 'Goes to', value: method.value === 'POST' ? address.value : `${address.value}, as ${method.value}`, first: address.marks.length > 0 || method.value !== 'POST' }
  // What is odd about the act itself, and not about something in it.
  const act = [method, ...(button < 0 ? [] : [all[button]])].flatMap(f => f.marks)
  return { held: true, act, sent: out, rows: [page && { ...page, first: page.marks.length > 0 }, where, ...rows].filter(Boolean) }
}
/** What became of something he said yes to, in words. Only what is known: an error is no proof that nothing arrived. */
export function outcome(r) {
  const to = line(sift({ facts: r.request }).sent.find(f => f.name === 'To')?.value || r.request.find(f => f[0] === 'Address')?.[1] || 'the site')
  return { pending: `On its way to ${to}`, sent: `Sent to ${to}`, failed: `${r.status >= 500 ? 'The site had an error' : 'Not accepted'}: ${to}`, unknown: `No answer came back: ${to}`, 'not-sent': `Not sent: ${to}`, unsent: `Not sent: ${to}` }[r.state] || line(r.state)
}
/** What he can do about it, or ''. */
export const advice = r => r.state === 'unsent' ? 'You said yes, but the page had changed or the request was gone. Nothing went out. Ask for it again if you still want it.'
  : r.state === 'failed' && r.status >= 500 ? 'It may have arrived all the same. Look on the site before you send it again.' : ''
/** `field(row)` may put something else in place of a value. */
export const list = (rows, field = () => null) => rows.length ? h('dl', {}, rows.map(r => {
  const [code, whole] = [/^(command|input)$/i.test(r.name), r.draft || r.value.length > 90 || r.value.includes('\n')]
  const shape = `${code || whole ? 'whole' : ''} ${code ? 'mono' : ''}`
  return [h('dt', { className: shape }, exact(r.name)), h('dd', { dir: 'auto', className: `${shape} ${r.marks.length ? 'odd' : ''}` }, field(r) || exact(r.value), r.marks.map(why => h('small', {}, exact(why))))]
})) : ''
