import { call, onChange, onState } from '../link.js'
import { number } from '../pages.js'
import { page } from './commands.js'
import { exact, h, line } from './dom.js'
import { ready } from './plans.js'
import { onForgotten, tool } from './state.js'
import { looked, web } from './tabs.js'

document.head.append(h('link', { rel: 'stylesheet', href: 'panel/lend.css' }))
let cancel
onState(({ on }) => { if (!on) cancel?.() })
onChange(m => { if (m.kind === 'sites' || m.kind === 'agents' && m.now?.paused) cancel?.() })
onForgotten(() => cancel?.())
chrome.storage.local.onChanged.addListener(c => { if (c.pages) cancel?.() })
document.addEventListener('visibilitychange', () => { if (document.hidden) cancel?.() })

const steps = [
  ['form', 'Check the form', 'List missing or invalid fields in view. No field values. Passwords and marked card fields stay out.'],
  ['line', 'Read a line', 'Read one short visible line, such as a confirmation.'],
  ['wait', 'Wait for a change', 'Read that line once it changes. Keep this open for up to five minutes.'],
]
const button = (text, onclick, go = false) => h('button', { type: 'button', className: go ? 'btn go' : 'btn', onclick }, text)

export function open(root) {
  const place = h('p', { className: 'dim' })
  const note = h('p', { role: 'status' })
  const box = h('div')
  root.replaceChildren(h('section', { className: 'lend' }, place, note, box))
  let port, tab, pages, site, generation = 0, timer
  function stop() {
    generation++
    clearTimeout(timer)
    port?.disconnect()
    port = null
    place.textContent = ''
    note.textContent = 'The tab is yours. Nothing else will be read.'
    box.replaceChildren(button('Start again', prepare))
  }
  cancel = stop
  const show = error => { stop(); note.textContent = line(error.message) }
  const allowed = async () => {
    if (document.hidden || await number() !== pages || (await call('agents.state', {}, { pages, soon: true })).paused)
      throw Error('Page access stopped.')
    if ((await call('site.list')).includes(site)) throw Error('This site is blocked.')
  }
  async function prepare() {
    const mine = ++generation
    box.replaceChildren()
    note.textContent = 'Checking the active tab…'
    try {
      pages = await number()
      tab = await looked()
      if (!web(tab) || tab.incognito || tab.discarded || tab.frozen || tab.pendingUrl) throw Error('Open the side panel beside a loaded web page.')
      site = new URL(tab.url).origin
      await allowed()
      if (mine !== generation) return
      const [top] = await chrome.scripting.executeScript({ target: { tabId: tab.id }, files: ['page/loan.js'] })
      if (mine !== generation) return
      if (!top?.documentId) throw Error('This page did not answer.')
      const offer = button('Lend for one step', () => lend(mode, words, mine), true)
      offer.disabled = true
      timer = setTimeout(() => show(Error('The tab did not answer.')), 5000)
      port = chrome.tabs.connect(tab.id, { name: 'loan', documentId: top.documentId })
      port.onDisconnect.addListener(() => { void chrome.runtime.lastError; if (mine === generation) stop() })
      port.onMessage.addListener(async m => {
        if (mine !== generation) return
        if (m.armed) { clearTimeout(timer); offer.disabled = false; return }
        if (m.waiting) { note.textContent = 'Waiting for the line to change.'; return }
        clearTimeout(timer)
        port.disconnect()
        port = null
        if (!m.text) return show(Error(m.error || (m.timeout ? 'The line did not change in time.' : 'The tab is yours. Nothing was taken.')))
        try {
          await allowed()
          if (mine === generation) result(m.text, mine)
        } catch (e) { if (mine === generation) show(e) }
      })
      place.textContent = site
      const words = h('input', { hidden: true, placeholder: 'Words that stay, e.g. Position', maxLength: 80, 'aria-label': 'Words in the line' })
      let mode = 'form'
      const choose = key => {
        mode = key
        words.hidden = mode === 'form'
        if (!words.hidden) words.focus()
      }
      box.replaceChildren(h('b', {}, 'One step in this tab'),
        ...steps.map(([key,title,info]) => h('label', {},
          h('input', { type: 'radio', name: 'step', value: key, checked: key === mode, onchange: () => choose(key) }),
          h('span', {}, title, h('small', {}, info)))),
        words, h('p', {}, 'Move the mouse over the page or press a key there to take it back.'),
        offer)
      note.textContent = 'No clicks, typing or sends on the site. Only you see the result unless you share it.'
    } catch (e) { if (mine === generation) show(e) }
  }
  async function lend(mode, input, mine) {
    const words = input.value.trim()
    if (mode !== 'form' && !words) return input.focus()
    box.replaceChildren(h('b', {}, steps.find(s => s[0] === mode)[1]),
      mode !== 'form' ? h('p', {}, 'Line containing “', exact(words), '”') : '',
      h('p', {}, 'Move your mouse or press a key on the page to stop.'), button('Take back', stop))
    note.textContent = 'Checking this tab…'
    try {
      await allowed()
      const now = await looked()
      if (now?.id !== tab.id || now.url !== tab.url || now.pendingUrl) throw Error('The tab changed. Choose again.')
      if (mine !== generation) return
      timer = setTimeout(() => show(Error('The tab did not answer.')), mode === 'wait' ? 301_000 : 5000)
      port.postMessage({ mode, words, href: tab.url })
    } catch (e) { if (mine === generation) show(Error('The document changed or Chrome blocked access.')) }
  }

  function result(text, mine) {
    note.textContent = 'The tab is yours. This result stays here unless you send it.'
    const question = h('textarea', { rows: 2, placeholder: 'Ask about this result', 'aria-label': 'Question for a read-only task' })
    const card = h('div')
    const key = crypto.randomUUID()
    question.oninput = () => card.replaceChildren()
    const preview = async () => {
      const prompt = question.value.trim()
      if (!prompt) return question.focus()
      try {
        await allowed()
        const plan = ready().find(e => ['claude','codex'].includes(tool(e.id)))
        if (!plan) throw Error('Connect Claude Code or Codex to ask about the result.')
        const data = { attachments: [{ name: 'One step on ' + site, text }] }
        const view = await call('engine.preview', { text: prompt, engine: plan.id, data }, { pages })
        if (mine !== generation || question.value.trim() !== prompt) return
        const send = button('Start read-only task', async () => {
          send.disabled = true
          try {
            await allowed()
            if (mine !== generation || question.value.trim() !== prompt) return
            const task = await call('task.new', { key, access: 'read', engine: view.engine, model: view.model, text: prompt, data: view.data }, { pages })
            if (mine === generation) page.go(task)
          } catch (e) { note.textContent = line(e.message) }
        }, true)
        card.replaceChildren(h('b', {}, 'To ' + view.destination), h('pre', {}, exact(view.input)), send)
        note.textContent = 'Uses your signed-in plan. The usual task instructions and memory also apply.'
      } catch (e) { note.textContent = line(e.message) }
    }
    box.replaceChildren(h('b', {}, 'From this tab'), h('pre', { dir: 'auto' }, exact(text)),
      question, h('div', { className: 'acts' }, button('Review with a task', preview), button('Discard', stop)), card)
  }
  prepare()
  return { end() { cancel = null; stop() } }
}
