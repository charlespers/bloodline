// His tables, and a place to start one. The table itself needs room, so it opens as a page of its own.
import { call } from '../link.js'
import { tip } from './composer.js'
import { $, h, keyed, line } from './dom.js'
import * as drafts from './drafts.js'
import { act, begin } from './know.js'
import { row } from './list.js'
import { like } from './sheet-data.js'

const PLACE = 'sheet:new'
const show = id => chrome.runtime.sendMessage({ page: `sheet.html?id=${encodeURIComponent(id)}` })
export function open(root, id, me) {
  let all = []
  // What he had begun to write as a message goes along, once.
  const written = $('box').value
  const moved = id === 'new' && like(written)
  const what = h('textarea', { className: 'own', rows: 3, value: (moved && written) || drafts.now(PLACE).text || '', placeholder: 'The ten best standing desks under 800 with weight limit and warranty', 'aria-label': 'What should be in it?', dir: 'auto', oninput: () => drafts.write(PLACE, what.value) })
  const list = h('textarea', { className: 'own', rows: 3, placeholder: 'One name or address per line', 'aria-label': 'A list you have already', dir: 'auto' })
  const lines = () => list.value.split('\n').filter(l => l.trim())
  const start = async () => {
    if (!what.value.trim()) return what.focus(), tip(lines().length ? 'Say what you want to know about them.' : 'Say what should be in it.')
    const made = await call('sheet.new', { text: what.value.trim(), rows: lines() }, { again: true })
    if (moved && $('box').value === written) ($('box').value = ''), $('box').dispatchEvent(new Event('input'))
    drafts.write(PLACE, '')
    what.value = list.value = ''
    await show(made.id)
  }
  what.onkeydown = e => {
    if (e.key !== 'Enter' || e.shiftKey || e.isComposing) return
    e.preventDefault()
    go.click()
  }
  const go = act('Fill it', start, { kind: 'btn go' })
  const rows = h('div')
  const had = h('section', {}, h('h2', {}, 'Your tables'), rows)
  const main = h('div', {}, h('p', { className: 'sum' }, 'A table that fills itself'), h('p', { className: 'dim' }, 'It searches the web, reads the pages and shows for each cell the sentence it is from.'),
    what, h('p', { className: 'dim', style: 'margin-top: 10px' }, 'You have a list already? Paste it here, and say above what you want to know.'), list, h('div', { className: 'acts' }, go), had)
  begin(root, me, {
    scopes: ['sheets'],
    load: async () => (all = await call('sheet.list')),
    draw: box => {
      if (!main.isConnected) box.replaceChildren(main), what.focus()
      had.hidden = !all.length
      keyed(rows, all, t => t.id, (t, was) => {
        const sign = JSON.stringify(t)
        if (was?._sign === sign) return was
        const small = t.state === 'working' ? 'Filling' : line(t.line)
        const node = h('div', { 'data-sheet': t.id }, row({ 'aria-label': `${line(t.title)}. ${small}`, title: line(t.title), right: `${t.rows} rows`, small, onclick: () => show(t.id) }))
        node._sign = sign
        return node
      })
    },
  })
  return { field: () => what }
}
