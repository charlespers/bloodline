// One question. What we saw ourselves stands apart from what the agent says, and Yes sleeps until he can have read it.
import { call, maybe } from '../link.js'
import { load } from './blobs.js'
import { ago, exact, h, line } from './dom.js'
import * as drafts from './drafts.js'
import { each, list, says, sift } from './facts.js'
import { keyOf, S, who } from './state.js'

const SLEEP = 400
const no = c => c.key === 'no'
const MORE = 5
/** `scroller` is what the card scrolls in. `over(answered)` is called when it is dealt with. `here`: it stands in its own task. */
export function card(ask, { scroller, over, open, opens, position, next, note, wall, fresh, here }) {
  let sending = false
  let looked = 0 // milliseconds it was before his eyes
  let since = null // when it came before his eyes, this time
  let seen = [] // the parts of it he has seen, from and to, in any order
  let whole = false
  let picture = !ask.picture || (!ask.source?.startsWith('far:') && ask.facts?.[0]?.[0] === 'Method') // whether it is there, known to be missing, or folded away
  let slept = false
  let wake = 0
  let width = 0

  const remote = ask.source?.startsWith('far:')
  const act = ask.kind !== 'question'
  const choices = ask.choices || []
  const yes = choices.find(c => c.key === 'yes')
  const pick = ask.pick ?? ask.default?.choice
  // Several requests of a recorded job, all of them under one yes.
  const many = ask.source?.startsWith('show:') && ask.facts?.some(([name]) => name === 'Row')
  const { held, act: odd, sent, rows: all } = sift(ask, remote || many)
  const rows = many ? each(all) : all
  // Who, what about, the message and what is odd stand open. The rest is one press away, by name.
  const [shown, folded] = held ? [[...sent, ...rows].filter(r => r.first), [...sent, ...rows].filter(r => !r.first)] : [[], []]
  // Whom it goes to stands in the question itself, so it isn't said again below it.
  const to = held && / to /.test(says(ask, yes || {})) && shown.find(r => r.name === 'To')
  if (to) shown.splice(shown.indexOf(to), 1)
  const label = c => line(to ? c.label : says(ask, c))
  // What can't be undone takes two keys. The first one marks it, and it says what the second one is.
  let sure = null
  const enter = h('kbd', { 'aria-hidden': 'true' }, 'Enter')
  const mark = x => {
    if (sure === x) return
    sure?.b.removeAttribute('data-sure')
    enter.remove()
    sure = x
    sure?.b.toggleAttribute('data-sure', true)
    sure?.b.append(enter)
    sure?.b.focus()
    show()
  }
  const buttons = choices.map((c, i) => {
    const key = act && c.key === 'yes' ? 'Y' : act && no(c) ? 'N' : String(i + 1)
    const props = { type: 'button', 'aria-disabled': 'true', 'aria-keyshortcuts': key, onclick: () => answer(c), onblur: () => mark(null) }
    const b = act
      ? h('button', { ...props, className: `btn ${c.danger ? 'danger' : no(c) === !!ask.marks?.length ? 'go' : ''}` }, label(c), h('kbd', { 'aria-hidden': 'true' }, key))
      : h('button', { ...props, className: `choice ${c.danger ? 'danger' : ''}` }, h('kbd', { 'aria-hidden': 'true' }, key), h('span', { dir: 'auto' }, label(c)),
          pick === c.key || c.note ? h('small', {}, [pick === c.key && 'The agent’s pick', c.note].filter(Boolean).join(': ')) : null)
    return { c, b, key }
  })
  const secret = ask.kind === 'secret'
  const code = secret && !remote && ask.job?.startsWith('keys-code-')
  const place = 'ask:' + ask.id
  // In its own task the box below is where he answers. A secret goes there never.
  const own = code || ask.free && (!here || secret)
    ? h('input', {
        className: 'own', type: secret ? 'password' : 'text', autocomplete: 'off', dir: 'auto', value: secret ? '' : drafts.now(place).text,
        inputMode: code ? 'numeric' : null, placeholder: code ? 'Code only' : secret ? 'Goes only to the page' : choices.length ? 'Or write your own answer' : 'Your answer', 'aria-label': 'Your own answer',
        oninput: () => {
          if (secret) return
          drafts.write(place, own.value)
          for (const x of buttons) x.b.toggleAttribute('data-named', x.c === named(own.value))
        },
        onkeydown: e => {
          if (/^Arrow(Up|Down)$/.test(e.key) && !own.value && buttons.length) return e.preventDefault(), buttons.at(e.key === 'ArrowUp' ? -1 : 0).b.focus()
          if (e.key !== 'Enter' || e.isComposing) return
          e.preventDefault()
          // "2" is the second choice, "2 of them" is an answer.
          const c = secret ? null : named(own.value)
          if (c?.danger || c?.key === 'yes') return mark(buttons.find(x => x.c === c))
          if (own.value.trim()) c ? answer(c) : answer({ key: 'text' }, own.value)
        },
      })
    : null
  const decide = ask.free && !act && choices.length > 1 && !choices.some(c => c.key === 'decide')
  const hint = h('span', { role: 'status' })
  // His own words in place of the agent's. Text with hidden characters is shown for what it is, and not put in a box that hides them.
  let draft = null
  const editor = r => ask.editable && r.draft && exact(r.value).every(x => typeof x === 'string') && (draft = h('textarea', {
    rows: 1, dir: 'auto', value: drafts.now(place).text || r.value, 'aria-label': 'The text, which you can change', 'aria-keyshortcuts': 'E',
    oninput: () => (drafts.write(place, edited() ?? ''), show()),
    onkeydown: e => {
      if (e.key !== 'Enter' || !(e.ctrlKey || e.metaKey) || e.isComposing) return
      e.preventDefault()
      e.stopPropagation()
      answer(yes)
    },
  }))
  const was = sent.find(r => r.draft)?.value
  const edited = () => (draft && draft.value !== was ? draft.value : undefined)
  // Everything he saw stays as it is, except the text.
  const more = ask.grant && yes && h('p', { className: 'more' },
    h('button', { type: 'button', 'aria-disabled': 'true', 'aria-keyshortcuts': String(MORE), onclick: () => answer(yes, undefined, MORE) }, `${label(yes)}, and the next ${MORE} like this`, h('kbd', { 'aria-hidden': 'true' }, String(MORE))),
    h('small', {}, `Like this means to ${line(ask.grant.to)}, from the same page and button. Only the text may differ. Anything else asks you again, and it ends with the task.`))
  const shot = ask.picture ? h('img', { alt: 'The page as it was when the agent asked', hidden: true }) : null

  // A command is what it is about. Where it would run comes after it.
  if (!held) rows.sort((a, b) => /^(command|input)$/i.test(b.name) - /^(command|input)$/i.test(a.name))
  const said = ask.words && [h('h4', {}, 'The agent says'), h('p', { className: 'words', dir: 'auto' }, exact(ask.words))]
  const rest = held && !!(folded.length || ask.words || shot) && h('details', { className: 'rest' },
    h('summary', { 'aria-keyshortcuts': 'V', onclick: () => moved() }, `Also: ${[...folded.map(r => r.name), ask.words && 'what the agent says', shot && 'a picture of the page'].filter(Boolean).join(', ')} `, h('kbd', { 'aria-hidden': 'true' }, 'V')),
    folded.length ? list(folded) : null, said, shot)

  const at = h('span', {}, [position, ago(ask.made)].filter(Boolean).join(', '))
  const later = next && h('button', { type: 'button', hidden: !position, onclick: next }, 'Later ', h('kbd', {}, 'L'))
  const box = h('section', { className: `card ${fresh ? 'next' : ''}`, tabIndex: -1, 'aria-label': `Question: ${line(ask.title)}`, 'data-ask': ask.id },
    h('p', { className: 'from', hidden: here && !position }, h('span', { dir: 'auto' }, here ? '' : ask.job === 'cdp' ? 'Browser script' : line(who(ask.source))), at),
    remote && h('p', { className: 'now bad' }, 'Your answer goes to that machine. Check its claims separately.'),
    note && h('p', { className: 'now bad' }, note),
    h('h3', { dir: 'auto' }, to ? [exact(`${says(ask, yes)}?`), h('small', {}, `on ${ask.facts[1][1].split('/')[2]}`)] : exact(ask.title)),
    [...odd, ...(to?.marks || [])].map(why => h('p', { className: 'warn' }, exact(why))),
    held ? list(shown, editor) : [rows.length ? [remote && h('h4', {}, 'Reported by the other machine'), list(rows)] : null, shot, said],
    choices.length ? h('div', { className: act ? 'acts' : 'choices' }, buttons.map(x => x.b), act && hint) : null,
    more,
    rest,
    own,
    h('p', { className: 'foot' },
      !(act && choices.length) && hint,
      (here || own) && (choices.length || decide || open || (later && position) || (ask.editable && draft)) && h('span', { className: 'esc' }, h('kbd', {}, 'Esc'), ' first, then a key'),
      ask.editable && draft && h('button', { type: 'button', onclick: () => draft.focus() }, 'Change the text ', h('kbd', {}, 'E')),
      ask.default && h('span', {}, `Takes “${line(choices.find(c => c.key === ask.default.choice)?.label ?? ask.default.choice)}” at ${new Date(ask.default.at * 1000).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' })} if you don’t answer`),
      decide && h('button', { type: 'button', onclick: () => answer({ key: 'text' }, 'You decide.') }, 'You decide ', h('kbd', {}, 'D')),
      open && h('button', { type: 'button', onclick: open }, `${opens} `, h('kbd', {}, 'T')),
      later))

  /** What stands below the part that opens or closes is somewhere else then, so it has not been seen there. */
  const moved = () => {
    const at = rest.getBoundingClientRect().top - box.getBoundingClientRect().top
    seen = seen.filter(([from]) => from < at).map(([from, to]) => [from, Math.min(to, at)])
  }
  const ready = c => S.live.asks && !sending && slept && (whole || (act && no(c)))
  function show() {
    for (const { c, b } of buttons) b.setAttribute('aria-disabled', String(!ready(c)))
    const mine = edited() !== undefined
    if (draft) buttons.find(x => x.c.key === 'yes').b.firstChild.textContent = mine ? `${label(yes)}, with your text` : label(yes)
    // What he wrote himself is for this one only.
    if (more) more.hidden = mine
    more?.firstChild.setAttribute('aria-disabled', String(!ready(yes)))
    hint.textContent = sending ? 'Recording your answer' : !S.live.asks ? 'You can answer once bloodline is back' : !whole && slept ? `There is more you haven’t seen${yes ? '. Y goes there' : ''}` : sure ? 'Once more, or Enter, and it is done' : ''
  }
  /** Where the first part begins that he hasn't seen. */
  function gap() {
    seen.sort((a, b) => a[0] - b[0])
    let at = 0
    for (const [from, to] of seen) if (from <= at + 1) at = Math.max(at, to)
    return at
  }
  /** Looks how much of it is on the screen. */
  function look() {
    if (!box.isConnected) return
    const here = document.visibilityState === 'visible'
    if (here && since === null) {
      since = performance.now()
      slept = false
      clearTimeout(wake)
      wake = setTimeout(() => ((slept = true), show()), SLEEP)
    } else if (!here && since !== null) {
      looked += performance.now() - since
      since = null
      slept = false
    }
    if (here && !whole) {
      const me = box.getBoundingClientRect()
      const frame = scroller.getBoundingClientRect()
      if (me.width !== width) [seen, width] = [[], me.width]
      const [top, end] = [Math.max(me.top, frame.top) - me.top, Math.min(me.bottom, frame.bottom) - me.top]
      if (end > top) seen.push([top, end])
      whole = picture && gap() >= me.height - 2
    }
    show()
  }
  const size = new ResizeObserver(look)
  size.observe(box)
  scroller.addEventListener('scroll', look, { passive: true })
  document.addEventListener('visibilitychange', look)
  const again = () => {
    // Back from another window: a key meant for that one must not answer this.
    if (since === null) return
    looked += performance.now() - since
    since = null
    look()
  }
  addEventListener('focus', again)
  requestAnimationFrame(look)
  const pictured = () => ((picture = true), look())
  if (shot) load(ask.picture).then(url => {
    if (url) Object.assign(shot, { onload: pictured, hidden: false, src: url })
    else {
      shot.replaceWith(h('p', { className: 'now bad' }, 'There should be a picture here, and it can’t be loaded.'))
      pictured()
    }
  })

  async function answer(c, text, grant) {
    if (!ready(c)) {
      // He pressed Yes and has not seen all of it: what he hasn't seen comes into view, and one more press does it.
      if (slept && !whole && picture && !sending && S.live.asks) scroller.scrollBy(0, box.getBoundingClientRect().top + gap() - scroller.getBoundingClientRect().top - 24)
      return look()
    }
    if (c.key === 'yes') text ??= edited()
    if (draft && text !== undefined && !text.trim()) return (hint.textContent = 'The text is empty. Write one, or press No.')
    sending = true
    show()
    const took = Math.round(looked + performance.now() - since) / 1000
    const arg = { id: ask.id, hash: ask.hash, choice: c.key, ...(text === undefined ? {} : { text }), ...(grant && { grant }) }
    try {
      if (code && !no(c)) {
        await call('login.code', { id: ask.id, hash: ask.hash, code: own.value })
        text = 'Code sent'
      } else await call('ask.answer', { ...arg, took }, { again: true }).catch(e => (e.code === 'arguments' && /took/.test(e.message) ? call('ask.answer', arg, { again: true }) : Promise.reject(e)))
      if (draft || (own && !secret)) drafts.write(place, '')
      if (own) own.value = ''
      over({ said: text ?? says(ask, c), yes: act && c.key === 'yes' })
      // He said that he takes the page over, so he goes to it.
      if (ask.kind === 'takeover' && c.key === 'yes') wall?.(ask.task ? await keyOf(ask.task) : ask.source.slice(ask.source.indexOf(':') + 1))
    } catch (e) {
      sending = false
      if (e.code !== 'stale') {
        show()
        return (hint.textContent = e.message)
      }
      const now = await maybe('ask.get', { id: ask.id }).catch(() => null)
      over({ stale: now?.state === 'open' ? now : null })
      return now?.state === 'open' ? 'The question changed. Look at it again. Your text stays here.' : 'That question is closed. Your text stays here.'
    }
  }

  /** The choice these words name: "2", "Dismiss", "2 Dismiss". Part of one is none. */
  const named = text => {
    const plainly = s => s.toLowerCase().replace(/[\s.,:;!)“”"]+/g, ' ').trim()
    const said = plainly(text)
    return buttons.find(({ c, key }) => [key, line(c.label), `${key} ${line(c.label)}`].some(x => plainly(x) === said))?.c
  }
  return {
    box,
    ask,
    /** What he wrote in the box below. Empty when it was taken, words when it can't be yet, null when it is no answer to this. */
    async typed(text) {
      const c = named(text)
      if (act || secret || c?.danger || c?.key === 'yes') return c ? 'Answer this one on the card itself, so that nothing goes out by a word in the wrong place.' : null
      if (!c && !ask.free) return null
      if (!S.live.asks || sending) return 'You can answer once bloodline is back. Your text stays here.'
      // He read it to write this. What sleeps are the single keys.
      ;[slept, whole] = [true, true]
      since ??= performance.now()
      const [e] = await Promise.all([c ? answer(c) : answer({ key: 'text' }, text)])
      return e || ''
    },
    /** True when the key was for this card. */
    key(e) {
      if (e.ctrlKey || e.altKey || e.metaKey) return false
      const k = e.key.toLowerCase()
      const at = buttons.findIndex(x => x.key.toLowerCase() === k)
      if (at >= 0) {
        const { c } = buttons[at]
        if (e.repeat) return true
        if ((!act || remote) && c.danger && sure !== buttons[at]) ready(c) ? mark(buttons[at]) : answer(c)
        else answer(c)
        return true
      }
      if (!act && (k === 'arrowdown' || k === 'arrowup')) {
        const now = buttons.findIndex(x => x.b === document.activeElement)
        const to = now + (k === 'arrowdown' ? 1 : -1)
        if (to >= buttons.length && own) own.focus()
        else buttons[Math.max(0, Math.min(buttons.length - 1, to))]?.b.focus()
        return true
      }
      if (k === 'v' && rest) return moved(), (rest.open = !rest.open), true
      if (k === 'e' && draft) return draft.focus(), true
      if (k === String(MORE) && more && !more.hidden && !e.repeat) return answer(yes, undefined, MORE), true
      if (k === 'd' && decide && !e.repeat) return answer({ key: 'text' }, 'You decide.'), true
      if (k === 't' && open) return open(), true
      if (k === 'l' && later && !later.hidden && !e.repeat) return next(), true
      return false
    },
    /** Whether it may be answered hangs on the connection too. */
    show,
    /** Others came or went while this one is before him: "1 of 3". Nothing else on it moves. */
    among(now) {
      const words = [now, ago(ask.made)].filter(Boolean).join(', ')
      if (at.textContent !== words) at.textContent = words
      at.parentNode.hidden = !!here && !now
      if (later) later.hidden = !now
      show()
    },
    /** Where he can write, when that is in sight. A text to send is only a text until he turns to it. */
    field: () => own,
    /** `bare`: he left the field, so the keys are for the card. */
    focus: bare => (own && !bare ? own : box).focus({ preventScroll: true }),
    end() {
      size.disconnect()
      scroller.removeEventListener('scroll', look)
      document.removeEventListener('visibilitychange', look)
      removeEventListener('focus', again)
      clearTimeout(wake)
      box.remove()
    },
  }
}
