// Who else reads his memory: agents in terminals and other apps, what they asked for, and his other computer. And the index they all search.
import { call } from '../link.js'
import { tip } from './composer.js'
import { ago, exact, h, keyed, line as plain } from './dom.js'
import { act, count, line, list, say, still, told } from './know.js'

const NAMES = { claude: 'Claude Code', codex: 'Codex', t3: 'T3 Code', '*': 'Every other agent' }
/** "claude-code:8a1f" and "claude:8a1f" are both Claude Code. A bare number of a session says nothing. */
const vendor = agent => (/^(?=.*[g-z])[a-z][a-z_]*(?=$|[:-])/i.exec(agent)?.[0].toLowerCase() || 'unknown')
const name = v => NAMES[v] || (v === 'unknown' ? 'An agent without a name' : plain(v))
const KINDS = [['facts', 'Facts'], ['notes', 'Notes'], ['history', 'Pages you read'], ['chats', 'Chats and questions']]
const past = at => (ago(at) === 'now' ? 'just now' : /\d (min|h|d)$/.test(ago(at)) ? `${ago(at)} ago` : ago(at))

export async function load() {
  const [scopes, audit, sync] = await Promise.all([call('memory.scope.list'), call('memory.audit', { limit: 500 }), call('memory.sync.status')])
  return { scopes, audit, sync }
}
const fold = (title, ...kids) => {
  const state = h('span', { className: 'right' })
  return { state, box: h('details', {}, h('summary', {}, h('span', { className: 'name' }, title), state), h('div', { className: 'inside' }, kids)) }
}

/** `again` loads the page anew. */
export function readers(again) {
  let d = null
  // ---- what each may read
  const rows = h('div')
  const asked = h('div')
  const none = h('p', { className: 'dim' })
  const row = still(r => JSON.stringify(r), r => h('div', { 'data-agent': r.agent }, h('p', { className: 'name' }, name(r.agent)),
    h('div', { className: 'may' }, KINDS.map(([kind, words]) => h('label', {}, h('input', { type: 'checkbox', checked: r[kind], onchange: async e => {
      const on = e.target.checked
      try {
        await call('memory.scope.set', { agent: r.agent, [kind]: on })
        tip(`${name(r.agent)} ${on ? 'may read' : 'gets none of'} your ${words.toLowerCase()} from now on.`)
      } catch (err) {
        e.target.checked = !on
        tip(err.message)
      }
    } }), words))),
    r.own && r.agent !== '*' ? h('p', { className: 'from' }, h('span', {}, 'Differs from every other agent.'), act('Same as the others', () => call('memory.scope.set', { agent: r.agent, reset: true }))) : null))
  const entry = still(a => a.id + past(a.at), a => h('div', {}, h('p', { className: 'text', dir: 'auto' }, a.query ? exact(a.query) : 'Everything that fits'),
    h('p', { className: 'from' }, h('span', {}, `${name(vendor(a.agent))}, ${past(a.at)}`), h('span', { className: a.allowed ? '' : 'bad' }, a.allowed ? (a.hits.length ? `got ${count(a.hits.length, 'thing')}` : 'got nothing') : 'refused'))))
  const agents = fold('What other agents may read', h('p', { className: 'dim' }, 'Agents in a terminal or another app can ask for your memory. With facts they also get those of the project whose folder they work in. Tasks here get what fits them.'), rows,
    h('details', { className: 'asked' }, h('summary', {}, 'What they asked for in the last 30 days'), none, asked))

  // ---- his other computer
  const away = h('div')
  const other = fold('The same memory on another computer', h('p', { className: 'dim' }, 'Facts, notes of routines and what is never recorded, as plain files in a folder that Git or Syncthing carries. Pages you read stay here.'), away)
  const run = async () => {
    const r = await call('memory.sync')
    const some = list([r.imported && `${r.imported} came in`, r.exported && `${r.exported} went out`, r.forgotten && `${r.forgotten} forgotten`])
    tip(r.conflicts.length ? `${count(r.conflicts.length, 'thing differs', 'things differ')} on both sides. Look below.` : some ? `${some}.` : 'Both sides are the same.')
    await again()
  }
  const FOLDER = line('~/Sync/bloodline', 'Use it', async path => {
    await call('memory.sync.set', { path })
    await run()
  }, { 'aria-label': 'Folder that is on both computers' })
  function drawSync({ path, last_sync, conflicts }) {
    say(other.state, !path ? 'Off' : conflicts.length ? `${conflicts.length} differ` : 'On')
    other.state.classList.toggle('bad', conflicts.length > 0)
    if (!path) return away.firstChild !== FOLDER && ((away._sign = null), away.replaceChildren(FOLDER))
    told(away, JSON.stringify([path, last_sync && past(last_sync), conflicts]),
      h('p', { className: 'text', dir: 'auto' }, exact(path)),
      h('p', { className: 'from' }, h('span', {}, last_sync ? `Compared ${past(last_sync)}, and each time bloodline starts.` : 'Not compared yet.'), act('Compare now', run), act('Stop', async () => {
        await call('memory.sync.set', { path: '' })
        tip('Off. The files in that folder stay as they are.', 'Undo', () => call('memory.sync.set', { path }).catch(e => tip(e.message)))
      })),
      conflicts.map(c => h('div', { className: 'it', tabIndex: -1 }, h('p', { className: 'name', dir: 'auto' }, c.kind === 'fact' ? 'A fact was changed on both' : c.kind === 'routine' ? 'Notes of a routine were changed on both' : plain(c.file)),
        c.local != null && h('dl', {}, h('dt', {}, 'Here'), h('dd', { dir: 'auto' }, exact(c.local)), h('dt', {}, 'There'), h('dd', { dir: 'auto' }, exact(c.remote))),
        h('p', { className: 'dim' }, c.kind === 'fact' ? 'Both are kept. Drop the one you don’t want, above.' : c.kind === 'syncthing' ? 'Syncthing kept both files. Look at them and delete one.' : 'Both are in the file, marked. Change it to what is right.'))))
  }

  return {
    nodes: [agents.box, other.box],
    draw(now) {
      d = now
      const all = Object.fromEntries(d.scopes.rules.map(r => [r.agent, { ...r, own: true }]))
      const base = all['*'] || { ...d.scopes.default, agent: '*' }
      const seen = [...new Set(d.audit.map(a => vendor(a.agent)))].filter(v => v !== 'unknown' && v !== 'task')
      const who = [...new Set(['claude', 'codex', ...seen, ...Object.keys(all).filter(a => a !== '*')]), '*']
      keyed(rows, who.map(v => all[v] || { ...base, agent: v, own: false }), r => r.agent, row)
      say(agents.state, `${KINDS.filter(([k]) => base[k]).map(([, w]) => w).join(', ') || 'Nothing'}${who.some(v => all[v] && v !== '*') ? ', some more or less' : ''}`)
      const out = d.audit.slice(0, 100)
      say(none, out.length ? '' : 'Nobody has asked.')
      keyed(asked, out, a => a.id, entry)
      drawSync(d.sync)
    },
  }
}
