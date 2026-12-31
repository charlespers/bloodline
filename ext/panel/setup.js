// What is set up and what isn't, one row each. A row says how it stands, and opens to what can be done about it.
import { call, maybe } from '../link.js'
import { keep, page } from './commands.js'
import { tip } from './composer.js'
import { ago, h, line as plain } from './dom.js'
import { act, begin, copy, count, line, list, say, told } from './know.js'
import phone from './phone.js'
import { check, disconnect, offers, ready, usage, used } from './plans.js'
import { row } from './list.js'
import signins from './signins.js'
import { S, touch } from './state.js'
import * as terminal from './terminals.js'

// ---- his plans
const plans = {
  title: 'Plans',
  state: () => (S.engines ? (ready().length ? list(ready().map(e => plain(e.name))) : 'None connected') : ''),
  bad: () => S.engines && !ready().length,
  draw(box) {
    const all = [
      ...ready().map(e => ({ title: plain(e.name), right: e.enabled ? 'Disconnect' : '', small: [used(e) ? 'New tasks use it' : 'Connected', usage(e)].filter(Boolean).join(', '), className: 'plan', disabled: !e.enabled, onclick: () => disconnect(e) })),
      ...offers().map(({ id, run, off, ...x }) => ({ ...x, className: 'plan', disabled: !!off, onclick: run })),
    ]
    told(box, JSON.stringify(all), all.map(x => row({ ...x, sign: '' })), h('div', { className: 'acts' }, act('Look again', check, { kind: 'btn' })))
  },
}

// ---- agents in his terminals
const terminals = {
  title: 'Agents in a terminal',
  load: terminal.load,
  state: d => ({ none: 'None on this computer', fine: 'Show here', old: 'To renew', missing: 'Not shown here' })[d.state],
  todo: d => d.state === 'missing' || d.state === 'old',
  draw(box, d) {
    const names = list(d.names)
    const after = terminal.words(d)
    told(box, JSON.stringify([d, after]),
      h('p', { className: 'dim' }, 'Connect coding tools to the browser. Review the changes in a terminal: bloodline setup agents. ', act('Copy command', () => copy('bloodline setup agents', 'Copied. Run it in a terminal.'))),
      h('p', { className: after ? 'text' : 'dim' }, after || (d.state === 'none' ? 'Claude Code and Codex would show here, with what they do and what they ask.'
        : d.state === 'fine' ? `${names} show here: what they do, and what they ask. A page can be handed to them with Alt+Shift+H.`
          : d.state === 'old' ? `${names} show here, but from an older version. Without the new one an idle agent doesn’t start on a page you hand it.`
            : `See what ${names} do in your terminals, answer their questions here, and hand them a page. This adds a hook to their settings, and nothing else in them changes.`)),
      terminals.todo(d) && act(d.state === 'old' ? 'Renew it' : 'Show them here', () => terminal.add().then(terminals.again), { kind: 'btn' }))
  },
}

// ---- T3 Code
const T3 = port => `t3 auth session issue --scope orchestration:read --scope orchestration:operate --label bloodline --token-only | secret-tool store --label=Bloodline service bloodline-t3 port ${port}`
const steps = port => h('p', { className: 'dim' }, 'Once, in a terminal, it needs a session of its own. ', act('Copy the command', () => copy(T3(port), 'Copied. Run it in a terminal, then connect.')))
const t3 = {
  title: 'T3 Code',
  load: () => maybe('t3.status'),
  state: d => (!d || d.state === 'off' || !d.port ? 'Not connected' : d.state === 'connected' ? 'Connected' : d.state === 'read-only' ? 'Connected, for reading only' : d.state === 'changing' ? 'Connecting' : 'No connection'),
  bad: d => !!d?.port && d.state === 'offline',
  draw(box, d) {
    const { port, state, why } = d
    const off = state === 'off' || !port
    const words = off ? 'When it is connected, its threads and questions show here too.' : state === 'connected' ? `On port ${port}. Its threads and questions show here.` : state === 'changing' ? 'One moment.' : `Port ${port}. ${why}`
    told(box, JSON.stringify(d), h('p', { className: state === 'offline' ? 'text' : 'dim' }, words),
      !off && state !== 'connected' && state !== 'changing' && steps(port),
      off ? [line('3773', 'Connect', async text => {
        if (!/^\d{1,5}$/.test(text) || +text < 1 || +text > 65535) throw new Error('Give the port T3 Code runs on. Usually it is 3773.')
        await call('t3.connect', { port: +text })
      }, { value: '3773', 'aria-label': 'Port of T3 Code', inputmode: 'numeric' }), steps(3773)]
        : act('Disconnect', () => call('t3.connect', { port: 0 }), { kind: 'btn' }))
  },
}

// ---- his Chrome
const profiles = {
  title: 'Profiles',
  load: async () => ({ all: (await maybe('desk.profiles')) || [], mine: (await chrome.storage.local.get('profile')).profile, keys: await chrome.commands.getAll() }),
  state: d => list([S.away ? 'Kept from agents' : 'Pages go only when attached', d.all.length > 1 && count(d.all.length, 'profile')]),
  draw(box, d) {
    let sure = false
    const set = (p, allowed) => async () => {
      if (p.id === d.mine && !allowed && !sure) {
        sure = true
        throw new Error('This is the profile you are in. It goes blank, and only a terminal brings it back: bloodline profiles allow. Press Stop again to do it.')
      }
      await call('desk.profile', { id: p.id, allowed })
      await profiles.again()
    }
    const unset = d.keys.filter(k => !k.shortcut && ['_execute_action', 'find', 'new', 'deck'].includes(k.name)).map(k => ({ _execute_action: 'the panel', find: 'Find', new: 'a new task', deck: 'the questions' })[k.name])
    told(box, JSON.stringify([d, S.away, d.all.map(p => ago(p.seen))]),
      h('p', { className: 'from' }, h('span', {}, S.away ? 'Agents get none of your open pages.' : 'Agents get a page of yours only when you attach it.'), act(S.away ? 'Let them again' : 'Keep all my pages to myself', keep)),
      h('p', { className: 'from' }, h('span', {}, unset.length ? `No key is set for ${list(unset)}.` : 'All keys are set.'), act('Change keys', () => chrome.tabs.create({ url: 'chrome://extensions/shortcuts' }))),
      d.all.map(p => h('p', { className: 'from', 'data-profile': p.id }, h('span', {}, `${p.id === d.mine ? 'This profile' : 'Another profile'}, first seen ${new Date(p.first * 1000).toLocaleDateString([], { day: 'numeric', month: 'short' })}, ${p.open ? 'open now' : `last seen ${ago(p.seen) === 'now' ? 'just now' : `${ago(p.seen)} ago`}`}. ${p.allowed ? 'Shows your tasks.' : 'Sees nothing.'}`), p.allowed ? act('Stop', set(p, false)) : act('Allow', set(p, true)))))
  },
}

// ---- a browser of its own
const browser = {
  title: 'Bloodline browser',
  state: () => 'Separate profile',
  draw(box) {
    told(box, '', h('p', { className: 'dim' }, 'A browser of its own with this panel in it. Choose a profile on the first start or start empty.'),
      h('div', { className: 'acts' }, act('Open it', () => call('desk.browser'), { kind: 'btn' }),
        act('Move to Bloodline', () => page.screen('move'))))
  },
}

// ---- the parts on this computer, as `bloodline doctor` tests them
const NAMES = { 'blood-browser': 'Blood Browser', chrome: 'Browser for agents', 'browser program': 'Bloodline browser', config: 'Settings file', state: 'Where everything is kept', panel: 'This panel', link: 'Its way to bloodline', key: 'Keys of the desktop', bar: 'The bar', links: 'Links from other apps', browser: 'Bloodline in the launcher', desktop: 'Its key and place on the desktop', answer: 'Bloodline answers', profile: 'The panel has called', 'system check': 'Your password before a yes', private: 'Private questions offline' }
// These stand in rows of their own, or say nothing to him here.
const ELSEWHERE = /^(agents|sign-ins|outside encryption|keyring|screen|manager|same user|key: .*)$/
const parts = d => d.filter(c => !ELSEWHERE.test(c.name))
const computer = {
  title: 'This computer',
  load: () => call('desk.doctor'),
  state: d => {
    const [n, off] = ['broken', 'not'].map(s => parts(d).filter(c => c.state === s).length)
    return n ? `${count(n, 'part needs', 'parts need')} mending` : off ? `Works, ${off} not set up` : 'Every part works'
  },
  bad: d => parts(d).some(c => c.state === 'broken'),
  draw(box, d) {
    const rank = c => ['broken', 'not', 'fine'].indexOf(c.state)
    told(box, JSON.stringify(d), parts(d).sort((a, b) => rank(a) - rank(b)).map(c => h('div', { className: 'it', tabIndex: -1, 'data-check': c.name },
      h('p', { className: 'from' }, h('span', { className: 'name' }, NAMES[c.name] || plain(c.name)), h('span', { className: c.state === 'broken' ? 'bad' : '' }, { fine: 'Works', not: 'Not set up', broken: 'Broken' }[c.state])),
      h('p', { className: 'dim', dir: 'auto' }, plain(c.name === 'panel' && c.mend ? 'Chrome doesn’t install it by itself yet.' : c.text)),
      c.mend && c.state !== 'fine' && act(c.mend === 'here' ? 'Mend it' : 'Mend it, with your password', async () => {
        await call('desk.mend', { name: c.name })
        await computer.again()
        tip(c.mend === 'here' ? 'Mended.' : 'A terminal has asked for your password. This looks again once you are back.')
      }, { kind: 'btn' }))))
  },
}

const ROWS = { plans, terminals, signins, browser, phone, t3, profiles, computer }
export function open(root, id, me) {
  const got = {}
  const wrong = {}
  const nodes = {}
  const sum = h('p', { className: 'sum' })
  const asked = {} // the daemon may answer the later of two questions first
  async function get(key) {
    const mine = (asked[key] = (asked[key] || 0) + 1)
    let [now, why] = [null, '']
    try {
      now = (await ROWS[key].load?.()) ?? true
    } catch (e) {
      if (e.code === 'off') return
      why = e.message
    }
    if (mine !== asked[key]) return
    wrong[key] = why
    if (now) got[key] = now
    touch()
  }
  for (const key of Object.keys(ROWS)) {
    ROWS[key].again = () => get(key)
    const state = h('span', { className: 'right' })
    const body = h('div', { className: 'inside' })
    nodes[key] = { state, body, box: h('details', { 'data-row': key, open: key === id, ontoggle: touch }, h('summary', {}, h('span', { className: 'name' }, ROWS[key].title), state), body) }
  }
  function draw(box) {
    if (!sum.isConnected) {
      box.classList.add('setup')
      box.append(sum, ...Object.values(nodes).map(n => n.box))
      if (id && nodes[id]) queueMicrotask(() => (nodes[id].box.scrollIntoView(), nodes[id].box.firstChild.focus()))
    }
    let [bad, todo] = [0, 0]
    for (const [key, { state, body, box }] of Object.entries(nodes)) {
      const [r, d] = [ROWS[key], got[key]]
      const off = wrong[key] || (d && r.bad?.(d))
      bad += !!off
      todo += !off && !!(d && r.todo?.(d))
      say(state, wrong[key] ? 'Can’t be read' : d ? r.state(d) : 'Looking')
      state.classList.toggle('bad', !!off)
      if (!box.open) continue
      if (wrong[key]) told(body, wrong[key], h('p', { className: 'bad' }, plain(wrong[key])))
      else if (d) r.draw(body, d)
    }
    say(sum, [bad && `${count(bad, 'thing needs', 'things need')} you.`, todo && `${todo === 1 ? 'One' : 'Two'} ${bad ? 'more ' : ''}${todo === 1 ? 'thing isn’t' : 'things aren’t'} set up yet, with one press each.`].filter(Boolean).join(' ') || 'Nothing here needs you.')
  }
  // The first line stands at once. What takes longer to look at comes by itself.
  begin(root, me, { scopes: ['logins', 'reach', 't3', 'desk', 'engines'], hears: m => /^(logins|reach|t3|engines)$/.test(m.scope) || /^(profile|t3)$/.test(m.kind), load: async () => void Object.keys(ROWS).filter(k => k !== 'computer' || !got.computer).forEach(get), draw })
  const back = () => document.visibilityState === 'visible' && S.on && (get('computer'), get('phone'))
  addEventListener('focus', back)
  const end = me.end
  return { title: 'Set up', end: () => (removeEventListener('focus', back), end()) }
}
