// Secrets stay out of drafts, task input and page tools.
import { call, onChange, ownBrowser } from '../link.js'
import { turn } from '../pages.js'
import { h } from './dom.js'
import { act } from './know.js'
import { tip } from './composer.js'

const managers = {
  bw: ['Bitwarden', 'Item ID'],
  op: ['1Password', 'Item ID'],
  'pass-cli': ['Proton Pass', 'pass://vault ID/item ID'],
  'keepassxc-cli': ['KeePassXC', 'Group/entry', 'Unlock the database through Secret Service.'],
  pass: ['pass', 'Entry path', 'Include login: and url: below the password.'],
  gopass: ['gopass', 'Entry path', 'Include login: and url: below the password.'],
  browser: ['Bloodline browser', '', 'Choose the saved password yourself, or use a passkey. This disconnects pages until you reconnect them.'],
}

onChange(({ scope, now }) => {
  if (scope === 'logins' && now?.keys) tip(now.saved ? 'Signed in. Agents can use this account.' : now.error)
})

export function keys(field, address, name, asked) {
  const where = field('Sign-in page, such as shop.example/login')
  const user = field('Exact user name or email')
  const item = field('Item ID')
  const database = field('Full path to the .kdbx file')
  const help = h('p', { className: 'dim' })
  const manager = h('select', { className: 'own', 'aria-label': 'Password manager', onchange: update },
    Object.entries(managers).map(([value, [title]]) => h('option', { value }, title)))
  function update() {
    const [, label, note] = managers[manager.value]
    go.textContent = label ? 'Review sign-in' : 'Open sign-in tab'
    database.hidden = manager.value !== 'keepassxc-cli'
    item.hidden = !label
    item.value = database.value = ''
    item.placeholder = item.ariaLabel = label
    help.textContent = label ? 'Unlock the command line tool. The entry must name this site. ' + (note || '') : note
  }
  async function review() {
    const u = address(where.value)
    const account = user.value.trim()
    const source = manager.value
    if (!account || (!item.hidden && !item.value.trim())) throw Error('Give the user name and entry. Never type a password here.')
    const args = { url: u.href, account, manager: source, item: item.value.trim(), database: database.value.trim() }
    if (source === 'browser' && !ownBrowser) throw Error('Open the panel in the Bloodline browser. Start it with bloodline browser.')
    if (!(await call('login.status')).enrolled) await call('login.protect')
    let [base, n] = await name(u)
    if (source === 'browser') await turn(true, call)
    let q
    for (;;) {
      try {
        q = await call('login.keys', { ...args, name: n === 1 ? base : base + '-' + n })
        break
      } catch (e) {
        if (!/was removed/.test(e.message) || ++n > 50) throw e
      }
    }
    if (source === 'browser') await chrome.tabs.create({ url: u.href, active: false })
    asked(q)
  }
  const problem = h('p', { className: 'bad', role: 'status', hidden: true })
  const go = act('Review sign-in', () => review().catch(e => {
    problem.textContent = e.message
    problem.hidden = false
    problem.scrollIntoView({ block: 'nearest' })
  }), { kind: 'btn' })
  update()
  return h('details', { oninput: () => (problem.hidden = true), ontoggle: e => e.target.open && e.target.scrollIntoView({ block: 'center' }) },
    h('summary', {}, 'Use a password manager'),
    h('p', { className: 'dim' }, 'Save a sign-in for agents. Never enter a password here. To save one directly, use bloodline password add ADDRESS USER in a terminal.'),
    where, user, h('div', { className: 'where' }, manager), help, database, item, h('div', { className: 'acts' }, go), problem)
}
