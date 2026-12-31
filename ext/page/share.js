// Hands the page he looks at to an agent that already runs. He sees what goes, how much it is and to whom, and nothing goes before he says so.
import { call } from '../link.js'
import { pdf } from '../pdf.js'
import { number, reading, WORDS } from '../pages.js'
import { put, read } from '../panel/blobs.js'
import { show } from '../panel/agent.js'
import { exact, h, line } from '../panel/dom.js'
import { APPS, S, listen } from '../panel/state.js'
import { selection, text as textOf } from '../panel/tabs.js'
import { agents, button, current, dialog, states } from './tools.js'

let update
listen(() => update?.())

const bytes = s => new TextEncoder().encode(s).length
const size = n => (n < 1000 ? `${n} bytes` : n < 1_000_000 ? `${(n / 1000).toFixed(n < 10_000 ? 1 : 0)} KB` : `${(n / 1_000_000).toFixed(1)} MB`)

// What fits beside his words in a terminal's hook, counted as the daemon writes it. The rest of a long page is a file.
export function excerpt(data) {
  const weigh = s => bytes(JSON.stringify(s).replace(/[<>]/g, 'xxxxxx'))
  if (weigh(data) <= 6000) return data
  let lo = 0, hi = Math.min(6000, data.length)
  while (hi > lo + 1) {
    const mid = Math.floor((hi + lo) / 2)
    if (weigh(data.slice(0, mid)) < 5950) lo = mid
    else hi = mid
  }
  return data.slice(0, lo).toWellFormed() + '\n… Shortened for the agent.'
}

export async function deliver(box, note, agent, text, data, pages, picture) {
  if (pages !== await number()) throw Error(WORDS)
  const { id, folder } = agent
  const start = excerpt(data)
  const [image, whole] = await Promise.all([
    picture && put('image/jpeg', 'page.jpg', picture, pages),
    start !== data && put('text/plain', 'page', data, pages),
  ])
  if (!box.open || pages !== await number()) throw Error(WORDS)
  const { receipt } = await call('thread.page', { id, folder, text, data: start, ...(image && { picture: image }), ...(whole && { whole }), pages }, { pages })
  if (!box.open) return
  const back = button('Take it back', async () => {
    try { await call('thread.page', { id, cancel: receipt }) }
    catch (e) { note.textContent = e.message }
  })
  const there = button('Show its terminal', () => show(id))
  back.hidden = there.hidden = true
  note.after(h('div', { className: 'acts' }, there, back))
  let previous
  const draw = () => {
    const row = S.threads.get(id)?.delivery
    const status = !S.on ? 'offline' : row?.receipt === receipt ? row.status : 'unknown'
    if (previous === status) return
    previous = status
    back.hidden = !/^(queued|waits)$/.test(status)
    there.hidden = status !== 'waits'
    note.classList.toggle('bad', /^(waits|expired|cancelled|unknown|offline)$/.test(status))
    note.textContent = states[status] || 'Bloodline isn’t connected. Look at the agent.'
  }
  update = draw
  box.addEventListener('close', () => { if (update === draw) update = null })
  draw()
}

const name = t => [t.source === 't3' ? APPS.t3 : { claude: 'Claude Code', codex: 'Codex' }[t.source], line(t.folder).split('/').pop(), t.title !== t.id && line(t.title).slice(0, 60)].filter(Boolean).join(', ')

export async function share(tabId, preferred) {
  const box = dialog('Send page to agent')
  if (tabId) box.addEventListener('close', () => window.close())
  const close = button('Close', () => box.close())
  const note = h('p', { className: 'now', role: 'status' }, 'Reading the page')
  box.append(note, h('div', { className: 'acts' }, close))
  try {
    const tab = await current()
    if (tabId && tabId !== tab.id) throw Error('The active tab changed. Try again.')
    const u = new URL(tab.url)
    const { got: [selected, seen, { all, rank }], pages } = await reading(() => Promise.all([selection(tab), textOf(tab), agents(u)]))
    const text = seen?.pdf ? await pdf(tab, pages).then(p => read(p.text), () => null) : seen
    const choices = all.filter(t => ['t3', 'claude', 'codex'].includes(t.source))
    if (!choices.length) throw Error('No agent runs that bloodline knows of. Set up, “Agents in a terminal” shows how it hears of them.')
    if (!box.open) return
    const to = h('select', { 'aria-label': 'Agent' }, choices.map(t => h('option', { value: t.id }, name(t) + (rank(t) ? ' (runs this page)' : ''))))
    if (preferred && choices.some(t => t.id === preferred)) to.value = preferred
    const target = () => choices.find(t => t.id === to.value)
    const folder = h('p', { className: 'dim', dir: 'auto' })
    const changed = () => {
      const t = target()
      folder.textContent = [line(t.folder).replace(/^\/home\/[^/]+/, '~'), t.source === 't3' ? 'It starts at once' : t.state === 'working' ? 'It is at work and gets this in between' : 'It is idle and starts at once'].join('. ') + '.'
    }
    to.onchange = changed
    changed()

    // ---- what goes along: what he marked, or all he sees, or only where it is
    const address = u.origin + u.pathname
    const page = text?.trim()
    const ways = [selected && ['selection', selected], page && ['page', page], ['address', '']].filter(Boolean)
    let way = 0
    const data = () => [address, line(tab.title), ways[way][1]].filter(Boolean).join('\n')
    const goes = h('span')
    const words = h('pre', { className: 'words', tabIndex: 0 })
    const other = h('button', { type: 'button', onclick: () => (way = (way + 1) % ways.length, draw()) })
    const say = { selection: 'What you selected', page: 'All text of the page', address: 'Only the address' }
    function draw() {
      const all = data()
      goes.textContent = `${say[ways[way][0]]}, ${size(bytes(all))}.${excerpt(all) !== all ? ' It gets the start with your words, and all of it as a file.' : ''}${!page && ways[way][0] === 'address' ? ' The page gave no text, so the agent has to open it itself. Behind a sign-in it can’t.' : ''}`
      goes.className = page ? '' : 'bad'
      other.hidden = ways.length < 2
      other.textContent = say[ways[(way + 1) % ways.length][0]]
      words.replaceChildren(...exact(all))
      words.scrollTop = 0
    }
    draw()

    const field = h('textarea', { rows: 2, placeholder: 'What should it do?', 'aria-label': 'What to tell it', dir: 'auto' })
    let shot, image, capturing = false
    const preview = h('div')
    const clear = () => {
      if (image) URL.revokeObjectURL(image)
      shot = image = null
      preview.replaceChildren()
      picture.textContent = 'Add picture'
    }
    box.addEventListener('close', clear)
    const picture = button('Add picture', async () => {
      if (shot) return clear()
      capturing = picture.disabled = send.disabled = true
      try {
        const check = async () => {
          const now = await current()
          if (now.id !== tab.id || now.url !== tab.url || now.windowId !== tab.windowId || pages !== await number()) throw Error('The page changed. Choose it again.')
        }
        await check()
        const raw = await chrome.tabs.captureVisibleTab(tab.windowId, { format: 'jpeg', quality: 85 })
        await check()
        if (!box.open) return
        shot = Uint8Array.fromBase64(raw.split(',')[1])
        image = URL.createObjectURL(new Blob([shot], { type: 'image/jpeg' }))
        preview.append(h('img', { src: image, alt: 'Picture to send' }), h('p', { className: 'dim' }, 'The agent gets it as a file, for up to a day.'))
        picture.textContent = 'Remove picture'
      } catch (e) { note.textContent = e.message }
      finally { capturing = picture.disabled = send.disabled = false }
    })
    const send = button('Send', async () => {
      if (capturing || send.disabled) return
      if (!field.value.trim()) return field.focus()
      if (bytes(field.value) > 1200) {
        note.textContent = 'That is too long to go with a page. Write it shorter.'
        return field.focus()
      }
      const parts = [field, to, picture, send, other]
      for (const x of parts) x.disabled = true
      note.className = 'now'
      note.textContent = 'Sending'
      try {
        await deliver(box, note, target(), field.value.trim(), data(), pages, shot)
        send.hidden = picture.hidden = other.hidden = true
      } catch (e) {
        // What he wrote stays, and he can try again.
        for (const x of parts) x.disabled = false
        note.className = 'now bad'
        note.textContent = e.message
      }
    })
    send.classList.add('go')
    send.append(' ', h('kbd', { 'aria-hidden': 'true' }, 'Enter'))
    field.onkeydown = e => {
      if (e.key === 'Enter' && !e.shiftKey && !e.isComposing && !e.repeat) { e.preventDefault(); send.click() }
    }
    note.textContent = ''
    box.classList.add('hand')
    box.replaceChildren(h('h3', {}, 'Send this page to'), to, folder, field,
      h('p', { className: 'goes' }, goes, other),
      h('div', { className: 'found' }, words, preview),
      note, h('div', { className: 'acts' }, send, picture, close))
    field.focus()
  } catch (e) {
    note.className = 'now bad'
    note.textContent = e.message
  }
}
