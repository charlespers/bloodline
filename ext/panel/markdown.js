// Text from a model or a page, as nodes. It can make headings, lists, tables, code and links, and nothing that acts by itself.
import { address, h, line } from './dom.js'

const DEEP = 8
const FENCE = /^ {0,3}(`{3,}|~{3,})\s*([\w+#.-]*)/
const HEAD = /^ {0,3}(#{1,6})\s+(\S.*)/
const RULE = /^ {0,3}([-*_])(\s*\1){2,}\s*$/
const ITEM = /^(\s*)([-*+]|\d{1,9}[.)])(\s+|$)/
const QUOTE = /^ {0,3}> ?/
const CELLS = /^\s*\|?\s*:?-+:?\s*(\|\s*:?-+:?\s*)*\|?\s*$/
const blank = l => /^\s*$/.test(l)
const indent = l => l.match(/^\s*/)[0].replace(/\t/g, '    ').length
const table = (a, b) => a.includes('|') && b?.length < 2000 && b.includes('-') && CELLS.test(b) && (b.includes('|') || cells(a).length === 1)
const starts = l => FENCE.test(l) || HEAD.test(l) || RULE.test(l) || QUOTE.test(l) || /^ {0,3}([-*+]|1[.)])\s+\S/.test(l)

/** Cuts a text into its outer blocks: { kind, text }. */
export function blocks(text) {
  const lines = text.replace(/\r\n?/g, '\n').split('\n')
  const out = []
  let i = 0
  const cut = (kind, to) => {
    out.push({ kind, text: lines.slice(i, to).join('\n') })
    i = to
  }
  while (i < lines.length) {
    const l = lines[i]
    let j = i + 1
    if (blank(l)) i++
    else if (FENCE.test(l)) {
      const mark = l.match(FENCE)[1]
      while (j < lines.length && !(lines[j].trim().startsWith(mark) && /^[`~]+$/.test(lines[j].trim()))) j++
      cut('code', Math.min(j + 1, lines.length))
    } else if (HEAD.test(l)) cut('head', j)
    else if (RULE.test(l)) cut('rule', j)
    else if (QUOTE.test(l)) {
      while (j < lines.length && QUOTE.test(lines[j])) j++
      cut('quote', j)
    } else if (ITEM.test(l)) {
      const at = indent(l)
      let fence = null
      for (; j < lines.length; j++) {
        const n = lines[j]
        const f = n.trim().match(/^(`{3,}|~{3,})/)?.[1]
        if (f && !fence && indent(n) <= at && blank(lines[j - 1])) break
        if (f && (!fence || f.startsWith(fence))) {
          fence = fence ? null : f
          continue
        }
        if (fence || blank(n) || indent(n) > at || ITEM.test(n)) continue
        if (blank(lines[j - 1]) || starts(n)) break
      }
      while (blank(lines[j - 1])) j--
      cut('list', j)
    } else if (table(l, lines[j])) {
      j++ // the rule below the head may have no "|"
      while (j < lines.length && lines[j].includes('|')) j++
      cut('table', j)
    } else {
      while (j < lines.length && !blank(lines[j]) && !starts(lines[j]) && !table(lines[j], lines[j + 1])) j++
      cut('text', j)
    }
  }
  return out
}

/** Draws `text` in `parent`. Blocks that are the same as last time stay as they are, so a growing answer costs only its end. */
export function markdown(parent, text) {
  const now = blocks(text)
  const had = parent._blocks || []
  let same = 0
  while (same < now.length && same < had.length && had[same].kind === now[same].kind && had[same].text === now[same].text) same++
  while (parent.childNodes.length > same) parent.lastChild.remove()
  parent.append(...now.slice(same).map(b => draw(b, 0)))
  parent._blocks = now
}

/** One of the blocks, as a node. */
export function draw({ kind, text }, deep) {
  if (deep > DEEP) return h('p', { dir: 'auto' }, text)
  switch (kind) {
    case 'head': {
      const [, marks, title] = text.match(HEAD)
      return h('h' + Math.min(6, marks.length + 2), { dir: 'auto' }, inline(title.trimEnd().replace(/\s#+$/, '')))
    }
    case 'rule':
      return h('hr')
    case 'code': {
      const lines = text.split('\n')
      const [, mark, name] = lines[0].match(FENCE)
      const end = lines.length > 1 && lines.at(-1).trim().startsWith(mark)
      const body = lines.slice(1, end ? -1 : undefined).join('\n')
      const copy = h('button', { type: 'button', className: 'copy', onclick: e => copied(e.target, body) }, 'Copy')
      return h('figure', { className: 'code' }, h('figcaption', {}, h('span', {}, name || 'Text'), copy), h('pre', { tabIndex: 0, dir: 'ltr' }, h('code', {}, body)))
    }
    case 'quote':
      return h('blockquote', { dir: 'auto' }, inside(text.split('\n').map(l => l.replace(QUOTE, '')).join('\n'), deep))
    case 'list':
      return list(text, deep)
    case 'table':
      return grid(text)
    default:
      return h('p', { dir: 'auto' }, inline(text))
  }
}
const inside = (text, deep) => blocks(text).map(b => draw(b, deep + 1))
async function copied(button, text) {
  await navigator.clipboard.writeText(text)
  button.textContent = 'Copied'
  setTimeout(() => (button.textContent = 'Copy'), 1500)
}

function list(text, deep) {
  const lines = text.split('\n')
  const at = indent(lines[0])
  const first = lines[0].match(ITEM)[2]
  const ordered = /\d/.test(first)
  const items = []
  let loose = false
  for (const l of lines) {
    const m = l.match(ITEM)
    if (m && indent(l) <= at + 1) items.push({ width: at + m[2].length + 1, lines: [l.slice(m[0].length)] })
    else {
      if (blank(l)) loose = true
      items.at(-1).lines.push(l.replace(/\t/g, '    ').replace(new RegExp(`^ {0,${Math.max(2, items.at(-1).width)}}`), ''))
    }
  }
  const draws = items.map(({ lines }) => {
    const box = lines[0].match(/^\[([ xX])\]\s+/)
    if (box) lines[0] = lines[0].slice(box[0].length)
    const kids = inside(lines.join('\n'), deep)
    // An item of one paragraph needs no paragraph.
    const flat = !loose && kids[0]?.tagName === 'P' ? [...kids[0].childNodes, ...kids.slice(1)] : kids
    return h('li', { dir: 'auto', className: box && 'box' }, box && h('span', { role: 'img', 'aria-label': box[1] === ' ' ? 'Open' : 'Done' }, box[1] === ' ' ? '☐ ' : '☑ '), flat)
  })
  return h(ordered ? 'ol' : 'ul', ordered ? { start: parseInt(first) } : {}, draws)
}

function cells(l) {
  const out = ['']
  let code = false
  const t = l.trim().replace(/^\|/, '')
  for (let i = 0; i < t.length; i++) {
    if (t[i] === '\\' && t[i + 1] === '|') out[out.length - 1] += t[++i]
    else if (t[i] === '|' && !code) out.push('')
    else {
      if (t[i] === '`') code = !code
      out[out.length - 1] += t[i]
    }
  }
  if (out.length > 1 && blank(out.at(-1))) out.pop()
  return out.map(c => c.trim())
}
function grid(text) {
  const [top, rule, ...rows] = text.split('\n')
  const heads = cells(top)
  const sides = cells(rule).map(c => (/^:.*:$/.test(c) ? 'center' : /:$/.test(c) ? 'end' : null))
  // Columns of amounts line up at their end without being told to.
  const body = rows.map(cells)
  const number = heads.map((_, i) => body.length > 0 && body.every(r => /^[-+(]?[$€£¥]?\s?[\d.,\s]+\s?[%€)]?$/.test(r[i] ?? '')))
  const cell = (tag, c, i) => h(tag, { dir: 'auto', className: sides[i] || (number[i] ? 'end' : null) }, inline(c ?? ''))
  return h('div', { className: 'table', tabIndex: 0, role: 'group', 'aria-label': 'Table' },
    h('table', {}, h('thead', {}, h('tr', {}, heads.map((c, i) => cell('th', c, i)))), h('tbody', {}, body.map(r => h('tr', {}, heads.map((_, i) => cell('td', r[i], i)))))))
}

/** Bold, italic, code and links within a line, as a list of nodes and strings. */
function inline(text, deep = 0) {
  if (deep > DEEP || text.length > 40_000) return [text]
  const out = []
  const gone = new Set() // closing marks that don't come again, so that no text makes this slow
  let plain = ''
  let i = 0
  const flush = () => plain && (out.push(plain), (plain = ''))
  const add = (node, to) => {
    flush()
    out.push(node)
    i = to
  }
  const find = (mark, from) => {
    if (gone.has(mark)) return -1
    const at = text.indexOf(mark, from)
    if (at < 0) gone.add(mark)
    return at
  }
  while (i < text.length) {
    const c = text[i]
    if (c === '\\' && /[!-/:-@[-`{-~]/.test(text[i + 1] || '')) {
      plain += text[i + 1]
      i += 2
      continue
    }
    if (c === '\n') {
      if (/ {2}$/.test(plain) || text[i - 1] === '\\') add(h('br'), i + 1)
      else {
        plain += ' '
        i++
      }
      continue
    }
    if (c === '`') {
      const mark = text.slice(i).match(/^`+/)[0]
      const end = find(mark, i + mark.length)
      if (end > 0) {
        add(h('code', {}, text.slice(i + mark.length, end).replace(/^ (.*\S.*) $/s, '$1')), end + mark.length)
        continue
      }
      plain += mark
      i += mark.length
      continue
    }
    if (c === '*' || c === '_' || c === '~') {
      const mark = text[i + 1] === c ? c + c : c
      const open = text[i + mark.length]
      const inWord = c === '_' && /[\p{L}\p{N}]/u.test(text[i - 1] || '')
      let end = -1
      if (mark !== '~' && open && !/\s/.test(open) && !inWord) {
        end = find(mark, i + mark.length + 1)
        while (end > 0 && (/\s/.test(text[end - 1]) || (c === '_' && /[\p{L}\p{N}]/u.test(text[end + mark.length] || '')))) end = find(mark, end + mark.length)
        // "**a *b***": the outer mark closes last.
        while (end > 0 && mark.length === 2 && text[end + 2] === c) end++
      }
      if (end > 0) {
        add(h(mark === '~~' ? 's' : mark.length === 2 ? 'strong' : 'em', {}, inline(text.slice(i + mark.length, end), deep + 1)), end + mark.length)
        continue
      }
      plain += mark
      i += mark.length
      continue
    }
    if (c === '[' || (c === '!' && text[i + 1] === '[')) {
      const from = i + (c === '!' ? 2 : 1)
      const mid = find('](', from)
      const label = mid > 0 && mid - from < 1000 ? text.slice(from, mid) : null
      if (label !== null && !label.includes('\n\n') && (label.match(/\[/g) || []).length === (label.match(/\]/g) || []).length) {
        // [name](address "words"): the words of the page that this rests on.
        const cited = text.slice(mid + 2, mid + 4000).match(/^\s*<?(\S+?)>?\s+["“]([^\n]+?)["”]\)/)
        let end = cited ? mid + 1 + cited[0].length : mid + 2
        for (let open = 1; end < text.length && end < mid + 4000; end++) {
          if (text[end] === '(') open++
          if (text[end] === ')' && --open === 0) break
        }
        if (text[end] === ')') {
          const to = cited ? cited[1] : text.slice(mid + 2, end).trim().replace(/\s+["'(].*$/s, '').replace(/^<|>$/g, '')
          const url = address(to)
          // A picture would tell its server that he reads this. It is a link until he follows it.
          const said = c === '!' ? `Picture: ${line(label) || 'no name'}` : label
          if (url) add(link(url, c === '!' ? [said] : inline(said, deep + 1), said, cited?.[2]), end + 1)
          else add(h('span', {}, `${label} (${to})`), end + 1)
          continue
        }
      }
    }
    if ((c === 'h' || c === '<') && /^<?https?:\/\//.test(text.slice(i, i + 9)) && !/[\p{L}\p{N}]$/u.test(plain)) {
      const from = c === '<' ? i + 1 : i
      let to = text.slice(from).match(/^[^\s<>"`]{1,4000}/)[0]
      if (c === 'h') {
        to = to.replace(/[.,;:!?'*_~]+$/, '')
        while (/[)\]]$/.test(to) && to.split(/[([]/).length < to.split(/[)\]]/).length) to = to.slice(0, -1)
      }
      const url = address(to)
      if (url) {
        const end = from + to.length
        add(link(url, [to], to), c === '<' && text[end] === '>' ? end + 1 : end)
        continue
      }
    }
    plain += c
    i++
  }
  flush()
  return out
}
/** A link that says where it goes, unless its text does already. */
export function link(url, kids, said, quote) {
  const to = url.protocol === 'mailto:' ? url.pathname : url.host
  const known = said && said.trim().toLowerCase().replace(/^https?:\/\//, '').split(/[/?#\s]/)[0] === to.toLowerCase()
  return h('a', { href: url.href, title: quote ? `“${line(quote)}”\n${url.href}` : url.href, 'data-quote': quote, rel: 'noreferrer', target: '_blank' }, kids, !known && h('span', { className: 'to' }, ` ${to}`))
}
