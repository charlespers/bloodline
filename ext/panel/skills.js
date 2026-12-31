// Written instructions that he or an agent can call on by name: what each does and where, read, changed, brought in, proposed.
import { call } from '../link.js'
import { tip } from './composer.js'
import { ago, exact, h, keyed, line as plain } from './dom.js'
import * as drafts from './drafts.js'
import { act, begin, count, diff, list, part, say, still } from './know.js'
import { row } from './list.js'
import { touch, who } from './state.js'

const FROM = { bloodline: 'yours', claude: 'Claude Code', codex: 'Codex', agents: 'shared by your agents' }
const EMPTY = '---\nname: \ndescription: \n---\n\n'
const where = s => (s.sites.length ? `On ${list(s.sites.map(plain))}` : 'Anywhere you name it')
const name = raw => raw.match(/^name:[ \t]*(.*)$/m)?.[1].trim().replace(/^(['"])(.*)\1$/, '$2') || ''

export function open(root, id, me) {
  let all = []
  let waits = []
  let typed = ''
  // One of: the list, a skill, writing one, bringing one in.
  let view = id ? { at: 'one', slug: id } : { at: 'list' }
  let drawn = null

  const load = async () => {
    ;[all, waits] = await Promise.all([call('skill.list'), call('skill.proposals')])
  }
  const go = next => {
    view = next
    root.scrollTop = 0
    touch()
  }
  const home = () => go({ at: 'list' })

  // ---- the list
  const sum = h('p', { className: 'sum' })
  const proposed = h('div')
  const rows = h('div')
  const nothing = h('p', { className: 'dim' })
  const inbox = part('Proposed by agents', null, proposed)
  const seek = h('input', { className: 'own', type: 'search', placeholder: 'Find a skill', 'aria-label': 'Find a skill', oninput: () => ((typed = seek.value.toLowerCase()), touch()) })
  const main = h('div', {}, sum, h('p', { className: 'dim' }, 'Written instructions. Put one in a message with $ and its name. A page can never start one.'), inbox,
    h('div', { className: 'acts' }, act('Write one', () => go({ at: 'write', slug: null }), { kind: 'btn' }), act('Bring one in', () => go({ at: 'install' }), { kind: 'btn' })), seek, rows, nothing)
  const skill = still(s => JSON.stringify(s), s => h('div', { 'data-skill': s.slug }, row({ 'aria-label': `${plain(s.name)}. ${plain(s.description)}`, title: plain(s.name), right: FROM[s.source] || s.source, small: `${plain(s.description)}${s.sites.length ? ` (${where(s)})` : ''}`, onclick: () => go({ at: 'one', slug: s.slug }) })))
  const proposal = still(p => p.id, p => h('div', { 'data-proposal': p.id },
    h('p', { className: 'name', dir: 'auto' }, all.some(s => s.slug === p.slug) ? 'Change ' : 'New: ', exact(p.name)),
    h('p', { className: 'from' }, h('span', {}, `From ${plain(FROM[p.source] || who(p.source)).replace(/^An /, 'an ')}, ${ago(p.made)}. ${where(p)}.${p.tools.length ? ` May use ${list(p.tools.map(plain))}.` : ''}`)),
    diff(p.diff),
    h('div', { className: 'acts' }, act('Keep', async () => {
      await call('skill.accept', { id: p.id }).finally(me.load)
      tip(`${plain(p.name)} is kept.`)
    }, { kind: 'btn' }), act('Discard', () => call('skill.reject', { id: p.id }).finally(me.load), { kind: 'btn' }))))

  // ---- one of them, to read
  const about = s => [
    h('p', { className: 'text', dir: 'auto' }, exact(s.description)),
    h('p', { className: 'dim', dir: 'auto' }, `${where(s)}.${s.tools.length ? ` May use ${list(s.tools.map(plain))}.` : ''}${s.read_only ? ' Changes nothing.' : ''}`),
  ]
  async function one(slug) {
    const s = await call('skill.get', { name: slug })
    return [h('p', { className: 'sum', dir: 'auto' }, exact(s.name)), ...about(s), h('pre', { tabIndex: 0, 'aria-label': 'The instructions' }, exact(s.body)),
      h('p', { className: 'dim', dir: 'auto' }, exact(s.path)),
      h('div', { className: 'acts' }, act('Edit', () => go({ at: 'write', slug: s.slug }), { kind: 'btn' }), act('All skills', home, { kind: 'btn' }))]
  }

  // ---- writing
  async function writing(slug) {
    const now = slug ? await call('skill.get', { name: slug }) : null
    const place = 'skill:' + (slug || 'new')
    const left = drafts.now(place).text
    const box = h('textarea', { className: 'own raw', value: left || now?.raw || EMPTY, 'aria-label': 'The skill', spellcheck: false, dir: 'auto', oninput: () => {
      drafts.write(place, box.value)
      after.replaceChildren()
    } })
    const after = h('div', { 'aria-live': 'polite' })
    const look = () => call('skill.validate', { slug: slug || name(box.value), raw: box.value })
    const show = (v, before) => {
      const same = now ? !v.diff : false
      after.replaceChildren(...[
        before && h('p', { className: 'bad' }, before),
        ...v.errors.map(e => h('p', { className: 'bad' }, e)),
        ...v.warnings.map(w => h('p', { className: 'bad' }, w)),
        v.valid && (same ? h('p', { className: 'dim' }, 'Nothing is changed yet.') : v.diff ? [h('p', {}, slug ? 'This changes:' : `There is a skill with this name. This changes it:`), diff(v.diff)] : [h('p', {}, 'New:'), ...about(v.skill)]),
        v.valid && now && now.source !== 'bloodline' && !same ? h('p', { className: 'dim' }, `The one from ${FROM[now.source]} stays as it is. Yours is used here instead of it.`) : null,
        v.valid && !same ? h('div', { className: 'acts' }, act('Keep', () => keep(v), { kind: 'btn go' }), act('Go on writing', () => (after.replaceChildren(), box.focus()), { kind: 'btn' })) : null,
      ].flat().filter(Boolean))
      after.scrollIntoView({ block: 'nearest' })
    }
    const keep = async shown => {
      // An agent's change may have been kept since he looked.
      const v = await look()
      if (!v.valid || v.diff !== shown.diff) return show(v, 'It is different now from what you looked at. Look again.')
      const s = await call('skill.put', { slug: v.slug, raw: box.value })
      drafts.write(place, '')
      tip(`${plain(s.name)} is kept.`)
      await me.load()
      go({ at: 'one', slug: s.slug })
    }
    if (!slug && !left) box.setSelectionRange(10, 10) // after "name: "
    return [h('p', { className: 'sum' }, slug ? `Edit ${plain(now.name)}` : 'A new skill'),
      left ? h('p', { className: 'dim' }, 'You had begun this. ', act('Start again', () => (drafts.write(place, ''), (drawn = null), touch()))) : null,
      h('p', { className: 'dim' }, 'The lines between --- say what it is: name, description, and if you like sites: [shop.example].'),
      box, h('div', { className: 'acts' }, act('See what changes', () => look().then(v => show(v)), { kind: 'btn' }), act('All skills', home, { kind: 'btn' })), after]
  }

  // ---- bringing one in
  function install() {
    const from = h('input', { className: 'own', placeholder: '~/Downloads/skill or https://…', 'aria-label': 'A folder or a Git address', autocomplete: 'off', spellcheck: false, onkeydown: e => e.key === 'Enter' && (e.preventDefault(), fetch_.click()), oninput: () => after.replaceChildren() })
    const which = h('input', { className: 'own', placeholder: 'Name of the one you want', 'aria-label': 'Which skill', hidden: true, onkeydown: e => e.key === 'Enter' && (e.preventDefault(), fetch_.click()) })
    const after = h('div', { 'aria-live': 'polite' })
    const arg = () => ({ source: from.value.trim(), ...(!which.hidden && which.value.trim() && { slug: which.value.trim() }) })
    async function look(before) {
      if (!from.value.trim()) return from.focus()
      after.replaceChildren(h('p', { className: 'dim' }, 'Fetching it. Nothing is installed yet.'))
      let v
      try {
        v = await call('skill.install', { ...arg(), look: true })
      } catch (e) {
        if (/several skills/.test(e.message)) which.hidden = false
        after.replaceChildren(h('p', { className: 'bad' }, e.message))
        return which.hidden || which.focus()
      }
      const s = v.skill
      const warn = [
        before, ...v.warnings,
        v.files.length && `It brings ${count(v.files.length, 'more file')}. Agents may be told to run them, so look at them first.`,
        s.tools.length && `It may use ${list(s.tools.map(plain))}.`,
        v.exists && 'You have a skill with this name. This one takes its place.',
      ].filter(Boolean)
      after.replaceChildren(...[
        h('p', { className: 'name', dir: 'auto' }, exact(s.name)),
        warn.length ? warn.map(w => h('p', { className: 'bad' }, w)) : h('p', { className: 'dim' }, 'Nothing stands out. Read it all the same: agents will follow it.'),
        ...about(s),
        v.files.length ? h('details', {}, h('summary', {}, 'The files'), h('ul', {}, v.files.map(f => h('li', { dir: 'auto' }, exact(f))))) : null,
        v.diff ? [h('p', {}, 'What changes in yours:'), diff(v.diff)] : h('pre', { tabIndex: 0, 'aria-label': 'The instructions' }, exact(s.body)),
        h('div', { className: 'acts' }, act('Install', async () => {
          try {
            await call('skill.install', { ...arg(), review: v.review, ...(v.exists && { overwrite: true }) })
          } catch (e) {
            if (e.code !== 'stale') throw e
            return look(e.message)
          }
          tip(`${plain(s.name)} is installed.`)
          await me.load()
          go({ at: 'one', slug: v.slug })
        }, { kind: 'btn go' }), act('Leave it', home, { kind: 'btn' })),
      ].flat().filter(Boolean))
    }
    const fetch_ = act('Look at it', () => look(), { kind: 'btn' })
    return [h('p', { className: 'sum' }, 'Bring a skill in'), h('p', { className: 'dim' }, 'From a folder, or an address Git can fetch. You see all of it before anything is installed.'), h('div', { className: 'line' }, from, fetch_), which, h('div', { className: 'acts' }, act('All skills', home, { kind: 'btn' })), after]
  }

  function draw(box) {
    if (drawn !== view) {
      const mine = (drawn = view)
      const put = (...nodes) => {
        if (drawn !== mine) return
        box.replaceChildren(...nodes.filter(Boolean))
        if (/write|install/.test(view.at)) box.querySelector('.own')?.focus({ preventScroll: true })
      }
      if (view.at === 'list') put(main)
      else if (view.at === 'install') put(...install())
      else (view.at === 'one' ? one(view.slug) : writing(view.slug)).then(all => put(...all), e => put(h('p', {}, e.message), h('div', { className: 'acts' }, act('All skills', home, { kind: 'btn' }))))
    }
    if (view.at !== 'list') return
    say(sum, waits.length ? `${count(waits.length, 'skill')} proposed, ${all.length} here.` : all.length ? `${count(all.length, 'skill')}.` : 'No skills yet.')
    inbox.hidden = !waits.length
    seek.hidden = all.length < 9 && !typed
    keyed(proposed, waits, p => p.id, proposal)
    const found = all.filter(s => `${s.name} ${s.slug} ${s.description} ${s.sites.join(' ')}`.toLowerCase().includes(typed)).sort((a, b) => a.name.localeCompare(b.name))
    keyed(rows, found, s => s.slug, skill)
    say(nothing, typed && !found.length ? 'No skill has this in it.' : '')
  }
  begin(root, me, { hears: m => m.scope === 'skills' || (m.scope === 'asks' && m.kind === 'ask' && waits.some(p => p.ask_id === m.id)), load, draw })
  return { back: () => view.at !== 'list' && (home(), true) }
}
