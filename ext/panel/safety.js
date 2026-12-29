import { undo } from './undo.js'
// What agents may do in his name, what they did, and what he has to settle. First what needs him, then what stands, then what was.
import { call, maybe } from '../link.js'
import { page } from './commands.js'
import { APPS, tip } from './composer.js'
import { exact, h, keyed, line as plain } from './dom.js'
import { act, begin, count, line, part, say, site, still } from './know.js'
import { S, touch, who } from './state.js'
import { visit } from './tabs.js'
import { owner } from './where.js'

// ---- a receipt in words
/** An old one may have lost its request to forgetting. */
const request = r => (Array.isArray(r.request) ? r.request : [])
const fact = (r, name) => request(r).find(([k]) => k === name)?.[1]
const people = r => [...new Set(request(r).filter(([k]) => /(^|[.\]])(to|cc|bcc|recipients?|email|phone|payee)(\[\d+\])?$/i.test(k)).map(([, v]) => v).filter(v => v && v !== '(hidden)'))]
const host = r => URL.parse(fact(r, 'Address') || '')?.host
const what = r => (host(r) ? `${plain(fact(r, 'Button') || fact(r, 'Method') || 'Sent')} on ${host(r)}` : 'You had this forgotten')
/** The page he pressed on. Never the address it was sent to: opening that might do something. */
const place = r => URL.parse(fact(r, 'Page') || '')?.href || (host(r) ? URL.parse(fact(r, 'Address')).origin : null)
const STATE = {
  sent: r => (r.resolved ? 'You said it was sent' : `The site took it${r.status ? ` (HTTP ${r.status})` : ''}`),
  failed: r => `${r.status >= 500 ? 'The site had an error. It may have arrived' : 'The site refused it'}${r.status ? ` (HTTP ${r.status})` : ''}`,
  pending: () => 'On its way',
  unknown: () => 'Nobody knows whether it was sent',
  'not-sent': () => 'You said it wasn’t sent',
}
const from = r => (r.source === 'forgotten' ? '' : plain(who(r.source)))
const when = at => new Date(at * 1000).toLocaleString([], { ...(Date.now() / 1000 - at > 80_000 && { day: 'numeric', month: 'short' }), hour: '2-digit', minute: '2-digit' })
const facts = r => h('dl', {}, request(r).map(([k, v]) => [h('dt', {}, exact(k)), h('dd', { dir: 'auto' }, exact(v))]))

export function open(root, id, me) {
  let d = { unknown: [], grants: [], sites: [], claims: [], refused: [], reads: [], apps: [], receipts: [], routines: null }
  let found = null // receipts that answer to what he looks for
  let older = [] // those he asked for beyond the first
  let end = false
  let far = 20 // how many are drawn

  async function load() {
    const today = await call('receipt.list')
    const [unknown, grants, sites, claims, refused, apps, routines, reads] = await Promise.all([
      call('receipt.list', { state: 'unknown' }), call('grant.list'), call('site.list'), maybe('claim.list'), maybe('login.refusals').catch(() => null), maybe('app.access'), maybe('routine.list', { enabled: true }), maybe('site.access'),
    ])
    d = { unknown, grants, sites, claims: claims || [], refused: refused || [], reads: reads || [], apps: apps || [], receipts: today, routines: routines || [] }
    if (older.length) older = older.filter(r => !today.some(t => t.id === r.id))
    end = today.length < 100 && !older.length
  }

  const sum = h('p', { className: 'sum' })
  const note = h('p', { className: 'dim' })
  const need = h('div')
  const may = h('div')
  const none = h('p', { className: 'dim' }, 'Nothing stands. You are asked before anything is sent.')
  const blocked = h('div')
  const claims = h('div')
  const refused = h('div')
  const past = h('div')
  const nothing = h('p', { className: 'dim' })
  const more = act('Show older', async () => {
    const all = found || [...d.receipts, ...older]
    far += 100
    if (all.length >= far || end) return touch()
    const next = await call('receipt.list', { before: all.at(-1).made, ...(found && { query: seek.value.trim() }) })
    if (found) found = [...found, ...next]
    else older = [...older, ...next]
    end = !next.length
    touch()
  })
  let typed = 0
  const seek = h('input', { className: 'own', type: 'search', placeholder: 'Find: a name, a site, a word that was sent', 'aria-label': 'Find in what was sent', oninput: () => {
    const mine = ++typed
    setTimeout(async () => {
      if (mine !== typed) return
      const query = seek.value.trim()
      const got = query ? await call('receipt.list', { query }).catch(e => (tip(e.message), [])) : null
      if (mine !== typed) return
      found = got
      far = 20
      end = !!got && got.length < 100
      touch()
    }, 120)
  } })

  const parts = {
    need: part('Did these go out?', null, h('p', { className: 'dim' }, 'No answer came back. Look at the site, then say. Until you do, no agent can send to the same address again.'), need),
    may: part('May happen without asking', null, may, none),
    sites: part('Sites agents may not touch', null, blocked, line('shop.example', 'Block', async text => {
      const u = site(text)
      if (!u) throw new Error('Give a site, such as shop.example.')
      await call('site.block', { origin: u.origin })
      tip(`Agents can’t read or use ${u.host} now. Other names of the site, such as www., are blocked one by one.`)
    }, { 'aria-label': 'A site to block' })),
    claims: part('In use by one agent at a time', null, claims),
    refused: part('Asked, and you said no', null, refused),
    past: part('What went out', null, h('p', { className: 'dim' }, 'Sent by agents through bloodline’s own Chrome, each with the request you approved. What agents do in a terminal isn’t here.'), seek, past, nothing, more),
  }

  const settle = (r, outcome) => async () => {
    await call('receipt.resolve', { id: r.id, outcome })
    tip(outcome === 'sent' ? 'Noted as sent.' : 'Noted as not sent. An agent may try again, and asks you first.')
  }
  const waiting = still(r => r.id, r => h('div', { 'data-receipt': r.id },
    h('p', { className: 'name', dir: 'auto' }, what(r), people(r).length ? [' to ', exact(people(r).join(', '))] : ''),
    h('p', { className: 'from' }, h('span', {}, [when(r.made), from(r)].filter(Boolean).join(', '))),
    h('details', {}, h('summary', {}, 'What was sent'), facts(r)),
    h('div', { className: 'acts' },
      place(r) && act('Look at the page', () => visit(place(r)), { kind: 'btn' }),
      act('It was sent', settle(r, 'sent'), { kind: 'btn' }),
      act('It wasn’t', settle(r, 'not-sent'), { kind: 'btn' }))))

  const standing = still(g => JSON.stringify(g), g => h('div', { 'data-may': g.key }, h('p', { className: 'text', dir: 'auto' }, g.words), h('p', { className: 'from' }, h('span', {}, g.small), act(g.label, g.run))))
  /** Every way in which something can go on without a question to him. */
  function allowed() {
    const title = id => plain(S.tasks.get(id)?.title) || 'a task that is put away'
    const full = [...S.tasks.values()].filter(t => t.access === 'full' && !t.archived && !/^(done|stopped)$/.test(t.state))
    const by = d.routines.filter(r => r.access === 'full')
    return [
      ...d.grants.map(g => ({ key: g.id, words: `Send ${count(g.remaining, 'more message')}${g.to ? ` to ${plain(g.to)}` : ''}`, small: `In ${title(g.task)}. ${g.total - g.remaining} of ${g.total} used. Ends with the task or a restart.`, label: 'Revoke', run: async () => {
        await call('grant.revoke', { id: g.id })
        tip('Taken back. You are asked again from now on.')
      } })),
      ...full.map(t => ({ key: t.id, words: `Read any page and use tools: ${plain(t.title)}`, small: 'This task has full access. Sending still asks you.', label: 'Ask first again', run: async () => {
        await call('task.set', { id: t.id, access: 'guard' })
        tip('This task asks first now.')
      } })),
      ...d.reads.map(a => ({ key: a.id, words: `Read ${a.origin}`, small: `Only for the routine ${plain(a.name)}. No sign-in.`, label: 'Take back', run: async () => {
        await call('site.revoke', { id: a.id })
        tip('The routine will ask before following links again.')
      } })),
      ...d.apps.map(a => ({ key: `app ${a.task || a.project} ${a.service}`, words: `Read ${APPS[a.service] || a.service}${a.mode === 'ask' ? ', and propose changes that you review' : ''}`, small: a.task ? `In ${title(a.task)}.` : `In every task of ${plain(S.projects.get(a.project)?.name) || 'a project'}.`, label: 'Take back', run: async () => {
        await call('app.allow', { ...(a.task ? { task: a.task } : { project: a.project }), service: a.service, mode: 'none' })
        tip(`No access to ${APPS[a.service] || a.service} there any more.`)
      } })),
      ...by.map(r => ({ key: r.id, words: `Run by itself with full access: ${plain(r.name)}`, small: 'A routine you turned on.', label: 'Open routines', run: () => page.screen('routines', r.id) })),
    ]
  }

  const origin = still(o => o, o => h('div', { 'data-site': o }, h('p', { className: 'from' }, h('span', {}, o.replace(/^https:\/\//, '')), act('Let them again', async () => {
    await call('site.block', { origin: o, blocked: false })
    tip(`Agents may use ${URL.parse(o).host} again.`, 'Undo', () => call('site.block', { origin: o }).catch(e => tip(e.message)))
  }))))
  const claim = still(c => JSON.stringify(c), c => h('div', {}, h('p', { className: 'text', dir: 'auto' }, exact(c.resource.replace(/^https:\/\//, '').replace(/^login:/, 'Sign-in: '))),
    h('p', { className: 'from' }, h('span', { dir: 'auto' }, `${plain(who(c.owner)) === 'An agent' ? plain(c.owner) : plain(who(c.owner))} has it until ${when(c.expires)}${c.waiting.length ? `. Waiting for it: ${c.waiting.map(w => plain(who(w) === 'An agent' ? w : who(w))).join(', ')}` : ''}.`))))
  // What he keeps saying no to, by who asks. Muting only spares him the question: it is still a no.
  const KIND = { act: 'to send something', 'sign-in': 'to sign in', secret: 'for a secret', takeover: 'to take over a page' }
  const refusal = still(r => JSON.stringify([r, owner(r.thread).title]), r => h('div', { 'data-refused': `${r.thread} ${r.kind}` },
    h('p', { className: 'text', dir: 'auto' }, `${owner(r.thread).title} asked you ${KIND[r.kind] || r.kind}`),
    h('p', { className: 'from' }, h('span', {}, [r.count && `You said no ${r.count === 1 ? 'once' : `${r.count} times`}.`, r.muted && `Not asked now: each is a no.${r.suppressed ? ` ${count(r.suppressed, 'question')} kept from you.` : ''}`].filter(Boolean).join(' ')),
      act(r.muted ? 'Ask me again' : 'Stop asking me', async () => {
        d.refused = await call('login.mute', { thread: r.thread, kind: r.kind, muted: !r.muted })
        touch()
      }))))

  function draw(box) {
    if (!sum.isConnected) {
      box.append(sum, note, ...Object.values(parts))
      if (id && parts[id]) queueMicrotask(() => parts[id].scrollIntoView())
    }
    const today = new Date().setHours(0, 0, 0, 0) / 1000
    const out = d.receipts.filter(r => r.made >= today && r.state !== 'failed' && r.state !== 'not-sent' && r.state !== 'unknown')
    const went = out.length === 100 ? '100 things or more went out today.' : out.length ? `${count(out.length, 'thing')} went out today.` : 'Nothing went out today.'
    say(sum, d.unknown.length ? `${count(d.unknown.length, 'send')} may or may not have gone out.` : went)
    say(note, [d.unknown.length ? went : '', S.paused ? 'Everything is held, so nothing goes out now.' : ''].filter(Boolean).join(' '))
    note.hidden = !note.textContent
    const stands = allowed()
    none.hidden = stands.length > 0
    parts.need.hidden = !d.unknown.length
    parts.claims.hidden = !d.claims.length
    // Old noes of threads that are over tell him nothing.
    const said = d.refused.filter(r => r.muted || (r.count > 1 && owner(r.thread).go))
    parts.refused.hidden = !said.length
    keyed(need, d.unknown, r => r.id, waiting)
    keyed(may, stands, g => g.key, standing)
    keyed(blocked, d.sites, o => o, origin)
    keyed(claims, d.claims, c => c.resource, claim)
    keyed(refused, said, r => `${r.thread} ${r.kind}`, refusal)
    const shown = found || [...d.receipts, ...older]
    keyed(past, shown.slice(0, far), r => r.id, receipt)
    say(nothing, shown.length ? '' : found ? 'Nothing that was sent has this in it.' : 'Nothing has gone out yet.')
    more.hidden = !shown.length || (end && shown.length <= far)
  }

  const receipt = still(r => JSON.stringify([r.state, r.resolved, r.source, from(r), r.undo]), r => {
    const yes = h('p', { className: 'dim' })
    const box = h('details', { 'data-sent': r.id, ontoggle: async () => {
      if (!box.open || yes.textContent) return
      const a = await call('ask.get', { id: r.answer }).catch(() => null)
      const same = a && [...d.receipts, ...older].filter(x => x.answer === r.answer).length
      yes.textContent = `${STATE[r.state]?.(r) || ''}. ` + (a?.closed ? `You said yes at ${when(a.closed)}${same > 1 ? `, and to ${same - 1} more like it` : ''}.` : 'The question you answered is no longer kept.')
    } },
      h('summary', {}, h('span', { className: 'right' }, when(r.made)), h('span', { className: 'name', dir: 'auto' }, what(r)),
        h('span', { className: `from ${r.state === 'failed' || r.state === 'unknown' ? 'bad' : ''}`, dir: 'auto' }, [people(r).length ? `to ${plain(people(r).join(', '))}` : '', from(r), r.state === 'sent' && !r.resolved ? '' : STATE[r.state]?.(r)].filter(Boolean).join(' · '))),
      yes, undo(r), request(r).length ? facts(r) : h('p', { className: 'dim' }, 'Its contents are gone, because you had them forgotten.'),
      r.task && S.tasks.has(r.task) ? act('Open the task', () => page.go({ id: r.task })) : null)
    return box
  })

  begin(root, me, { scopes: ['asks', 'threads', 'tasks', 'routines', 'logins'], hears: m => (m.scope === 'asks' && (m.kind !== 'ask' || !m.now)) || m.kind === 'claim' || m.scope === 'routines' || m.scope === 'logins', load, draw })
  return { title: 'What agents may do' }
}
