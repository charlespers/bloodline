// This site: he says what bothers him, sees it on the page at once, and keeps it or not. Below that all changes he has.
import { load as every, ready } from '../bend.js'
import { clutter } from './calm.js'
import { call } from '../link.js'
import { reading } from '../pages.js'
import { choice, tip } from './composer.js'
import { exact, h, keyed, line as plain } from './dom.js'
import * as drafts from './drafts.js'
import { act, begin, part, say, still } from './know.js'
import { tool, touch } from './state.js'
import { looked, web } from './tabs.js'

const NAMES = { claude: 'Claude', codex: 'Codex' }
const host = tab => (web(tab) ? new URL(tab.url).host : '')
/** What a step does, in words. The selectors are his to check, so they stand as they are. */
const STEPS = {
  copy: s => ['Puts a Copy button on each ', s.on],
  sort: s => [`Puts the ${s.order} first in `, s.list, ', going by ', s.by],
  address: s => ['Opens the page with ', '?' + new URLSearchParams(s.set), ' in its address, where the page itself links to that'],
  open: s => ['Opens each ', s.on],
  tab: s => ['Opens in a new tab: ', s.on],
}
const step = s => h('li', { dir: 'auto' }, STEPS[s.do](s).map((t, i) => (i % 2 ? h('code', {}, exact(t)) : t)))
/** All of it, as it is. What it writes on the page is said apart, because that could pass for the site's own words. */
function whole(c) {
  const writes = [...c.css.matchAll(/content\s*:\s*[^;]*?(["'])(.+?)\1/g)].map(m => m[2])
  return [
    c.steps.length ? [h('p', {}, 'It does something CSS can’t, so it is a script. It can’t press, fill in or send anything. All it does:'), h('ul', {}, c.steps.map(step))] : null,
    writes.length ? h('p', { className: 'bad', dir: 'auto' }, 'It writes on the page: ', writes.map(w => exact(`“${w}” `))) : null,
    c.css ? h('pre', { tabIndex: 0, 'aria-label': 'The CSS' }, exact(c.css.trimEnd())) : null,
  ].flat().filter(Boolean)
}
const said = b => plain((b.next || b.now)?.name || b.words || 'A change')

export function open(root, id, me) {
  let all = []
  let tab = null
  let shown = null // { id, tab, sign, marks } of what is on the page to be looked at
  let before = false
  let port = null // while it is open the page shows what he looks at
  let waiting = '' // what goes on in this page before the daemon has it
  const again = new Set() // those that fitted nothing and were asked for once more
  const self = new Set() // those he wants mended: they are kept without another press

  const mine = () => all.filter(b => b.site === host(tab))
  /** The one he is at: being written, to look at, or gone wrong. */
  const work = () => mine().findLast(b => b.work)
  const ask = async (t, what) => {
    await ready(t.id)
    const got = await chrome.tabs.sendMessage(t.id, { bend: what }, { frameId: 0 })
    if (!got || got.error) throw Error(got?.error || 'This page did not answer. Load it again.')
    return got.ok
  }
  let looks = 0
  /** The tab he looks at. Asked twice at the same time, the later answer is the one that counts. */
  const see = async () => {
    const mine = ++looks
    const now = await looked()
    if (mine === looks) tab = now
  }
  const rest = clutter(() => me.load())
  const load = async () => {
    all = await every()
    await see()
    await rest.load(tab)
    show().catch(e => tip(e.message))
  }
  const set = async arg => {
    const b = await call('bend.set', arg)
    await load()
    return b
  }

  // ---- on the page
  const quiet = async () => {
    const was = shown
    shown = null
    before = false
    port?.disconnect()
    port = null
    if (was) await ask({ id: was.tab }, { trial: null }).catch(() => {})
  }
  let busy = Promise.resolve()
  const show = () => (busy = busy.then(put, put))
  async function put() {
    const b = work()
    const sign = b?.work === 'ready' && tab?.status === 'complete' && `${b.id} ${tab.id} ${tab.url} ${b.changed}`
    if ((shown?.sign || false) === sign) return
    if (shown && shown.tab !== tab?.id) await quiet()
    if (!sign) return shown && quiet()
    const { css, steps, selectors } = b.next
    const marks = await ask(tab, { trial: { id: b.id, css, steps, selectors } })
    if (shown?.tab !== tab.id) {
      port?.disconnect()
      port = chrome.tabs.connect(tab.id, { name: 'bend', frameId: 0 })
    }
    shown = { id: b.id, tab: tab.id, sign, marks }
    before = false
    if (!marks.fits && !again.has(b.id)) {
      again.add(b.id)
      return make(`${b.next.words}\nNothing on the page fits what you gave: ${selectors.slice(0, 8).join(', ')}. Look at the list again.`, b, b.next.words)
    }
    if (marks.fits && self.has(b.id)) {
      await keep(b).finally(() => self.delete(b.id))
      tip(`Mended. ${said(b)} is on again.`)
    }
    touch()
  }
  const keep = async b => {
    // The page may not have it yet. What fits there is remembered with it, so it has to.
    if (!self.has(b.id)) await show()
    if (shown?.id !== b.id) throw Error('The page is still loading. Press it again in a moment.')
    const { marks } = shown
    // From here on the page has it as one that is kept, without a moment in between.
    shown = null
    await set({ id: b.id, keep: marks })
    await ask(tab, { trial: null }).catch(() => {})
    port?.disconnect()
    port = null
    drafts.write('bend:' + b.site, '')
    box.value = ''
  }
  const flip = async to => {
    before = to
    await ask(tab, { before })
    touch()
  }

  // ---- asking for one
  async function make(words, b, name, where = tab) {
    const plan = choice()
    if (!plan.engine) throw Error('Connect a plan first. It is in Set up.')
    if (where.incognito) throw Error('This is a private window, so nothing is read from it.')
    const { got: page, pages } = await reading(() => ask(where, { outline: b?.id || '' }))
    await call('bend.make', { site: host(where), words, page, ...plan, ...(b && { id: b.id }) }, { pages })
    if (name === undefined) again.delete(b?.id)
    await load()
  }
  async function submit() {
    const words = box.value.trim()
    if (!words) return box.focus()
    if (waiting) return
    waiting = 'Looking at the page.'
    touch()
    try {
      await make(words, work() || editing())
      box.value = ''
      drafts.write('bend:' + host(tab), '')
      edit = null
    } finally {
      waiting = ''
      touch()
    }
  }
  let edit = null // the one he wants to be different
  const editing = () => mine().find(b => b.id === edit)

  /** One press: in place when the new names are known, otherwise by asking for it anew, on a page of the site. */
  async function mend(b) {
    if (b.mend?.length) {
      await set({ id: b.id, mend: true })
      return tip(`Mended. ${said(b)} is on again.`, 'Turn it off', () => set({ id: b.id, on: false }).catch(e => tip(e.message)))
    }
    let there = host(tab) === b.site ? tab : (await chrome.tabs.query({})).find(t => host(t) === b.site && !t.discarded)
    let made = null
    if (!there) {
      made = there = await chrome.tabs.create({ url: `${/^(localhost|127\.|\[::1)/.test(b.site) ? 'http' : 'https'}://${b.site}${b.path || '/'}`, active: false })
      for (let i = 0; i < 100 && there.status !== 'complete'; i++) {
        await new Promise(done => setTimeout(done, 150))
        there = await chrome.tabs.get(there.id)
      }
    }
    self.add(b.id)
    tip(`${plain(NAMES[tool(choice().engine)] || 'Your plan')} looks at the page as it is now.`)
    await make('The site was rebuilt and this change no longer fits. Make it do the same on the page as it is now.', b, '', there).finally(() => made && chrome.tabs.remove(made.id))
    if (there.id !== tab?.id) tip(`It is being written. Open ${b.site} to see it.`)
  }

  // ---- drawing
  const head = h('p', { className: 'sum', dir: 'auto' })
  const box = h('textarea', { className: 'own', rows: 2, 'aria-label': 'What should be different', dir: 'auto', spellcheck: true, oninput: () => drafts.write('bend:' + host(tab), box.value), onkeydown: e => {
    if (e.key !== 'Enter' || e.shiftKey || e.isComposing) return
    e.preventDefault()
    go.click()
  } })
  // Its program takes a second or two to start, and is there when he has written his line.
  let warm = 0
  box.addEventListener('input', () => {
    if (Date.now() - warm < 50_000 || !box.value.trim()) return
    warm = Date.now()
    call('bend.ready', choice()).catch(() => {})
  })
  const go = act('Change it', submit, { kind: 'btn go' })
  const other = act('Leave it as it is', () => ((edit = null), touch()), { kind: 'btn' })
  const hint = h('p', { className: 'dim' })
  const now = h('div', { 'aria-live': 'polite' })
  const form = h('div', { style: 'margin-top:12px' }, box, h('div', { className: 'acts' }, go, other), hint)
  const trying = still(b => JSON.stringify([b.id, b.work, b.why, b.next, waiting, shown?.sign, before, shown?.marks?.fits, b.state]), b => {
    if (b.work === 'making') return h('div', { className: 'it' }, h('p', { className: 'text', dir: 'auto' }, exact(b.words || said(b))), h('p', { className: 'dim' }, `${NAMES[tool(choice().engine)] || 'Your plan'} is writing it. You see it on the page as soon as it is there.`), h('div', { className: 'acts' }, act('Stop', () => set({ id: b.id, drop: true }), { kind: 'btn' })))
    if (b.work === 'failed') return h('div', { className: 'it' }, h('p', { className: 'bad', dir: 'auto' }, exact(b.why)), h('div', { className: 'acts' }, act('Try again', () => make(b.words || b.now?.words || said(b), b), { kind: 'btn' }), act('Leave it', () => set({ id: b.id, drop: true }), { kind: 'btn' })))
    const none = shown && !shown.marks.fits
    return h('div', { className: 'it', 'data-look': b.id },
      h('p', { className: 'name', dir: 'auto' }, exact(b.next.name)),
      none ? h('p', { className: 'bad' }, 'Nothing on this page fits it. Say it in other words, or drop it.') : h('p', { className: 'dim' }, !shown ? 'It is being put on the page.' : before ? 'This is the page as it was.' : 'You see it on the page now.'),
      h('div', { className: 'kinds', role: 'group', 'aria-label': 'Look at the page' }, h('button', { type: 'button', 'aria-pressed': String(before), onclick: () => flip(true).catch(e => tip(e.message)) }, 'Before'), h('button', { type: 'button', 'aria-pressed': String(!before), onclick: () => flip(false).catch(e => tip(e.message)) }, 'After'), h('kbd', { style: 'align-self:center' }, 'Alt+B')),
      h('div', { className: 'acts' }, act('Keep it', () => keep(b).then(() => tip(`Kept. It is there each time you open ${b.site}.`)), { kind: 'btn go' }), act('Drop it', () => set({ id: b.id, drop: true }), { kind: 'btn' })),
      h('details', { open: b.next.steps.length > 0 }, h('summary', {}, 'What it does'), whole(b.next)))
  })

  const STATE = { on: 'On', off: 'Off', broken: 'No longer fits' }
  const change = still(b => JSON.stringify([b, tab?.id, host(tab)]), b => {
    if (!b.now) return h('div', { className: 'it' }, h('p', { className: 'name', dir: 'auto' }, exact(said(b))), h('p', { className: 'from' }, h('span', {}, `Not kept yet. Open ${b.site} to see it.`), act('Remove', () => set({ id: b.id, drop: true }))))
    const here = host(tab) === b.site
    const first = '/' + (tab && here ? new URL(tab.url).pathname.split('/')[1] || '' : '')
    const file = async () => {
      const { name, text } = await call('bend.file', { id: b.id })
      const a = h('a', { href: URL.createObjectURL(new Blob([text], { type: 'application/json' })), download: name })
      a.click()
      setTimeout(() => URL.revokeObjectURL(a.href), 10_000)
      tip(`${name} is in your downloads. Your own words are not in it.`)
    }
    return h('div', { className: 'it', tabIndex: -1, 'data-bend': b.id },
      h('details', { open: b.source === 'file' && b.state === 'off' && b.made === b.changed },
        h('summary', {}, h('span', { className: 'name', dir: 'auto' }, exact(b.now.name)), h('span', { className: 'right' }, h('span', { className: b.state === 'broken' ? 'bad' : '' }, STATE[b.state]))),
        b.source === 'file' ? h('p', { className: b.state === 'off' ? 'bad' : 'dim' }, b.state === 'off' ? `From somebody else, for ${b.site}. This is all of it. It does nothing until you turn it on.` : 'From somebody else.') : null,
        whole(b.now),
        here && (first.length > 1 || b.path) ? h('label', {}, h('input', { type: 'checkbox', checked: !!b.path, onchange: e => set({ id: b.id, path: e.target.checked ? first : '' }).catch(e => tip(e.message)) }), `Only on addresses that start with ${b.path || first}`) : null,
        h('div', { className: 'acts' }, act('Save as a file', file, { kind: 'btn' }))),
      b.state === 'broken' ? h('p', { className: 'dim' }, `${plain(b.why)} It is off, so it can’t spoil the page.`) : null,
      h('p', { className: 'from' }, h('span', {}, b.path ? `${b.site}${b.path}` : here ? '' : b.site),
        b.state === 'broken' ? act('Mend it', () => mend(b)) : act(b.state === 'on' ? 'Turn off' : 'Turn on', () => set({ id: b.id, on: b.state !== 'on' })),
        here && b.state === 'on' ? act('Change it', () => {
          edit = b.id
          touch()
          box.focus()
        }) : null,
        act('Remove', async () => {
          await set({ id: b.id, gone: true })
          tip(`${said(b)} is removed.`, 'Undo', () => set({ id: b.id, gone: false }).catch(e => tip(e.message)))
        })))
  })
  const [hereRows, elseRows] = [h('div'), h('div')]
  const [hereAll, elseAll] = [part('On this site', null, hereRows), part('On other sites', null, elseRows)]
  const pick = h('input', { type: 'file', accept: '.json,application/json', hidden: true, 'aria-label': 'A file with a change', onchange: async () => {
    const [f] = pick.files
    pick.value = ''
    if (!f) return
    try {
      if (f.size > 100_000) throw Error('This file is too long for a change.')
      const b = await call('bend.add', { text: await f.text() })
      await load()
      tip(`${said(b)} is here, and off. Read it, then turn it on.`)
      touch()
      setTimeout(() => root.querySelector(`[data-bend="${b.id}"]`)?.scrollIntoView({ block: 'nearest' }), 100)
    } catch (e) {
      tip(e.message)
    }
  } })
  const bring = h('div', { className: 'acts', style: 'margin-top:28px' }, act('Open a file from someone', async () => pick.click(), { kind: 'btn' }), pick)

  let place = null
  function draw(into) {
    if (!head.isConnected) into.replaceChildren(head, now, form, hereAll, rest.here, elseAll, rest.every, bring)
    const site = host(tab)
    if (place !== site) {
      place = site
      edit = null
      box.value = site ? drafts.now('bend:' + site).text : ''
    }
    const w = site ? work() : null
    const e = editing()
    say(head, site ? `Change ${site}` : 'Open a web page beside this, and change how it looks for you.')
    form.hidden = !site || w?.work === 'making' || rest.state === 'off'
    box.placeholder = w?.work === 'ready' ? 'What is not right yet?' : e ? 'What should be different about it?' : 'Hide the sidebar'
    say(go, waiting ? 'Looking at the page' : w?.work === 'ready' || e ? 'Change it again' : 'Change it')
    go.className = w?.work === 'ready' ? 'btn' : 'btn go'
    other.hidden = !e || !!w
    say(hint, e && !w ? `This changes “${said(e)}”.` : w ? '' : 'Say what bothers you: wider text, a copy button on each code block, always the newest first. How the page is built goes to your plan, with a few words of each part.')
    hint.hidden = !hint.textContent
    keyed(now, w ? [w] : [], b => b.id, trying)
    const kept = all.filter(b => b.now || b.site !== site)
    const [here, there] = [kept.filter(b => b.site === site), kept.filter(b => b.site !== site)]
    // What is off because of the site comes first.
    const order = (a, b) => (b.state === 'broken') - (a.state === 'broken') || (a.site < b.site ? -1 : a.site > b.site ? 1 : a.made - b.made)
    hereAll.hidden = !here.length
    elseAll.hidden = !there.length
    keyed(hereRows, here.sort(order), b => b.id, change)
    keyed(elseRows, there.sort(order), b => b.id, change)
  }

  const moved = () => see().then(async () => {
    await rest.load(tab)
    touch()
    show().catch(e => tip(e.message))
  })
  const updated = (_, what, t) => t.active && (what.status || what.url) && moved()
  chrome.tabs.onActivated.addListener(moved)
  chrome.tabs.onUpdated.addListener(updated)
  chrome.windows.onFocusChanged.addListener(moved)
  const key = e => {
    if (!e.altKey || e.key.toLowerCase() !== 'b' || !shown) return
    e.preventDefault()
    flip(!before).catch(e => tip(e.message))
  }
  addEventListener('keydown', key)
  begin(root, me, { scopes: ['bend'], load, draw, over() {
    removeEventListener('keydown', key)
    chrome.tabs.onActivated.removeListener(moved)
    chrome.tabs.onUpdated.removeListener(updated)
    chrome.windows.onFocusChanged.removeListener(moved)
    quiet()
  } })
  return { field: () => (form.hidden ? null : box) }
}
