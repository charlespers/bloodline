// The accounts he lets agents use: what each is used by, adding one, renewing, forgetting, and the lock on all of them.
import { call } from '../link.js'
import { keys } from './keys.js'
import { page } from './commands.js'
import { tip } from './composer.js'
import { ago, exact, h, keyed, line as plain } from './dom.js'
import { act, count, list, site, still, told } from './know.js'
import { visit } from './tabs.js'
import { choose } from './kin.js'
import { identify, remembered } from './who.js'
import { owner } from './where.js'

/** Without a key an agent that needs an account comes to a dead end, in the middle of its work. */
const todo = d => !d.status.enrolled && !bad(d)
const self = { title: 'Sign-ins', state, bad, todo, load, draw }
export default self

async function load() {
  const [all, status, limits] = await Promise.all([call('login.list'), call('login.status'), call('login.limits')])
  if (status.enrolled && !status.locked) {
    for (const p of await call('password.list')) all.push({ ...p, account: p.user, threads: [] })
  }
  return { all, status, limits }
}
const plainly = s => s.logins.plain + s.threads.plain
const ended = l => l.status === 'signed-out' || l.status === 'expired'
function state({ all, status }) {
  if (status.enrolled && status.locked) return 'Locked'
  if (!status.enrolled) return all.length ? 'Not encrypted' : 'Not protected yet'
  const n = all.filter(ended).length
  return n ? `${n} of ${all.length} ended` : all.length ? count(all.length, 'account') : 'None yet'
}
function bad({ all, status }) {
  return ((!status.enrolled || status.locked) && all.length > 0) || all.some(ended)
}
const STATUS = { expired: 'Its time has run out.', 'signed-out': 'The site has ended it.', locked: 'Locked.', unavailable: 'Its file can’t be read.' }
const id = l => l.user == null ? l.name : 'password:' + l.name
const host = l => URL.parse(l.site || '')?.host || ''

/** The question that keeps it is answered where all are. */
const asked = ({ id }) => page.deck(id)
function draw(box, d) {
  if (!box.firstChild) box.append(h('div'), h('div'), fromBrowser(), adding(), keys(field, address, name, asked), h('div'))
  const [lock, rows, picker, , , more] = box.children
  const { status: s, all, limits } = d
  encrypted = s.enrolled
  const old = plainly(s)
  told(lock, JSON.stringify([s, all.length]),
    !s.enrolled ? h('p', { className: 'from' }, h('span', {}, old ? `Not encrypted: ${count(old, 'file')} that any program of yours can read.` : 'Agents can use an account of yours once your keyring has a key for it.'), act(old ? 'Encrypt them' : 'Make the key', protect))
      : s.locked ? h('p', { className: 'from' }, h('span', { className: 'bad' }, 'Locked. No agent can use them, and those that need one wait.'), act('Unlock', () => call('login.unlock').then(() => tip('Unlocked, until you lock the screen.'))))
        : h('p', { className: 'from' }, h('span', {}, 'Encrypted by your keyring, and locked with your screen.'), act('Lock now', () => call('login.lock').then(() => tip('Locked. Browsers of agents were closed.')))),
    s.enrolled && old ? h('p', { className: 'from' }, h('span', {}, `${count(old, 'older file isn’t', 'older files aren’t')} encrypted yet.`), act('Encrypt them', protect)) : null)
  const current = document.activeElement.closest('[data-login]')
  if (current && rows.contains(current) && !all.some(l => id(l) === current.dataset.login)) box.parentElement.querySelector('summary').focus()
  keyed(rows, all, id, account)
  picker.sync(all)
  told(more, JSON.stringify([s.jobs, s.asks, limits]), h('details', {}, h('summary', {}, 'More'),
    h('p', { className: 'from' }, h('span', {}, limits.currency ? 'Your password or fingerprint is asked for before every yes that sends, and before one is forgotten.' : 'Your password or fingerprint can be asked for as well, before every yes that sends.'), act(limits.currency ? 'Don’t ask for it' : 'Ask for it', () => confirming(!limits.currency))),
    h('p', { className: 'dim' }, `Not encrypted: ${list([count(s.jobs.plain, 'result', 'results') + ' of agents’ jobs', count(s.asks.plain, 'picture') + ' from questions'])}, your chats and backups. Programs that run as you can reach an account while it is unlocked.`),
    order()))
}
const protect = async () => {
  const { moved } = await call('login.protect')
  tip(moved ? `Encrypted ${count(moved, 'file')}. They are locked with your screen from now on.` : 'Your keyring keeps them from now on.')
  await self.again()
}
async function confirming(on) {
  try {
    await call('login.limits.set', on ? { currency: 'USD', minor: 0, deletions: 0 } : {})
    tip(on ? 'It is asked for from now on.' : 'It is not asked for any more.')
  } catch (e) {
    if (!on) throw e
    // The part of the system that asks has to be put in place once, as root.
    await call('desk.mend', { name: 'system check' })
    tip('A terminal has asked for your password once. Then press this again.')
  }
}

let encrypted = true
const who = l => l.threads.map(t => owner(t).title)
const account = still(l => JSON.stringify([encrypted, l, who(l), ago(l.used || 0)]), l => {
  const by = who(l), password = l.user != null
  const acts = h('div', { className: 'acts' })
  const usual = [act('Sign in again', () => call('login.refresh', { name: l.name }).then(asked), { kind: ended(l) ? 'btn go' : 'btn' }), act('Forget', sure, { kind: 'btn' })]
  if (password) usual.shift()
  const box = h('div', { 'data-login': id(l) },
    h('p', { className: 'from' }, h('span', { className: 'name', dir: 'auto' }, exact(l.imported || password ? l.account || l.name : [l.name, l.account].filter(Boolean).join(', '))), h('span', {}, password ? 'Saved password' : l.used ? `used ${ago(l.used) === 'now' ? 'just now' : ago(l.used)}` : 'not used yet')),
    h('p', { className: ended(l) || (encrypted && l.status === 'unavailable') ? 'bad' : 'dim', dir: 'auto' }, [host(l), l.profile && (l.account ? l.name : plain(l.profile.split('/').slice(-2).join(' / '))), l.status === 'unavailable' && !encrypted ? 'Agents can use it once it is encrypted.' : STATUS[l.status]].filter(Boolean).join(' · ')),
    l.lastTask && h('p', { className: 'from' }, 'Last task', act(plain(l.lastTask.title) || 'Open task', () => page.go(l.lastTask))),
    by.length ? h('p', { className: 'dim', dir: 'auto' }, `Used by ${list(by.length > 4 ? [...by.slice(0, 3), `${by.length - 3} more`] : by)}.`) : null, acts)
  acts.append(...usual)
  if (l.remembered?.length) box.append(remembered(l))
  if (l.imported && !l.account) box.append(identify(l))
  function sure() {
    box._busy = true
    acts.replaceChildren(h('p', { className: 'text' }, password ? 'This removes the password for agents, not existing sessions.' : by.length ? `This stops ${list(by)}. A routine among them is turned off.` : 'No browser uses it now.', ` The saved sign-in is removed here. On ${host(l) || 'the site'} itself you stay signed in.`),
      act(`Forget ${l.imported && l.account || l.name}`, async () => {
        try {
          if (password) await call('password.forget', { name: l.name })
          else await call('login.forget', { name: l.name, confirm: l.name, revision: l.revision })
        }
        catch (e) { box._sign = null; throw e }
        finally { box._busy = false; await self.again() }
        tip(`Forgotten here. To end it everywhere, sign out of all devices on ${host(l) || 'the site'}.`, l.site && 'Open the site', () => visit(l.site))
      }, { kind: 'btn danger' }), act('Keep it', () => {
        box._busy = false
        acts.replaceChildren(...usual)
        usual.at(-1).focus()
      }, { kind: 'btn' }))
    acts.querySelector('.btn:last-child').focus()
  }
  return box
})

/** What he typed, as the address of a site one can sign in to. */
function address(text) {
  const u = site(text)
  if (!u || (u.protocol !== 'https:' && u.hostname !== '127.0.0.1')) throw new Error('Give the address of the site, such as shop.example.')
  return u
}
const field = (label, more = {}) => h('input', { className: 'own', 'aria-label': label, placeholder: label, dir: 'auto', autocomplete: 'off', spellcheck: false, ...more })
/** "www.shop.example" is "shop". Two accounts on a site are shop and shop-2. */
async function name(u) {
  const base = (u.hostname === '127.0.0.1' ? 'local' : u.hostname.replace(/^(www|app|accounts?|login)\./, '').split('.')[0]).slice(0, 40)
  const had = new Set((await call('login.list')).map(l => l.name))
  for (let n = 1; ; n++) if (!had.has(n > 1 ? `${base}-${n}` : base)) return [base, n]
}
/** The accounts he already has in his Chrome. Nothing is copied before he says which, and it takes no window and no password. */
function fromBrowser() {
  const MOST = 12
  const chosen = new Set()
  const box = h('div', { className: 'bring' })
  const find = field('Find a site')
  const rows = h('div', { role: 'group', 'aria-label': 'Sites you are signed in to' })
  const where = field('Account page', { type: 'url' })
  const read = h('label', { className: 'where' }, 'Read the name once from (optional)', where)
  let profile, status
  const go = act('', async () => {
    const from = profile, selected = [...chosen], url = where.value.trim()
    if (!(await call('login.status')).enrolled) await call('login.protect')
    const { saved, left } = await call('login.bring', { profile: from, sites: selected })
    if (from === profile) for (const { site } of saved) chosen.delete(site)
    show()
    await self.again()
    if (url && selected.length === 1 && saved.length === 1) {
      try { await call('login.identify', { name: saved[0].name, url }) }
      catch { return tip('Saved. Choose Read name on the sign-in to check who it belongs to.') }
    }
    tip([saved.length && `Agents can use ${list(saved.slice(0, 3).map(s => s.site).concat(saved.length > 3 ? `${saved.length - 3} more` : []))} now.`, left.length && `Not brought over: ${list(left.map(s => s.site))}. ${left[0].why}`].filter(Boolean).join(' '))
  }, { kind: 'btn go' })
  let sites = [], saved = []
  box.sync = all => {
    saved = all
    if (profile) show()
  }
  function show() {
    const site = chosen.size === 1 && [...chosen][0]
    read.hidden = !site
    if (read.site !== site) {
      where.value = ''
      where.placeholder = site ? 'https://' + site + '/' : ''
      read.site = site
    }
    const words = find.value.trim().toLowerCase()
    const fit = sites.filter(s => s.site.includes(words))
    const some = fit.filter((s, n) => n < MOST || chosen.has(s.site))
    const had = new Set(saved.filter(l => l.profile === profile).map(host))
    keyed(rows, some.map(s => ({ site: s.site, saved: had.has(s.site) })), s => s.site, one)
    go.textContent = chosen.size ? `Let agents use ${count(chosen.size, 'account')}` : 'Choose the sites first'
    go.disabled = !chosen.size
    note.textContent = status || (!sites.length ? 'No accounts found in this profile.' : !fit.length ? 'No site of that name.' : fit.length > some.length ? `${fit.length - some.length} more. Type to find one.` : '')
  }
  const note = h('p', { className: 'dim', role: 'status' })
  const one = still(s => JSON.stringify([s, chosen.has(s.site)]), s => h('label', { className: 'pick' },
    h('input', { type: 'checkbox', checked: chosen.has(s.site), onchange: e => (chosen[e.target.checked ? 'add' : 'delete'](s.site), show()) }),
    h('span', {}, h('span', { className: 'name', dir: 'auto' }, exact(s.site)), s.saved && h('span', { className: 'dim' }, ' Agents have it. Choose it to renew it.'))))
  function use(path, all, message) {
    if (profile !== path) find.value = ''
    chosen.clear()
    where.value = ''
    profile = path
    sites = all
    status = message
    show()
  }
  find.addEventListener('input', show)
  box.append(act('Use browser accounts', async () => {
    const picker = await choose(use)
    box.replaceChildren(picker)
    if (!profile) return
    box.append(h('p', { className: 'dim' }, 'Agents work signed in and ask before sending. Your AI plans are left out.'), h('div', { className: 'where' }, find), rows, note, read, h('div', { className: 'acts' }, go))
    ;(picker.querySelectorAll('input').length > 1 ? picker.querySelector('input') : find).focus()
  }, { kind: 'btn' }))
  return box
}
function adding() {
  const [where, label] = [field('Site, such as shop.example'), field('Name of the account, if you like')]
  const add = act('Sign in', async () => {
    const u = address(where.value)
    if (!(await call('login.status')).enrolled) await call('login.protect')
    let [base, n] = await name(u)
    for (;;) {
      try {
        const q = await call('login.open', { name: n > 1 ? `${base}-${n}` : base, url: u.href, ...(label.value.trim() && { account: label.value.trim() }) })
        where.value = label.value = ''
        return asked(q)
      } catch (e) {
        // A name that was forgotten is never given to another account.
        if (!/was removed/.test(e.message) || ++n > 50) throw e
      }
    }
  }, { kind: 'btn' })
  const mine = act('Only for me', async () => {
    const u = address(where.value)
    const q = await call('login.secret', { url: u.href, confirm: u.origin })
    where.value = ''
    asked(q)
  }, { kind: 'btn' })
  for (const f of [where, label]) f.addEventListener('keydown', e => e.key === 'Enter' && !e.isComposing && (e.preventDefault(), add.click()))
  return h('div', { className: 'it add', tabIndex: -1 }, h('div', { className: 'where' }, where, label), h('div', { className: 'acts' }, add, mine),
    h('p', { className: 'dim' }, 'Sign in opens a window for you and keeps the account for agents. Only for me opens a private browser window, where your password manager can fill in. Agents get nothing of that one.'))
}
function order() {
  const [where, what, price] = [field('Address of the cart'), field('What should be in it'), field('Price, such as 24.50 USD')]
  return h('details', {}, h('summary', {}, 'Pay for an order yourself'), h('p', { className: 'dim' }, 'You compare the order with what the shop shows, and pay with your own card. No agent sees the card.'),
    where, what, price, h('div', { className: 'acts' }, act('Look at the order', async () => {
      const u = address(where.value)
      const m = price.value.trim().match(/^(\d+)(?:[.,](\d{2}))?\s*([a-z]{3})$/i)
      if (!m) throw new Error('Give the price with its currency, such as 24.50 USD.')
      if (!what.value.trim()) throw new Error('Say what should be in the cart.')
      asked(await call('login.checkout', { url: u.href, confirm: u.origin, currency: m[3].toUpperCase(), minor: +m[1] * 100 + +(m[2] || 0), cart: what.value.trim() }))
    }, { kind: 'btn' })))
}
