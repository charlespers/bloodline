// All that he marked: by page, to search, to go back to the words, and with his notes. Below: the folder with the same as files, and
// which projects' agents may read them.
import { call } from '../link.js'
import { cursor, exact, ago, h, keyed, line as plain } from './dom.js'
import { act, begin, count, line, part, say, still, told, words, write } from './know.js'
import { tip } from './composer.js'
import { margin as onPage } from '../page/tools.js'
import { S } from './state.js'
import { visit } from './tabs.js'

const past = at => (ago(at) === 'now' ? 'just now' : /\d (min|h|d)$/.test(ago(at)) ? `${ago(at)} ago` : ago(at))
const synced = () => chrome.runtime.sendMessage({ margin: 'sync' }).catch(() => {})

export function open(root, id, me) {
  let got = { pages: [], projects: [], total: 0, found: 0 }
  let asked = '' // the words this is the answer to
  let wide = 1 // how many parts of the list he wants
  let vault = null

  async function load() {
    const query = seek.value.trim()
    const all = await call('margin.list', { query })
    for (let i = 1; i < wide && all.next; i++) {
      const more = await call('margin.list', { query, offset: all.next })
      all.pages.push(...more.pages)
      all.next = more.next
    }
    vault ??= (await call('memory.vault.list').catch(() => [])).find(v => v.kind === 'obsidian') || {}
    if (query !== seek.value.trim()) return
    got = all
    asked = query
  }
  let typed = 0
  const seek = h('input', { className: 'own', type: 'search', placeholder: 'Search what you marked', 'aria-label': 'Search what you marked', dir: 'auto', oninput: () => {
    clearTimeout(typed)
    wide = 1
    typed = setTimeout(me.load, 120)
  }, onkeydown: e => {
    if (e.key === 'ArrowDown') e.preventDefault(), list.querySelector('.it')?.focus()
  } })
  const sum = h('p', { className: 'sum' })
  const keys = h('p', { className: 'dim' })
  const read = h('div', { className: 'acts' }, act('Reading view of this page', () => onPage('read'), { kind: 'btn' }))
  const list = h('div')
  const more = act('Show older', () => (wide++, me.load()), { kind: 'btn' })
  const where = h('div')
  const who = h('div')
  const kept = part('As files', null, where)
  const readers = part('Who else may read them', null, who)

  const drop = (p, m) => async () => {
    const { in_file } = await call('margin.drop', { id: m.id })
    synced()
    tip(in_file && got.folder ? 'Taken away. The file keeps what you wrote there.' : 'Taken away.', 'Undo', async () => {
      const { state, ...mark } = m
      await call('margin.put', { ...mark, url: p.url, title: p.title }).catch(e => tip(e.message))
      synced()
    })
    await me.load()
  }
  const STATE = { changed: 'The page says it differently now.', gone: 'No longer on the page.' }
  const mark = p => still(m => JSON.stringify([m.quote, m.note, m.state, past(m.made)]), m => {
    const note = h('div', { className: 'mine' }, m.note ? words(m.note) : null)
    const edit = () => write(note, { value: m.note, label: 'Your note', keep: async text => {
      const now = await call('margin.set', { id: m.id, note: text, was: m.note })
      Object.assign(m, { note: now.note })
      synced()
      if (now.why) tip(now.why)
    } })
    note.addEventListener('click', e => e.target.closest('button') || getSelection().toString() || edit())
    const go = () => visit(p.url, { mark: m })
    return h('div', { className: 'mark-row', 'data-mark': m.id, onkeydown: e => e.key === 'Enter' && e.target === e.currentTarget && go() },
      h('button', { type: 'button', className: 'quoted', title: 'Go to these words', dir: 'auto', onclick: go }, exact(m.quote.length > 600 ? m.quote.slice(0, 600) + '…' : m.quote)), note,
      STATE[m.state] ? h('p', { className: 'state' }, STATE[m.state]) : null,
      h('p', { className: 'from' }, h('span', {}, past(m.made)), act(m.note ? 'Edit note' : 'Add note', edit), act('Take away', drop(p, m))))
  })
  const page = (p, old) => {
    const node = old || h('section', { className: 'page' }, h('h2', {}, h('button', { type: 'button', onclick: () => visit(node._p.url) }), h('span')), h('div'))
    node._p = p
    const [title, at] = node.firstChild.children
    say(title, plain(p.title) || p.url)
    title.title = p.url
    say(at, URL.parse(p.url)?.host.replace(/^www\./, '') || '')
    keyed(node.lastChild, p.marks, m => m.id, (m, had) => mark(p)(m, had))
    return node
  }

  const use = async path => {
    const { files, path: at } = await call('margin.folder', { path })
    tip(files ? `${count(files, 'page')} written to ${at}.` : `New marks go to ${at}.`)
    await me.load()
  }
  function folder() {
    if (!got.folder) return told(where, 'none ' + vault?.path, h('p', { className: 'dim' }, 'One Markdown file for each page, in a folder you name. It may be in your Obsidian vault. What you change in a file stays, and a note you change there is changed here too.'),
      line('~/Notes/Marks', 'Use this folder', use, { 'aria-label': 'Folder for the files', value: vault?.path ? `${vault.path}/Marks` : '' }))
    told(where, JSON.stringify([got.folder, got.why]), h('p', { className: 'text', dir: 'auto' }, exact(got.folder)), got.why ? h('p', { className: 'bad' }, got.why) : null,
      h('p', { className: 'from' }, h('span', {}, got.why ? '' : 'One file for each page.'), act('Stop writing files', async () => {
        const was = got.folder
        await call('margin.folder', { path: '' })
        await me.load()
        tip('Stopped. The files stay as they are.', 'Undo', () => use(was).catch(e => tip(e.message)))
      })))
  }
  function agents() {
    const all = [...S.projects.values()].filter(p => !p.archived).sort((a, b) => a.name.localeCompare(b.name))
    told(who, JSON.stringify([all.map(p => [p.id, p.name]), got.projects]), h('p', { className: 'dim' }, all.length ? 'Agents see your marks only in the projects you choose here. What looks like a password stays out.' : 'Nobody. Agents see your marks only in a project you choose, and you have no project yet.'),
      h('div', { className: 'may' }, all.map(p => h('label', {}, h('input', { type: 'checkbox', checked: got.projects.includes(p.id), onchange: async e => {
        const on = e.target.checked
        try {
          await call('margin.allow', { project: p.id, allowed: on })
          got.projects = on ? [...got.projects, p.id] : got.projects.filter(x => x !== p.id)
          tip(on ? `Agents in ${plain(p.name)} may read your marks from the next message on.` : `Agents in ${plain(p.name)} get none of your marks any more.`)
        } catch (err) {
          e.target.checked = !on
          tip(err.message)
        }
      } }), plain(p.name)))))
  }

  function draw(box) {
    if (!sum.isConnected) {
      box.classList.add('marks')
      box.append(sum, keys, read, h('div', { className: 'line' }, seek), list, more, kept, readers)
    }
    say(sum, asked ? (got.found ? `${count(got.found, 'mark')} with these words.` : 'No mark has these words.') : got.total ? `${count(got.total, 'mark')} on ${got.next ? 'many pages' : count(got.pages.length, 'page')}.` : 'Nothing is marked yet.')
    say(keys, got.total ? 'On any page: Alt+Shift+M marks the sentence under the mouse, or what you selected. Alt+Shift+N adds a note, Alt+Shift+R opens the reading view.' : 'Point at a sentence on any page and press Alt+Shift+M. With Alt+Shift+N you write a note to it. Alt+Shift+R shows the page as plain text to read, where M and N are enough.')
    seek.parentNode.hidden = !got.total
    keyed(list, got.pages, p => p.url, page)
    more.hidden = !got.next
    folder()
    agents()
  }
  begin(root, me, { scopes: ['margin'], load, draw })
  return {
    field: () => (got.total ? seek : null),
    key(e) {
      const rows = [...list.querySelectorAll('.it')]
      const at = rows.indexOf(document.activeElement)
      if (at < 0 || !/^Arrow(Up|Down)$/.test(e.key)) return false
      ;(rows[at + (e.key === 'ArrowDown' ? 1 : -1)] || (at ? rows[at] : seek)).focus()
      return true
    },
    back: () => seek.value && ((seek.value = ''), me.load(), seek.focus(), cursor(), true),
  }
}
