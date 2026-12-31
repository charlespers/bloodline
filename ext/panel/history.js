// The pages he read: which are kept, from where, and what changed on them. And forgetting, with what goes and what can't said first.
import { store } from '../erase.js'
import { call } from '../link.js'
import { keep } from '../visits.js'
import { tip } from './composer.js'
import { ago, exact, h, keyed, line as plain } from './dom.js'
import { act, begin, count, diff, line, list, part, say, site, still } from './know.js'
import { touch } from './state.js'
import { looked, visit, web } from './tabs.js'

const past = at => (ago(at) === 'now' ? 'just now' : /\d (min|h|d)$/.test(ago(at)) ? `${ago(at)} ago` : ago(at))
const SPANS = { 3600: 'The last hour', 86400: 'The last 24 hours', 604800: 'The last 7 days', 2592000: 'The last 30 days', all: 'All of it' }
const REFUSED = { paused: 'Nothing is recorded while it is paused.', blocked: 'You keep this site out.', 'sensitive-site': 'Pages of banks, health and the like are never kept.', 'sign-in': 'Sign-in pages are never kept.', password: 'A page with a password field is never kept.', forgotten: 'You had this page forgotten a moment ago.', scheme: 'Only web pages can be kept.', gone: 'The tab went on to another page. Try again.', secret: 'There seems to be a password or key in its address or title, so it isn’t kept.' }

export function open(root, id, me) {
  let d = { privacy: { blocked: [] }, stats: {}, profiles: [], pinned: [], recent: [], visits: false }
  let found = null
  let bring = null // { path, done, of } while an import runs, { path, said } after it
  let beside = null // the tab he has open

  async function load() {
    const pages = arg => call('history.search', arg).then(r => r.hits)
    const [privacy, stats, profiles, pinned, recent, { visits }] = await Promise.all([
      call('memory.privacy'), call('history.stats'), call('history.chrome'), pages({ pinned: true, limit: 200 }), pages({ limit: 20 }), chrome.storage.local.get('visits'),
    ])
    d = { privacy, stats, profiles, pinned, recent, visits: !!visits }
    const tab = await looked()
    beside = web(tab) ? tab : null
  }
  const sum = h('p', { className: 'sum' })
  const note = h('p', { className: 'dim' })
  const switches = h('div', { className: 'acts' })
  const profiles = h('div')
  const blocked = h('div')
  const pinned = h('div')
  const recent = h('div')
  const nothing = h('p', { className: 'dim' })
  const pinning = h('div', { className: 'acts' })

  // ---- recording
  const record = async on => {
    await store(() => chrome.storage.local.set({ visits: on }))
    d.visits = on
    touch()
  }
  const pause = async paused => {
    d.privacy = { ...d.privacy, ...(await call('memory.privacy.set', { paused })) }
    touch()
  }
  const mozilla = p => ['firefox', 'zen'].includes(p.browser)
  const profile = still(p => JSON.stringify([p, bring?.path === p.path && bring, d.stats.following === p.path]), p => {
    const mine = bring?.path === p.path ? bring : null
    return h('div', { 'data-profile': p.name }, h('p', { className: 'from' }, h('span', { dir: 'auto' }, mine?.of ? `${plain(p.name)}, ${mine.done.toLocaleString()} of ${mine.of.toLocaleString()}` : `${plain(p.name)}, ${p.app}`),
      mine && !mine.said ? h('span', { role: 'status' }, 'Bringing it in') : act('Bring in', () => take(p))),
      mine?.of && !mine.said ? h('progress', { max: mine.of, value: mine.done, 'aria-label': 'How far it is' }) : null,
      mine?.said ? h('p', { className: mine.bad ? 'bad' : 'dim', role: 'status' }, mine.said) : null,
      d.stats.following === p.path ? h('p', { className: 'dim' }, 'New pages come in by themselves. What you delete in Chrome goes here too. ', act('Stop', stop))
        : mine?.said && !mine.bad && !mozilla(p) ? h('p', { className: 'dim' }, 'Only this once. ', act('Bring in new pages too', () => take(p, true))) : null)
  })
  const stop = async () => {
    await call('history.sync_chrome', { stop: true })
    d.stats.following = null
    touch()
  }
  async function take(p, follow = false) {
    if (bring && !bring.said) return
    bring = { path: p.path }
    touch()
    try {
      const r = mozilla(p) ? await call('history.import_firefox', { profile: p.path }) : await call('history.import_chrome', { profile: p.path, follow })
      if (follow) d.stats.following = p.path
      const left = list([r.skipped && count(r.skipped, 'page'), r.skipped_privacy && `${r.skipped_privacy.toLocaleString()} private`, r.skipped_password && `${r.skipped_password.toLocaleString()} that had or may have had a password field`, r.skipped_tombstone && `${r.skipped_tombstone.toLocaleString()} you had forgotten`])
      bring = { path: p.path, said: `Brought in ${count(r.imported_history, 'page')} and ${count(r.imported_bookmarks, 'bookmark')}.${left ? ` Left out: ${left}.` : ''}` }
    } catch (e) {
      bring = { path: p.path, bad: true, said: e.code === 'off' ? 'Bloodline stopped before it was done. What was brought in stays, and you can press again.' : e.message }
    }
    touch()
  }

  // ---- pages
  const page = still(x => JSON.stringify([x.id, x.title, x.ts, past(x.ts)]), x => {
    const body = h('div')
    const box = h('details', { 'data-page': x.id, ontoggle: () => ((box._busy = box.open), box.open ? fill(x, body) : touch()) },
      h('summary', {}, h('span', { className: 'right' }, ago(x.ts)), h('span', { className: 'name', dir: 'auto' }, exact(plain(x.title) || x.url)), h('span', { className: 'from', dir: 'auto' }, plain(x.site))), body)
    return box
  })
  async function fill(x, body) {
    const p = await call('history.get', { id: x.id }).catch(e => (body.replaceChildren(h('p', { className: 'dim' }, e.message)), null))
    if (!p) return
    const pin = async on => {
      await call('history.pin', { id: x.id, pinned: on })
      tip(on ? 'Pinned. Its text is kept until you have it forgotten.' : 'Not pinned any more. Its text goes 90 days after you last read it.')
      fill(x, body)
    }
    const old = p.has_prev ? await call('history.diff', { id: x.id }).catch(() => null) : null
    body.replaceChildren(
      h('p', { className: 'dim' }, `${p.visit_count > 1 ? `Seen ${p.visit_count.toLocaleString()} times. ` : ''}${p.text ? `Its text is from ${past(p.captured_at)}${p.pinned ? ', and stays' : ''}.` : 'Only the address is kept, not its text.'}`),
      h('div', { className: 'acts' }, act('Open', () => visit(p.url), { kind: 'btn' }), act(p.pinned ? 'Unpin' : 'Pin', () => pin(!p.pinned), { kind: 'btn' }), act('Forget', () => ask({ url: p.url }, plain(p.title) || p.url), { kind: 'btn' })),
      ...(old?.changed ? [h('p', {}, `What changed since ${past(old.prev_at)}:`), diff(old.diff)] : p.text ? [h('p', { className: 'dim' }, 'No change on it is known.')] : []))
  }
  const pinThis = async () => {
    const tab = beside
    const r = await keep(tab, call, { pinned: true })
    if (!r.recorded) throw new Error(REFUSED[r.reason] || 'It could not be kept.')
    await call('history.pin', { id: r.id, pinned: true })
    tip(r.bare ? 'Pinned, but only its address: its text looks as if it has a password or key in it.' : r.changed ? 'Pinned. It has changed since the last time: open it below.' : 'Pinned.')
  }
  let typed = 0
  const seek = h('input', { className: 'own', type: 'search', placeholder: 'Find a page', 'aria-label': 'Find a page', oninput: () => {
    const mine = ++typed
    setTimeout(async () => {
      if (mine !== typed) return
      const query = seek.value.trim()
      const got = query ? await call('history.search', { query, limit: 50 }).then(r => r.hits, e => (tip(e.message), [])) : null
      if (mine === typed) found = got
      touch()
    }, 120)
  } })
  const out = still(s => s, s => h('div', { 'data-out': s }, h('p', { className: 'from' }, h('span', {}, s), act('Record it again', () => call('memory.privacy.set', { unblock: s })))))

  // ---- forgetting
  let kind = 'site'
  const what = h('input', { className: 'own', autocomplete: 'off', spellcheck: false, onkeydown: e => e.key === 'Enter' && !e.isComposing && (e.preventDefault(), see.click()), oninput: () => settle() })
  const span = h('select', { 'aria-label': 'Which time', onchange: () => settle() }, Object.entries(SPANS).map(([v, t]) => h('option', { value: v }, t)))
  const chats = h('input', { type: 'checkbox', checked: true, onchange: () => settle() })
  const never = h('input', { type: 'checkbox' })
  const chatsRow = h('label', {}, chats, h('span', {}, 'Also in chats, questions and receipts'))
  const neverRow = h('label', {}, never, h('span', {}, 'And never record this site again'))
  const result = h('div', { 'aria-live': 'polite' })
  const kinds = h('div', { className: 'kinds', role: 'group', 'aria-label': 'Forget by' }, Object.entries({ site: 'A site', words: 'Words', time: 'A time' }).map(([k, t]) => h('button', { type: 'button', 'data-kind': k, onclick: () => (choose(k), k === 'time' ? span.focus() : what.select()) }, t)))
  function choose(k) {
    kind = k
    for (const b of kinds.children) b.ariaPressed = String(b.dataset.kind === k)
    what.hidden = k === 'time'
    span.hidden = k !== 'time'
    neverRow.hidden = k !== 'site'
    chats.checked = k !== 'time'
    what.placeholder = k === 'site' ? 'shop.example' : 'All of these words'
    what.ariaLabel = k === 'site' ? 'The site to forget' : 'The words to forget'
    settle()
  }
  /** What was shown is about something else now. */
  let turn = 0
  function settle() {
    turn++
    result.replaceChildren()
  }
  const see = act('See what would go', () => {
    if (kind === 'time') {
      const now = Date.now() / 1000
      // Up to now, so that what he reads while he decides isn't in question.
      return ask({ ...(span.value === 'all' ? { all: true } : { since: now - span.value, until: now }), include_chats: chats.checked }, SPANS[span.value].toLowerCase())
    }
    const text = what.value.trim()
    if (!text) return what.focus()
    if (kind === 'words') return ask({ query: text, include_chats: chats.checked }, `“${text}”`)
    const u = site(text)
    if (!u) throw new Error('Give a site, such as shop.example.')
    return ask({ domain: u.hostname, include_chats: chats.checked }, u.hostname)
  }, { kind: 'btn' })
  const forget = part('Have something forgotten', null, kinds, h('div', { className: 'line' }, what, span, see), chatsRow, neverRow, result)

  const amounts = r => list([
    r.history && count(r.history, 'page'), r.versions && `an earlier text of ${count(r.versions, 'page')}`, r.memory && count(r.memory, 'fact'), r.messages && count(r.messages, 'chat message'), r.drafts && count(r.drafts, 'draft'),
    r.tasks && `the title of ${count(r.tasks, 'task')}`, r.asks && count(r.asks, 'question'), r.receipts && `the contents of ${count(r.receipts, 'receipt')}`, r.other && `${r.other.toLocaleString()} other`,
  ])
  const shown = (name, n, all, row) => n ? h('details', { open: n <= 8 }, h('summary', {}, name), h('ul', {}, all.map(x => h('li', { dir: 'auto' }, row(x)))), all.length < n ? h('p', { className: 'dim' }, `And ${(n - all.length).toLocaleString()} more.`) : null) : null
  /** What has it too, and isn't ours to take away. */
  function stays({ stays: s, unsettled, history }) {
    return [
      s.notes && `${count(s.notes, 'note')} of yours. Change ${s.notes === 1 ? 'it' : 'them'} where you write ${s.notes === 1 ? 'it' : 'them'}.`,
      ...s.files.map(f => `${f}`),
      s.settings && `The name or instructions of ${count(s.settings, 'routine or project', 'routines or projects')}.`,
      s.backups.length && `${count(s.backups.length, 'backup')} from before may have it: ${list(s.backups.map(b => `${new Date(parseInt(b) * 1000).toLocaleDateString([], { day: 'numeric', month: 'short', year: 'numeric' })} (${b})`))}, in ~/.local/state/bloodline/backups. Delete ${s.backups.length === 1 ? 'it' : 'them'} there, or keep the way back.`,
      history && 'Chrome’s own history. Ctrl+Shift+Delete clears it there.',
      'What Claude Code, Codex, T3 Code and your AI plans keep of their own chats.',
      unsettled && `The address of ${count(unsettled, 'send')} with an unknown result, turned into a code, so that it isn’t sent twice.`,
    ].filter(Boolean)
  }
  const staying = r => h('details', { open: true }, h('summary', {}, 'What stays, because it isn’t bloodline’s to delete'), h('ul', {}, stays(r).map(t => h('li', { dir: 'auto' }, exact(t)))))

  async function ask(arg, name, before = '') {
    const mine = ++turn
    result.replaceChildren(h('p', { className: 'dim' }, 'Looking'))
    forget.scrollIntoView({ block: 'nearest' })
    let r
    try {
      r = await call('history.forget', { ...arg, preview: true })
    } catch (e) {
      if (mine === turn) result.replaceChildren(h('p', { className: 'bad' }, e.code === 'off' ? 'Bloodline isn’t running, so nothing was looked up. Nothing is changed.' : e.message))
      return
    }
    if (mine !== turn) return
    const all = amounts(r)
    if (!all) return result.replaceChildren(...[before && h('p', {}, before), h('p', { className: 'text' }, `Nothing kept here is from ${plain(name)}.`), staying(r)].filter(Boolean))
    const go = act('Forget it for good', () => gone(arg, name, r), { kind: 'btn danger' })
    result.replaceChildren(...[
      before && h('p', { className: 'bad' }, before),
      h('p', { className: 'name', dir: 'auto' }, `This would go: ${all}.`),
      shown('Pages', r.history, r.what.pages, x => [exact(plain(x.title) || x.url), h('span', { className: 'dim' }, ` ${plain(x.url)}`)]),
      shown('Facts', r.memory, r.what.facts, x => exact(x.body)),
      shown('Chat messages', r.messages, r.what.chats, x => [h('span', { className: 'dim' }, `${plain(x.title) || 'A task'}: `), exact(plain(x.text))]),
      staying(r),
      h('div', { className: 'acts' }, go, act('Leave it', settle, { kind: 'btn' })),
    ].filter(Boolean))
    result.scrollIntoView({ block: 'nearest' })
  }
  async function gone(arg, name, r) {
    const mine = turn
    const block = arg.domain && kind === 'site' && never.checked
    try {
      const done = await call('history.forget', { ...arg, review: r.review, ...(block && { block }) })
      if (mine !== turn) return
      result.replaceChildren(h('p', { className: 'name', role: 'status' }, `Gone: ${amounts(done)}.${block ? ` ${arg.domain} isn’t recorded any more.` : ''}`), staying(r))
      what.value = ''
      what.focus()
    } catch (e) {
      if (mine !== turn) return
      if (e.code === 'stale') return ask(arg, name, 'Something new came in that matches. Look again.')
      if (e.code !== 'off') return result.replaceChildren(h('p', { className: 'bad' }, `${e.message} Look again to see what is left.`))
      // Only the daemon knows whether it was done. So it is asked, and nothing is guessed.
      result.replaceChildren(h('p', { className: 'bad', role: 'status' }, 'Bloodline stopped before it could say whether this is gone. It is looked up as soon as it is back.'))
      lost = () => mine === turn && ask(arg, name, 'Bloodline stopped in the middle. This is what is left now.')
    }
  }
  let lost = null // what to look up once the daemon is back

  // ---- all of it
  const parts = [
    forget,
    part('Pinned pages', null, pinned, pinning),
    part('Pages', null, seek, recent, nothing),
    part('Bring in from a browser', null, h('p', { className: 'dim' }, 'Addresses, titles and bookmarks, not the pages themselves. Private ones are left out. Your browser keeps its own. Firefox and Zen can’t flag password fields. Block private sites first.'), profiles),
    part('Never recorded', null, h('p', { className: 'dim' }, 'Private windows, pages with a password field, sign-ins, banks, tax and health. Also sites agents may not touch, and these:'), blocked, line('shop.example', 'Add', async text => {
      const u = site(text)
      if (!u) throw new Error('Give a site, such as shop.example.')
      await call('memory.privacy.set', { block: u.hostname })
      tip(`${u.hostname} isn’t recorded from now on. What is already here stays until you have it forgotten.`)
    }, { 'aria-label': 'A site never to record' })),
  ]
  let state = ''
  function draw(box) {
    if (!sum.isConnected) {
      box.append(sum, note, switches, ...parts)
      choose('site')
      if (id === 'forget') what.focus()
    }
    const { total_history: n = 0, imported_at: at, snapshots = 0 } = d.stats
    const paused = d.privacy.paused
    say(sum, paused ? 'Paused. Nothing is recorded.' : d.visits ? 'What you read is recorded.' : 'Nothing is recorded while you browse.')
    say(note, `${n ? `${count(n, 'page')} kept, ${snapshots.toLocaleString()} with ${snapshots === 1 ? 'its' : 'their'} text.` : 'No pages are kept.'}${at ? ` Last brought in from Chrome ${past(at)}.` : ''} ${d.visits ? 'A page counts after five seconds. Its text goes after 90 days unless you pin it.' : 'If you turn it on, a page you read for five seconds is kept with its text, on this computer only.'}`)
    const now = JSON.stringify([paused, d.visits])
    if (now !== state) {
      state = now
      switches.replaceChildren(...[
        paused ? act('Go on', () => pause(false), { kind: 'btn' }) : d.visits ? act('Pause', () => pause(true), { kind: 'btn' }) : null,
        d.visits ? null : act('Record what I read in this Chrome', () => record(true), { kind: 'btn' }),
        d.visits ? act('Turn it off in this Chrome', () => record(false), { kind: 'btn' }) : null,
      ].filter(Boolean))
    }
    const title = beside ? plain(beside.title) || beside.url : ''
    if (pinning._sign !== title) {
      pinning._sign = title
      pinning.replaceChildren(beside ? act(`Pin “${title.length > 40 ? title.slice(0, 39) + '…' : title}”`, pinThis, { kind: 'btn' }) : h('span', { className: 'dim' }, 'Open a page, and you can pin it here.'))
    }
    keyed(pinned, d.pinned, x => x.id, page)
    keyed(recent, found || d.recent, x => x.id, page)
    say(nothing, found && !found.length ? 'No page has these words.' : !n ? 'There is nothing yet.' : found ? '' : n > 20 ? 'The newest 20. Find the others by a word.' : '')
    keyed(profiles, d.profiles, p => p.path, profile)
    parts[3].hidden = !d.profiles.length
    keyed(blocked, d.privacy.blocked, s => s, out)
  }
  begin(root, me, {
    scopes: ['history', 'memory'], load, draw,
    back: () => (lost?.(), (lost = null)),
    over: () => (turn++, (lost = null)),
    hears(m) {
      if (m.kind === 'import' && bring && !bring.said) {
        bring = { ...bring, ...m.now }
        touch()
        return m.now.done === m.now.of
      }
      return m.scope === 'history' || m.kind === 'privacy'
    },
  })
}
