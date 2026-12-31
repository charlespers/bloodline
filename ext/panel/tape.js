// What a task did on its pages, one line a step, with the page before and after. He goes through it with the arrow keys.
import { call, onChange, onState, unwatch, watch } from '../link.js'
import { page } from './commands.js'
import { tip } from './composer.js'
import { clock, cursor, h, keyed, line, span, steady } from './dom.js'
import { save } from './tape-file.js'
import { steps as count } from './tape-door.js'
import { S } from './state.js'

const LOOKS = 'The page looked the same before and after.'
const PRESS = /^(click|download|file)$/
const ACTS = /^(open|click|fill|choose|file|download)$/
const odd = s => s.wrong || s.why.length > 0
let now = null
onChange(m => now && (m.kind === 'forgot' || (m.kind === 'tape' && m.scope === 'task:' + now.id)) && now.again())
// The page can be there before the connection, and stay when it goes.
onState(({ on }) => on && now?.again())

/** Asks for a few words. Gives them, or null when he left it. */
function say({ title, words, value = '', act, empty }) {
  return new Promise(done => {
    const text = h('textarea', { value, 'aria-label': title, dir: 'auto', maxLength: 500, onkeydown: e => e.key === 'Enter' && !e.shiftKey && !e.isComposing && (e.preventDefault(), give()) })
    const give = () => {
      if (!empty && !text.value.trim()) return text.focus()
      done(text.value.trim())
      box.close()
    }
    const box = h('dialog', { className: 'say', 'aria-label': title, onclose: () => (box.remove(), cursor(), done(null)) }, h('h3', {}, title), h('p', {}, words), text,
      h('div', { className: 'acts' }, h('button', { type: 'button', className: 'btn go', onclick: give }, act, h('kbd', {}, 'Enter')), h('button', { type: 'button', className: 'btn', onclick: () => box.close() }, 'Leave it')))
    document.body.append(box)
    box.showModal()
    text.select()
  })
}

/** Every picture of the tape, the nearest first, many in one answer. By the time he holds an arrow key down they are here. */
class Pictures {
  all = new Map()
  want = []
  ask(ids) {
    this.want = [...new Set(ids)].filter(id => id && !this.all.has(id))
    if (!this.busy) this.fetch()
  }
  async fetch() {
    this.busy = true
    while (this.want.length && !this.over) {
      const got = await call('tape.pictures', { ids: this.want.slice(0, 40) }).catch(() => null)
      if (!got?.length) break
      for (const p of got) {
        const blob = p.data && new Blob([Uint8Array.fromBase64(p.data)], { type: 'image/webp' })
        this.all.set(p.id, blob ? { ...p, data: null, blob, url: URL.createObjectURL(blob) } : null)
      }
      this.want = this.want.filter(id => !this.all.has(id))
      this.come?.()
    }
    this.busy = false
  }
  end() {
    this.over = true
    for (const p of this.all.values()) if (p) URL.revokeObjectURL(p.url)
  }
}

export function open(root, id, screen) {
  screen.title = 'What it did'
  const link = document.head.appendChild(h('link', { rel: 'stylesheet', href: new URL('./tape.css', import.meta.url).href }))
  const pictures = new Pictures()
  let tape = null
  let at = 0
  let side = 'after'
  let loading = 0

  // ---- the parts of the page
  const view = which => {
    const [img, spot, none, what] = [h('img', { alt: '', hidden: true }), h('i', { hidden: true }), h('span', {}), h('span', {})]
    return { which, img, spot, none, what, node: h('figure', {}, h('figcaption', {}, what), h('div', { className: 'frame' }, none, img, spot)) }
  }
  const [before, after] = [view('before'), view('after')]
  const sides = ['before', 'after'].map(which => h('button', { type: 'button', title: which === 'before' ? '←' : '→', onclick: () => ((side = which), draw(), film.focus()) }, which === 'before' ? 'Before' : 'After'))
  const says = h('div', { className: 'says', 'aria-live': 'polite' })
  const button = (words, title, run) => h('button', { type: 'button', title, onclick: run }, words)
  const redo = button('Do it again from here', 'Sends the task a message', again)
  const ban = button('Never do this step again', 'Keeps a rule', never)
  const next = button('Next to look at', 'Shift+↓', () => (jump(1), film.focus()))
  const line_ = h('div', { className: 'all', 'aria-hidden': 'true', onclick: e => (choose([...line_.children].indexOf(e.target.closest('span'))), film.focus()) })
  const film = h('div', { className: 'film', role: 'listbox', tabIndex: 0, 'aria-label': 'Steps', onkeydown: e => !e.defaultPrevented && key(e) && e.preventDefault(), onclick: e => {
    const row = e.target.closest('.row')
    if (row) choose(tape.steps.findIndex(s => s.id === row.dataset.id))
  } })
  const show = h('div', { className: 'show' }, h('div', { className: 'pair' }, before.node, after.node), says, h('div', { className: 'do' }, next, redo, ban, button('Save as a file', 'One page to send to somebody', () => save(tape, pictures)), button('Forget', 'Takes every step and picture of this task away', forget)), line_)
  const box = h('div', { className: 'tape', hidden: true }, show, film)
  const empty = h('p', { className: 'nothing' }, 'Looking')
  root.append(empty, box)

  async function load() {
    try {
      const got = await call('tape.get', { task: id })
      if (now !== me) return
      const [last, had] = [!tape || at >= tape.steps.length - 1, tape?.steps[at]?.id]
      // The first time he lands on what went wrong, if anything did. After that he stays where he is, or at the end while it works.
      const first = !tape && got.steps.findLastIndex(s => s.wrong)
      tape = got
      const same = got.steps.findIndex(s => s.id === had)
      at = first !== false && first >= 0 ? first : last || same < 0 ? got.steps.length - 1 : same
      rows()
      choose(at)
      if (first !== false && document.activeElement?.tagName !== 'BUTTON') film.focus()
    } catch (e) {
      if (now === me) empty.textContent = line(e.message)
    }
  }
  const me = (now = { id, again: () => (clearTimeout(loading), (loading = setTimeout(load, 150))) })
  pictures.come = () => draw()
  watch('task:' + id).then(load, load)

  function rows() {
    const none = !tape.steps.length
    box.hidden = none
    empty.hidden = !none
    if (none) return void (empty.textContent = `There is nothing on the tape. It keeps what a task does on web pages, for ${tape.days} days.`)
    const items = []
    let turn = 0
    const many = new Set(tape.steps.map(s => s.message)).size > 1
    tape.steps.forEach((s, i) => {
      if (many && s.message !== turn) items.push({ id: 'h' + s.message, head: tape.turns.find(t => t.message === s.message)?.text || 'A message that is gone' })
      turn = s.message
      items.push({ ...s, n: i + 1 })
    })
    if (tape.rules.length) items.push({ id: 'rules', rules: tape.rules })
    keyed(film, items, s => s.id, steady(s => JSON.stringify([s.head, s.rules, s.n, s.words, s.error, s.why, s.sent, s.wrong, s.waited]), s => {
      if (s.head) return h('h2', { role: 'presentation' }, h('span', { dir: 'auto' }, s.head))
      if (s.rules) return h('div', { className: 'rules', role: 'presentation' }, h('h2', { style: 'padding-inline: 0' }, tape.project ? `Never again in ${line(tape.project)}` : 'Never again in tasks without a project'),
        ...s.rules.map(r => h('p', { dir: 'auto' }, r.words, h('button', { type: 'button', onclick: e => (e.stopPropagation(), allow(r)) }, 'Allow it again'))))
      const small = s.error || s.sent[0]?.words || s.why[0]
      return h('div', { className: `row ${s.wrong ? 'bad' : ''}`, role: 'option', id: 'step' + s.id, 'data-id': s.id }, h('span', { className: `mark ${s.wrong ? 'bad' : s.sent.length ? 'run' : s.why.length ? 'new' : ''}` }), h('span', {}, s.n), h('b', { dir: 'auto' }, line(s.words)),
        h('time', {}, s.waited >= 1 ? `${span(s.waited)} for you` : s.took >= 1 ? span(s.took) : ''), small && h('small', { dir: 'auto', className: s.wrong ? 'bad' : s.sent.length ? 'said' : null }, line(small)))
    }))
    line_.replaceChildren(...tape.steps.map(s => h('span', { className: s.wrong ? 'bad' : s.sent.length ? 'sent' : s.why.length ? 'odd' : null })))
    const [wrong, others] = [tape.steps.filter(s => s.wrong).length, tape.steps.filter(s => !s.wrong && s.why.length).length]
    film.setAttribute('aria-label', `${count(tape.steps.length)}, ${wrong} went wrong, ${others} took long or were repeated. Shift with an arrow goes to those.`)
    next.hidden = !tape.steps.some(odd)
    next.textContent = `Next to look at (${wrong + others})`
  }

  function choose(i) {
    const s = tape.steps[(at = Math.max(0, Math.min(i, tape.steps.length - 1)))]
    if (!s) return
    film.querySelector('[aria-selected]')?.removeAttribute('aria-selected')
    line_.querySelector('.here')?.classList.remove('here')
    line_.children[at]?.classList.add('here')
    const row = document.getElementById('step' + s.id)
    row?.setAttribute('aria-selected', 'true')
    row?.scrollIntoView({ block: 'nearest' })
    film.setAttribute('aria-activedescendant', 'step' + s.id)
    // Outwards from here, so that wherever he goes the pictures are there first. Once all are here there is nothing to ask for.
    if (!pictures.all.has(s.after) || pictures.want.length) {
      const near = []
      for (let d = 0; d < tape.steps.length; d++) for (const x of d ? [tape.steps[at + d], tape.steps[at - d]] : [s]) if (x) near.push(x.after, x.before)
      pictures.ask(near)
    }
    draw()
  }
  function put(v, s) {
    const p = pictures.all.get(s[v.which])
    v.img.hidden = !p
    if (p && v.img.src !== p.url) v.img.src = p.url
    v.img.alt = p ? `The page ${v.which} step ${at + 1}` : ''
    v.none.textContent = p ? '' : s[v.which] && p !== null ? 'Loading' : !s[v.which] && v.which === 'before' && !at ? 'Nothing was open before this.' : 'There is no picture of this.'
    // Where it pressed or typed. After a press the page can be another one, so there only before it.
    const [x, y, width, height] = s.spot || []
    const there = p?.view && width > 0 && (v.which === 'before' || !PRESS.test(s.kind) || s.before === s.after)
    v.spot.hidden = !there
    if (there) for (const [k, n] of [['left', (x - p.view.x) / p.view.width], ['top', (y - p.view.y) / p.view.height], ['width', width / p.view.width], ['height', height / p.view.height]]) v.spot.style[k] = `${n * 100}%`
    if (there && p.view.height) v.img.parentNode.style.aspectRatio = `${p.view.width} / ${p.view.height}`
  }
  let drawn = ''
  function draw() {
    const s = tape?.steps[at]
    if (!s) return
    const wide = root.clientWidth >= 720
    const same = !!s.after && s.before === s.after
    const which = same ? 'after' : side
    before.node.hidden = same || (!wide && which !== 'before')
    after.node.hidden = !same && !wide && which !== 'after'
    for (const v of [before, after]) put(v, s)
    const task = S.tasks.get(id)
    const busy = /working|queued|asking/.test(task?.state)
    const sign = JSON.stringify([s, at, wide, same, which, busy])
    if (sign === drawn) return
    drawn = sign
    if (wide || same) [before.what.textContent, after.what.textContent] = ['Before', same ? LOOKS : 'After']
    else (which === 'before' ? before : after).what.replaceChildren(sides[0], ' ', sides[1])
    sides.forEach((b, i) => b.setAttribute('aria-pressed', String((i ? 'after' : 'before') === which)))
    for (const f of [before, after]) f.what.style.display = wide || same ? '' : 'flex'
    says.replaceChildren(h('div', {}, h('div', { dir: 'auto' }, h('b', {}, line(s.words))),
      s.error && h('p', { className: 'bad', dir: 'auto' }, line(s.error)),
      ...s.sent.map(x => h('p', { dir: 'auto', className: x.bad ? 'bad' : 'odd' }, x.words)),
      s.why.length > 0 && h('p', { className: 'odd' }, s.why.join('. ') + '.'),
      h('p', { dir: 'auto' }, [clock(s.at), s.waited >= 1 && `waited ${span(s.waited)} for you`, s.url && s.kind !== 'open' && line(URL.parse(s.url)?.host + URL.parse(s.url)?.pathname), s.signed && 'signed in'].filter(Boolean).join(', ')),
      ...s.sent.filter(x => x.facts?.length).map(x => h('details', {}, h('summary', {}, 'What was sent'), h('dl', {}, ...x.facts.flatMap(([k, v]) => [h('dt', {}, k.replace(/^Request\./, '')), h('dd', {}, String(v))]))))))
    redo.disabled = busy
    redo.title = busy ? 'It is still at work' : 'Sends the task a message'
    ban.hidden = !ACTS.test(s.kind)
  }

  // ---- what he does with it
  function jump(way) {
    for (let i = at + way, n = tape.steps.length; n; i += way) {
      const k = (i + n * 2) % n
      if (odd(tape.steps[k]) || k === at) return choose(k)
    }
  }
  function key(e) {
    if (!tape?.steps.length || e.altKey || e.ctrlKey || e.metaKey) return false
    const page_ = Math.max(1, Math.floor(film.clientHeight / 28) - 1)
    const to = { ArrowDown: at + 1, ArrowUp: at - 1, Home: 0, End: tape.steps.length - 1, PageDown: at + page_, PageUp: at - page_ }[e.key]
    if (e.shiftKey && /^Arrow(Down|Up)$/.test(e.key)) jump(e.key === 'ArrowDown' ? 1 : -1)
    else if (e.key === 'ArrowLeft' || e.key === 'ArrowRight') (side = e.key === 'ArrowLeft' ? 'before' : 'after'), draw()
    else if (to !== undefined) choose(to)
    else return false
    return true
  }
  async function again() {
    const [s, n] = [tape.steps[at], at + 1]
    const sent = tape.steps.slice(at).filter(x => x.message === s.message && x.sent.some(y => y.facts && !y.bad)).length
    const twice = sent && `From here on it sent ${sent === 1 ? 'something' : `${sent} things`} the last time. Done again, that goes out a second time. `
    const words = await say({ title: `Do it again from step ${n}?`, words: `${twice || ''}The task gets a message. It opens ${line(URL.parse(s.url)?.host || 'the page')} anew, does what the page needs to get to this step, and goes on from there. Before anything is sent you are asked again. What should be different? This can stay empty.`, act: 'Do it again', empty: true })
    if (words === null) return film.focus()
    await call('tape.again', { id: s.id, words }).then(() => page.go({ id }), e => tip(line(e.message)))
  }
  async function never() {
    const s = tape.steps[at]
    const what = { open: `open ${line(URL.parse(s.url)?.host + (URL.parse(s.url)?.pathname || ''))}`, fill: `type anything into “${line(s.label)}”`, choose: `choose anything in “${line(s.label)}”`, download: `download “${line(s.label)}”`, file: `attach a file at “${line(s.label)}”` }[s.kind] || `press “${line(s.label)}”`
    const where = s.kind === 'open' ? '' : ` on ${line(URL.parse(s.url)?.host || 'this site')}`
    const words = await say({ title: tape.project ? `A rule for ${line(tape.project)}` : 'A rule for tasks without a project', words: 'Agents are told this in your words. This step itself is refused, whatever they make of it. You find the rule below the steps, and in Memory.', value: `Never ${what}${where}.`, act: 'Keep the rule' })
    if (words === null) return film.focus()
    await call('tape.never', { id: s.id, words }).then(r => tip('The rule is kept.', 'Undo', () => allow(r)), e => tip(line(e.message)))
    film.focus()
    me.again()
  }
  const allow = r => call('memory.drop', { id: r.id }).then(() => (tip('It may be done again.'), me.again()), e => tip(line(e.message)))
  async function forget() {
    const words = `${count(tape.steps.length)} and their pictures go. What was said and what was sent stays with the task.`
    const box = h('dialog', { className: 'say', 'aria-label': 'Forget this tape?', onclose: () => box.remove() }, h('h3', {}, 'Forget this tape?'), h('p', {}, words), h('div', { className: 'acts' },
      h('button', { type: 'button', className: 'btn danger', onclick: () => (box.close(), call('tape.forget', { task: id }).then(load, e => tip(line(e.message)))) }, 'Forget it'), h('button', { type: 'button', className: 'btn', onclick: () => box.close() }, 'Keep it')))
    document.body.append(box)
    box.showModal()
  }
  const sized = new ResizeObserver(() => draw())
  sized.observe(root)
  return {
    draw, key,
    back: () => (page.go({ id }), true),
    end() {
      now = null
      clearTimeout(loading)
      sized.disconnect()
      pictures.end()
      unwatch('task:' + id)
      link.remove()
    },
  }
}
