// Finding in what is said in a video, without a model: words, the parts about something, and the times an answer names.
import { h } from './dom.js'

export const clock = s => {
  s = Math.max(0, Math.floor(s))
  const two = n => String(n).padStart(2, '0')
  return s < 3600 ? `${Math.floor(s / 60)}:${two(s % 60)}` : `${Math.floor(s / 3600)}:${two(Math.floor(s / 60) % 60)}:${two(s % 60)}`
}
/** Gives the address of a second. `inner` is that of the player, which may be built into `outer`. Without what else stood in it: an
 *  address can hold a key. */
export function link(inner, outer) {
  const [u, page] = [new URL(inner), new URL(outer)]
  const tube = /(^|\.)youtube(-nocookie)?\.com$/.test(u.hostname) && (u.searchParams.get('v') || u.pathname.match(/^\/(?:embed|shorts|live)\/([\w-]{6,})/)?.[1])
  if (tube) return t => `https://www.youtube.com/watch?v=${tube}` + (t ? `&t=${Math.floor(t)}s` : '')
  const vimeo = /(^|\.)vimeo\.com$/.test(u.hostname) && u.pathname.match(/\/(\d{5,})/)?.[1]
  if (vimeo) return t => `https://vimeo.com/${vimeo}` + (t ? `#t=${Math.floor(t)}s` : '')
  // Elsewhere the page may not know what a time is, but this one shows it, and Chrome does for a bare video.
  return t => page.origin + page.pathname + (t ? `#t=${Math.floor(t)}` : '')
}

// ---- words
const fold = t => t.normalize('NFD').replace(/\p{M}/gu, '').toLowerCase()
/** The same letters, with where each stood. */
function folded(text) {
  let out = ''
  const at = []
  for (let i = 0; i < text.length; i++) for (const c of fold(text[i])) (out += c), at.push(i)
  return { out, at }
}
const ready = new WeakMap() // so that a letter more doesn't cost all of it again
const clean = text => text.replace(/\s+/g, ' ').trim()
/** Rows with these words, one after the other and also over the end of a row. Otherwise those that have all of them near each other. */
export function hits(rows, text) {
  const want = fold(clean(text))
  if (!want) return { rows: [], ranges: [] }
  if (!ready.has(rows)) ready.set(rows, rows.map(r => folded(clean(r.text))))
  const all = ready.get(rows)
  const [found, ranges] = [new Set(), []]
  const mark = (i, a, b) => {
    found.add(i)
    ranges.push([i, all[i].at[a], all[i].at[b - 1] + 1])
  }
  for (let i = 0; i < all.length; i++) {
    const [one, next] = [all[i].out, all[i + 1]?.out ?? '']
    for (let at = one.indexOf(want); at >= 0; at = one.indexOf(want, at + want.length)) mark(i, at, at + want.length)
    const over = `${one} ${next.slice(0, want.length)}`.indexOf(want, Math.max(0, one.length - want.length + 1))
    if (over >= 0 && over < one.length && over + want.length > one.length + 1) {
      mark(i, over, one.length)
      mark(i + 1, 0, over + want.length - one.length - 1)
    }
  }
  if (!found.size && want.includes(' ')) {
    const each = want.split(' ')
    for (let i = 0; i < all.length; i++) {
      const near = `${all[i].out} ${all[i + 1]?.out ?? ''}`
      if (each.every(w => near.includes(w)) && each.some(w => all[i].out.includes(w)))
        for (const j of [i, i + 1]) for (const w of each) { const at = all[j]?.out.indexOf(w) ?? -1; if (at >= 0) mark(j, at, at + w.length) }
    }
  }
  return { rows: [...found].sort((a, b) => a - b), ranges }
}

// ---- the part about something
const SMALL = new Set('a an and are about as at be been but by can could did do does for from get got had has have he her his how i if in into is it its just like me more my no not of on one only or our out part parts play say says section she should show so some something talk talks tell than that the their them then there these they this to up us video was we were what when where which who why will with would you your der die das ein eine einen einem und oder uber von zu zum zur mit fur auf im in ist sind wie was wo wann teil nur den dem des le la les un une des du de et ou sur dans pour est sont el los las una y o en con por que del'.split(' '))
const cutter = new Intl.Segmenter(undefined, { granularity: 'word' })
const words = text => [...cutter.segment(fold(text))].filter(s => s.isWordLike).map(s => s.segment)
/** "bees" and "bee", "planted" and "planting": the same start, and little that differs behind it. */
function same(a, b) {
  if (a === b) return true
  const [s, l] = a.length < b.length ? [a, b] : [b, a]
  if (s.length < 3) return false
  let n = 0
  while (n < s.length && s[n] === l[n]) n++
  return n >= Math.max(3, s.length - 2) && l.length - n <= 3
}
const COST = 0.012
/** { parts: [[from, to]…], sure }: stretches where these words are dense. Sure when nearly all of what he named comes up close together. */
export function find(rows, text, duration = rows.at(-1).end) {
  const asked = words(text)
  const terms = [...new Set(asked.filter(w => !SMALL.has(w)))]
  const none = { parts: [], sure: false }
  if (!terms.length) return none
  const has = rows.map(r => { const w = words(r.text); return terms.map(t => w.some(x => same(t, x))) })
  const weight = terms.map((_, k) => Math.log(1 + rows.length / (has.filter(r => r[k]).length || 0.5)))
  const total = weight.reduce((a, b) => a + b, 0)
  const cover = (from, to) => weight.reduce((n, w, k) => n + (has.slice(from, to + 1).some(r => r[k]) ? w : 0), 0) / total
  // A row with his words is worth what they weigh, and every second without them costs. A part is a run of rows that is worth most.
  const worth = rows.map((r, i) => weight.reduce((n, w, k) => n + (has[i][k] ? w : 0), 0) / total - (r.end - r.at) * COST)
  const parts = []
  for (let i = 0, sum = 0, from = 0, open = null; i <= rows.length; i++) {
    const gap = i && i < rows.length ? Math.max(0, rows[i].at - rows[i - 1].end) * COST : 0
    if (i === rows.length || sum + worth[i] - gap <= 0) {
      if (open) parts.push(open)
      open = null
      sum = 0
      if (i < rows.length && worth[i] > 0) (sum = worth[i]), (from = i), (open = { first: i, last: i, sum })
      continue
    }
    if (!open) from = i
    sum += worth[i] - (open ? gap : 0)
    if (!open || sum > open.sum) open = { first: from, last: i, sum }
  }
  if (!parts.length) return none
  for (const p of parts) {
    p.cover = cover(p.first, p.last)
    // A word said in passing, a while before the matter itself, adds nothing.
    while (p.first < p.last && !has[p.first + 1].some(Boolean) && cover(p.first + 1, p.last) >= p.cover - 1e-9) do p.first++; while (!has[p.first].some(Boolean))
  }
  const top = Math.max(...parts.map(p => p.cover))
  const best = parts.filter(p => p.cover >= top * 0.85).sort((a, b) => b.sum - a.sum).slice(0, 3)
  const good = best.filter(p => p.sum >= best[0].sum * 0.6).sort((a, b) => a.first - b.first)
  const joined = []
  for (const p of good) {
    // What follows a sentence belongs to it.
    while (rows[p.last].end - rows[p.first].at < 30 && p.last + 1 < rows.length) p.last++
    const [from, to] = [rows[p.first].at, Math.min(rows[p.last].end, duration || Infinity)]
    if (joined.length && from <= joined.at(-1)[1] + 1) joined.at(-1)[1] = Math.max(joined.at(-1)[1], to)
    else joined.push([from, to])
  }
  // One word that is said here and there names no part of its own.
  const others = parts.filter(p => !good.includes(p) && p.cover >= top * 0.85).length
  return { parts: joined, sure: top >= 0.7 && (terms.length > 1 || joined.length + others < 3) }
}

// ---- times in an answer
const MARK = /\[?((?:\d{1,2}:)?\d{1,3}:\d{2})\]?/g
const seconds = t => t.split(':').reduce((n, x) => n * 60 + +x, 0)
/** The row a time belongs to. One that the captions don't have is made up, and leads nowhere. */
const row = (rows, t) => {
  const i = rows.findLastIndex(r => Math.floor(r.at) <= t)
  return i >= 0 && t <= rows.at(-1).end + 1 ? rows[i] : null
}
export const marks = {
  /** Turns the times in what the agent wrote into something to press. It can only move the video. */
  into(node, rows, jump) {
    const walk = document.createTreeWalker(node, NodeFilter.SHOW_TEXT)
    const texts = []
    for (let n; (n = walk.nextNode()); ) if (!n.parentElement.closest('button, a, code')) texts.push(n)
    for (const n of texts) {
      const out = []
      let from = 0
      for (const m of n.data.matchAll(MARK)) {
        const r = row(rows, seconds(m[1]))
        if (!r) continue
        out.push(n.data.slice(from, m.index), h('button', { type: 'button', className: 'at', 'aria-label': `Play from ${clock(r.at)}`, title: r.text.slice(0, 200), onclick: () => jump(r.at) }, clock(r.at)))
        from = m.index + m[0].length
      }
      if (from) n.replaceWith(...out, n.data.slice(from))
    }
  },
  /** "[1:20] to [2:05] what" on each line, as stretches to play. */
  parts(text, rows) {
    return text.split('\n').flatMap(l => {
      const [a, b] = [...l.matchAll(MARK)].map(m => row(rows, seconds(m[1])))
      return a ? [[a.at, Math.max(b?.end ?? 0, a.end)]] : []
    }).sort((a, b) => a[0] - b[0]).slice(0, 6)
  },
}
/** What of a selection lies in this node. */
export function part(selection, node) {
  const [all, own] = [selection.getRangeAt(0), new Range()]
  own.selectNodeContents(node)
  if (all.compareBoundaryPoints(Range.START_TO_START, own) > 0) own.setStart(all.startContainer, all.startOffset)
  if (all.compareBoundaryPoints(Range.END_TO_END, own) < 0) own.setEnd(all.endContainer, all.endOffset)
  return own.toString()
}
