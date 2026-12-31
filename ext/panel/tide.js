import { call } from '../link.js'
import { tip } from './composer.js'
import { ago, h, keyed, line } from './dom.js'
import { act, begin, count, part, say, still, words } from './know.js'
import { S } from './state.js'

export async function bring(tide) {
  const result = await chrome.runtime.sendMessage({ tide })
  if (result.error) throw new Error(result.error)
  return result.count
}

export function open(root, id, me) {
  let config, hits, timer, query, until, next
  const on = h('input', { type: 'checkbox', onchange: save })
  const once = h('input', { type: 'checkbox', onchange: save })
  const hours = h('select', { 'aria-label': 'How long you haven’t looked at them', onchange: save },
    [1, 3, 6, 12, 24, 48, 72, 168, 720].map(n => h('option', { value: n }, n < 24 ? count(n, 'hour') : count(n / 24, 'day'))))
  const note = h('p', { className: 'dim' })
  const check = act('Check now', async () => {
    const n = await bring('check')
    tip(n ? 'Put away ' + count(n, 'tab') + '.' : 'No tabs were put away.')
  })
  async function save() {
    await chrome.storage.local.set({ tide: { away: on.checked, hours: +hours.value, once: once.checked } })
    me.load()
  }
  const search = h('input', { type: 'search', className: 'own', placeholder: 'Search what was on them', 'aria-label': 'Search the tabs put away',
    oninput: () => {
      until = undefined
      clearTimeout(timer)
      timer = setTimeout(me.load, 100)
    },
    onkeydown: e => {
      if (e.key === 'ArrowDown') rows.querySelector('button')?.focus()
      if (e.key === 'Enter' && !e.isComposing && query === search.value.trim()) rows.querySelector('button')?.click()
    },
  })
  const rows = h('div')
  const move = async time => {
    until = time
    await me.load()
    search.focus()
    root.scrollTop = 0
  }
  const older = act('Older tabs', () => move(next))
  const newest = act('Newest tabs', () => move())
  const stay = h('p', { className: 'dim' }, 'They stay here after you bring them back. Remove them in History and forgetting.')
  const empty = h('p', { className: 'dim', role: 'status' })
  const entry = still(x => x.id, x => {
    const text = h('div')
    const read = act('Saved text', async () => {
      if (text.childElementCount) text.replaceChildren()
      else text.append(...[words((await call('tide.get', { id: x.id })).text)].flat())
      say(read, text.childElementCount ? 'Hide text' : 'Saved text')
    })
    return h('div', { 'data-shelf': x.id },
      h('p', { className: 'name', dir: 'auto' }, line(x.title) || x.site),
      h('p', { className: 'from' }, h('span', { dir: 'ltr' }, x.url), h('time', { title: new Date(x.ts * 1000).toLocaleString() }, ago(x.ts))),
      h('div', { className: 'acts' }, act('Bring back', () => bring(x.id), { kind: 'btn' }), read), text)
  })

  async function load() {
    const q = search.value.trim()
    const [{ tide }, results] = await Promise.all([
      chrome.storage.local.get('tide'),
      call('memory.search', { only: 'shelf', query: q, prefix: true, limit: q ? 200 : 51, until }),
    ])
    config = { hours: 12, ...tide }
    if (hits && q !== search.value.trim()) return
    next = q ? null : results.hits[50]?.ts
    hits = next ? results.hits.slice(0, 50) : results.hits
    query = q
  }
  function draw(box) {
    if (!note.isConnected) box.append(
      h('label', {}, on, 'Put away tabs left alone for ', hours), h('div', { className: 'acts' }, check), note,
      h('label', { className: 'apart' }, once, 'When you open a page twice, go to the tab that has it'),
      part('What was put away', newest, h('div', { className: 'line' }, search), empty, rows, older, stay))
    on.checked = !!config.away
    hours.value = config.hours
    once.checked = !!config.once
    check.hidden = !config.away || S.away
    say(note, S.away ? 'You keep your pages to yourself, so nothing is put away.' : 'Their text and your place are kept here first. Tabs you wrote in, pinned or grouped stay open, and those that play something.')
    say(empty, hits.length ? hits.length === 200 ? 'Showing 200. Search to narrow the list.' : '' : query ? 'None of them has these words.' : 'Nothing yet.')
    search.parentNode.hidden = !query && !hits.length
    stay.hidden = !hits.length
    newest.hidden = !until
    older.hidden = !next
    keyed(rows, hits, x => x.id, entry)
  }
  begin(root, me, { scopes: ['tide', 'history'], load, draw, over: () => clearTimeout(timer) })
  return { field: () => search }
}
