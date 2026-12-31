// The half of "This site" that is about clutter: what was hidden on the page beside this, one press to see it exactly as the site made
// it, and what holds for every site. The other half is bend.js.
import { act, part, say } from './know.js'
import { h, keyed, steady } from './dom.js'
import { tip } from './composer.js'
import { site } from '../site.js'
import { looked, web } from './tabs.js'

const ask = async m => {
  const r = await chrome.runtime.sendMessage(m)
  if (r?.error) throw new Error(r.error)
  return r
}
/** Turns this page over, and says what became of it. The same press takes it back. */
export async function flip(back) {
  try {
    const tab = await looked()
    if (!web(tab)) throw new Error('Open a web page beside the panel first.')
    const { site, off, written } = await ask({ calm: 'flip', tab: { id: tab.id, url: tab.url } })
    const words = off ? `${site} is as the site made it, and stays so.` : `${site} is as you had it.`
    tip(written ? `${words} You have written something there, so it wasn’t loaded anew. Do that when you are done.` : words, back === true ? undefined : off ? 'Put it back' : 'As the site made it', () => flip(true))
  } catch (e) { tip(e.message) }
}
const WAYS = [
  ['hide', 'Hide it', 'Cookie questions stay unanswered.'],
  ['no', 'Hide it, and say no to cookies', 'Presses the button that refuses, where a page has one. Never one that accepts. Agents only hide.'],
  ['off', 'Leave it', 'Ads and trackers load too. Your own changes to sites stay.'],
]
/** `load(tab)` looks at what holds there, and `state` is "off" where he wants the page as the site made it. */
export function clutter(changed) {
  const me = { state: '', load }
  const words = h('p', { className: 'dim' })
  // Where only his own change is at work, such as on a page he builds.
  const hide = act('Hide clutter here', async () => {
    const tab = await looked()
    await ask({ calm: 'set', site: site(tab.url), what: 'hide' })
    await chrome.tabs.reload(tab.id)
    changed()
  })
  const turn = act('', async () => (await flip(true), changed()), { kind: 'btn' })
  me.here = part('Clutter', null, words, h('div', { className: 'acts' }, turn, h('kbd', { style: 'align-self:center' }, 'Alt+Shift+C')), hide)
  const left = h('p', { className: 'dim' }, 'As the site made them:')
  const list = h('div')
  const none = h('p', { className: 'dim' }, 'No site is left as it was made. The button above does that, or Alt+Shift+C on a page that looks wrong.')
  const ways = WAYS.map(([key, title, more]) => {
    const dot = h('input', { type: 'radio', name: 'calm', value: key, onchange: () => ask({ calm: 'set', site: '', what: key }).then(() => (tip('This holds from the next page you open.'), changed()), e => tip(e.message)) })
    return { key, dot, row: h('label', { className: 'way' }, dot, h('span', {}, h('b', {}, title), h('small', {}, more))) }
  })
  me.every = h('details', { className: 'clutter' }, h('summary', {}, 'Clutter on every site'),
    h('p', { className: 'dim' }, 'Cookie questions, newsletter boxes, “open in app” bars, films that start by themselves, ads and trackers. Sites on this computer are left alone.'),
    h('div', { role: 'radiogroup', 'aria-label': 'Clutter on every site' }, ways.map(w => w.row)), left, list, none)
  const row = steady(s => s, s => h('p', { className: 'as-is' }, h('span', { dir: 'ltr' }, s), act('Put it back', () => ask({ calm: 'set', site: s, what: '' }).then(changed))))
  let asked = 0
  async function load(tab) {
    const mine = ++asked
    const { all, found, state, bent } = await ask({ calm: 'get', ...(web(tab) && { tab: { id: tab.id, url: tab.url } }) }).catch(() => ({ all: {}, found: [] }))
    if (mine !== asked) return
    me.state = state
    me.here.hidden = !web(tab)
    const count = Object.entries(found.reduce((n, x) => ({ ...n, [x]: (n[x] || 0) + 1 }), {})).map(([x, n]) => (n > 1 ? `${n} × ${x}` : x))
    say(words, state === 'off' ? 'This is exactly the page the site made. Your changes are off here too.' : state === 'ads' ? 'Nothing is hidden here, and nothing left out.' : count.length ? `Hidden on this page: ${count.join(', ')}. Ads and trackers of other companies aren’t loaded.` : 'Nothing lay over this page. Ads and trackers of other companies aren’t loaded.')
    say(turn, state === 'off' ? 'Put it back as you had it' : state === 'ads' && !bent ? 'Hide clutter here' : 'Show it as the site made it')
    hide.hidden = !(state === 'ads' && bent)
    for (const w of ways) w.dot.checked = w.key === (all['']?.what || 'hide')
    const off = Object.keys(all).filter(s => s && all[s].what === 'off').sort()
    keyed(list, off, s => s, row)
    none.hidden = off.length > 0
    left.hidden = !off.length
  }
  return me
}
