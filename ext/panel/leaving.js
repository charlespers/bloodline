// What leaves this computer when he sends the message he is writing: to whom, how it is paid, and every word of it.
import { call } from '../link.js'
import { page } from './commands.js'
import { along, detach, prepare, submit } from './composer.js'
import { exact, h, keyed, line as plain } from './dom.js'
import { act, begin, count, part, say, still, words } from './know.js'
import { S } from './state.js'

const MAY = { read: 'It may read only the addresses in your message.', guard: 'It may read pages. It asks you before each new address, and before it sends anything.', full: 'It has full access: it reads any page and uses your saved sign-ins without asking. Sending still asks you.' }
const label = a => ({ tab: a.title || a.url, group: `Tab group ${a.title}, ${count(a.tabs?.length || 0, 'tab')}`, project: `Project ${a.title}`, task: `Task: ${a.title}` })[a.kind] || a.title

export function open(root, id, me) {
  let made = null
  let look = null
  let pack = null
  let wrong = ''
  async function load() {
    wrong = ''
    try {
      made = await prepare()
      if (!made) return
      const [op, arg] = made.ask
      const text = arg.text
      ;[look, pack] = await Promise.all([
        call('engine.preview', { ...(op === 'task.send' ? { id: arg.id } : { engine: arg.engine, model: arg.model }), text, data: arg.data }, { pages: made.pages }),
        call('memory.pack', op === 'task.send' ? { task: arg.id } : { query: text, ...(arg.project && { project: arg.project }) }),
      ])
    } catch (e) {
      if (e.code === 'off') throw e
      look = null
      wrong = e.message
    }
  }
  const back = () => (made?.to && !made.to.startsWith('new') ? page.go({ id: made.to }) : page.home())
  const sum = h('p', { className: 'sum' })
  const note = h('p', { className: 'dim' })
  const bad = h('div')
  const text = h('div')
  const goes = h('div')
  const memory = h('div')
  const whole = h('div')
  const send = act('Send this', async () => {
    const [op, arg] = made.ask
    // The very thing he looked at. The daemon refuses it if anything in it has changed.
    const ask = [op, { ...arg, data: look.data, ...(op === 'task.new' && { engine: look.engine, ...(look.model && { model: look.model }) }) }]
    const to = await submit(false, { ...made, ask })
    if (to) page.go({ id: to })
  }, { kind: 'btn go' })
  const parts = [
    part('Your message', null, text),
    part('Goes along', null, goes),
    part('From memory and the project', null, memory),
    part('Word for word', null, whole),
    h('p', { className: 'dim' }, 'Bloodline adds its own fixed rules for agents. What the agent reads while it works also goes to the plan.'),
  ]
  const item = still(a => JSON.stringify(a), a => h('div', {}, h('p', { className: 'text', dir: 'auto' }, exact(plain(label(a)))), h('p', { className: 'from' }, h('span', { dir: 'auto' }, exact(a.url || ''), a.selection ? ` with the ${count(a.selection.length, 'letter')} you selected` : ''), act('Remove', async () => {
    detach(a)
    await me.load()
  }))))
  const fold = (title, all) => h('details', {}, h('summary', {}, title), h('pre', { tabIndex: 0 }, exact(all)))
  let drawn = null

  function draw(box) {
    if (!sum.isConnected) box.append(sum, note, bad, h('div', { className: 'acts' }, send, act('Back to the message', back, { kind: 'btn' })), ...parts)
    const ready = !!(made && look)
    send.hidden = !ready
    for (const p of parts) p.hidden = !ready
    keyed(goes, along(), a => `${a.kind} ${a.id ?? a.tab ?? a.title}`, item)
    if (!ready) {
      say(sum, made ? 'This can’t be sent yet.' : 'There is no message yet.')
      say(note, made ? wrong : wrong || 'Write one first. Then you see here what goes out with it, and to whom.')
      parts[1].hidden = !along().length
      return
    }
    if (drawn === look) return
    drawn = look
    const local = look.billing === 'Local'
    const plan = S.engines?.find(e => e.id === look.engine)?.name || look.engine
    say(sum, local ? 'Nothing leaves this computer.' : `This goes to ${look.destination} when you send it.`)
    const access = made.ask[1].access || S.tasks.get(made.to)?.access || 'guard'
    say(note, `${local ? `It is answered here, by ${plan}` : `Through ${plan}, on the plan you are signed in to`}${look.model ? `, with ${look.model}` : ''}. Nothing has gone out yet. ${MAY[access]}`)
    bad.replaceChildren(...look.notes.map(n => h('p', { className: 'bad' }, n)))
    text.replaceChildren(...[words(made.ask[1].text)].flat())
    parts[1].hidden = !along().length
    const n = pack.facts.length
    memory.replaceChildren(pack.pack ? fold(`${n ? count(n, 'fact') : 'The project’s files'}, up to ${pack.tokens.toLocaleString()} tokens`, pack.pack) : h('p', { className: 'dim' }, 'Nothing.'))
    whole.replaceChildren(fold(`Your message with all that goes along, ${count(look.input.length, 'letter')}`, look.input))
  }
  begin(root, me, { hears: m => m.scope === 'engines', load, draw })
  return { back: () => (back(), true) }
}
