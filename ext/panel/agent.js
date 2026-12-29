// An agent that isn't a task of ours: what it does, the way to where it lives, and Stop and Nudge where it takes them.
import { call } from '../link.js'
import { page } from './commands.js'
import { tip } from './composer.js'
import { ago, h, line } from './dom.js'
import * as drafts from './drafts.js'
import * as look from './look.js'
import { S, asksFrom, APPS } from './state.js'
import { visit } from './tabs.js'

const STATE = { stuck: 'Stuck', failed: 'Failed', stopped: 'Stopped', working: 'Working', queued: 'Waiting for its turn', asking: 'Asks you', done: 'Finished', idle: 'Waits for you to write' }
const terminal = id => /^(claude|codex):/.test(id)

/** Goes to the thread in its own app, or its terminal. Where that can't be, says how he gets there. */
export async function show(id) {
  try {
    const { url, command, why } = await call('thread.act', { id, action: 'open' }, { soon: true })
    if (url) {
      // T3 Code is one page that shows any thread, so one that is open is used.
      const [had] = await chrome.tabs.query({ url: new URL(url).origin + '/*' })
      if (!had) return visit(url)
      await chrome.tabs.update(had.id, { active: true, ...(had.url !== url && { url }) })
      return chrome.windows.update(had.windowId, { focused: true })
    }
    if (command) return tip(why, 'Copy the command', async () => {
      await navigator.clipboard.writeText(command)
      tip('Copied. Paste it in a terminal.')
    })
    if (why) tip(why)
  } catch (e) {
    tip(e.message)
  }
}

export function open(root, id, screen) {
  const place = 'nudge:' + id
  const box = h('section', { className: 'card other', tabIndex: -1 })
  const picture = h('div')
  let looking = false
  const watch = () => {
    looking = !looking
    if (looking) look.open(picture, { thread: id }, watch)
    else look.end()
  }
  let drawn = ''
  let field = null
  const act = async (action, text) => {
    try {
      await call('thread.act', { id, action, ...(text && { text }) }, { soon: true })
      if (text) {
        drafts.write(place, '')
        if (field) field.value = ''
      }
      tip(action === 'stop' ? 'Stopped.' : 'It has your message.')
    } catch (e) {
      tip(e.message)
    }
  }
  // Said in his name to an agent that may do everything: only what he wrote, or the button that says it.
  const nudge = () => field.value.trim() && act('nudge', field.value.trim())
  const asks = () => asksFrom(id)[0]
  function draw() {
    const t = S.threads.get(id)
    screen.title = line(t?.title) || 'Another agent'
    const ask = asks()
    const sign = JSON.stringify([t?.title, t?.state, t?.line, t?.folder, t?.delivery, ago(t?.since), ask?.id])
    if (sign === drawn) return
    drawn = sign
    const had = document.activeElement === field
    if (!t) return box.replaceChildren(h('p', { className: 'now' }, 'It isn’t there any more.'))
    const app = APPS[id.split(':')[0]]
    box.className = `card other ${ask ? 'asks' : t.state}`
    const steers = id.startsWith('t3:')
    const going = /working|queued|stuck|asking/.test(t.state)
    field ??= h('textarea', { rows: 1, dir: 'auto', value: drafts.now(place).text, 'aria-label': 'What to tell it', autocomplete: 'off',
      oninput: () => drafts.write(place, field.value),
      onkeydown: e => e.key === 'Enter' && !e.shiftKey && !e.isComposing && (e.preventDefault(), nudge()) })
    field.placeholder = t.state === 'stuck' ? 'You seem stuck. Say what is in the way, or try another way.' : 'Go on.'
    box.replaceChildren(...[
      h('p', { className: 'from' }, h('span', {}, [app, line(t.folder).replace(/^\/home\/[^/]+/, '~')].filter(Boolean).join(', ')), h('span', {}, ago(t.since ?? t.changed))),
      h('h3', { dir: 'auto' }, line(t.title)),
      h('p', { className: `now ${/stuck|failed|stopped/.test(t.state) ? 'bad' : ''}`, dir: 'auto' }, [STATE[t.state] || t.state, line(t.line) !== (STATE[t.state] || t.state) && line(t.line)].filter(Boolean).join('. ')),
      page.delivery(t) && h('p', { className: 'now' }, page.delivery(t)),
      t.delivery?.status === 'queued' && h('button', { type: 'button', className: 'btn',
        onclick: () => call('thread.page', { id, cancel: t.delivery.receipt }).catch(e => tip(e.message)) }, 'Cancel delivery'),
      h('div', { className: 'acts' },
        ask && h('button', { type: 'button', className: 'btn go', onclick: () => page.deck(ask.id) }, 'Answer its question'),
        (steers || terminal(id)) && h('button', { type: 'button', className: `btn ${ask ? '' : 'go'}`, onclick: () => show(id) }, steers ? 'Open in T3 Code' : 'Show its terminal'),
        page.panel && (steers || terminal(id)) && h('button', { type: 'button', className: 'btn', onclick: () => page.share(id) }, 'Send this page'),
        steers && going && h('button', { type: 'button', className: 'btn', onclick: () => act('stop') }, 'Stop it'),
        going && h('button', { type: 'button', className: 'btn', onclick: watch }, 'Its browser')),
      steers ? h('p', { className: 'nudge' }, field, h('button', { type: 'button', className: 'btn', onclick: () => act('nudge', field.value.trim() || field.placeholder) }, 'Nudge'))
        : h('p', { className: 'now' }, terminal(id) ? 'It runs in a terminal, so stop it or write to it there.' : 'It takes nothing from here. Stop it or write to it in its own app.'),
    ].filter(Boolean))
    if (had) field.focus()
  }
  root.replaceChildren(box, picture)
  draw()
  ;(field?.isConnected ? field : box).focus({ preventScroll: true })
  return {
    draw,
    end: look.end,
    field: () => (field?.isConnected ? field : null),
  }
}
