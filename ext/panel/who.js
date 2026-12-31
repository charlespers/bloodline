import { call } from '../link.js'
import { h, line } from './dom.js'
import { act } from './know.js'

const field = (label, type = 'text', value = '') => h('input', { className: 'own', placeholder: label, 'aria-label': label, type, value, autocomplete: 'off' })

export function identify(l) {
  const url = field('Account page', 'url', l.site + '/')
  const account = field('Name or address shown there')
  const note = h('p', { className: 'dim', role: 'status' }, 'Give a page that shows who is signed in. If the site shows no label, enter the line to check.')
  const read = act('Read name', async () => {
    note.textContent = 'Reading the account page…'
    try {
      await call('login.identify', { name: l.name, url: url.value.trim(), account: account.value.trim() || undefined })
    } catch (e) { note.textContent = e.message }
  }, { kind: 'btn' })
  return h('details', {}, h('summary', {}, 'Name not found · Read name'), note, h('div', { className: 'where' }, url, account, read))
}

export function remembered(l) {
  return h('div', {}, l.remembered.map(r => h('p', { className: 'dim', dir: 'auto' }, line(r.for) + ' · ' + r.site)),
    act('Ask again next time', () => call('login.reset', { name: l.name })))
}
