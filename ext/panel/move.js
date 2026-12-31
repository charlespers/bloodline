import { call, onChange } from '../link.js'
import { h, line } from './dom.js'
import { act, begin } from './know.js'
import { touch } from './state.js'

let progress
onChange(m => { if (m.scope === 'desk' && m.live?.moving) progress?.(m.live.moving) })
const move = (action, profile, revision) => call('desk.move', { action, profile, revision })
const label = p => [p.app, line(p.name), p.path.split('/').pop()].join(' · ')
const dim = words => h('p', { className: 'dim' }, words)
const main = (text, run) => act(text, run, { kind: 'btn go' })
const summary = ({ counts, notes, extensions }) => [
  Object.entries(counts).map(([name, n]) => h('div', { className: 'it' },
    h('p', { className: 'from' }, h('span', {}, name), h('strong', { className: 'name' }, n.toLocaleString())))),
  notes.map(dim),
  extensions && dim('Add extensions yourself after the move.'),
]

export function open(root, id, me) {
  const welcome = id?.startsWith('welcome:')
  const url = welcome && id.slice(8) || undefined
  const picker = h('select', { 'aria-label': 'Browser and profile', onchange: () => run('preview') })
  const body = h('section')
  const note = h('p', { role: 'status' })
  const busy = h('progress', { 'aria-label': 'Moving' })
  const skip = act('Start empty', () => run('skip'))
  const previous = h('p', { className: 'text' })
  const choose = h('div', {}, previous, h('p', { className: 'sum' }, 'Where are you moving from?'),
    dim('Your old browser can stay open. Nothing there will change.'), picker)
  let state, shown, next, working
  function show(...nodes) {
    next = nodes
    touch()
  }
  async function launch() {
    await call('desk.browser', { url, review: state.tabs })
    if (welcome) {
      const here = await chrome.tabs.getCurrent()
      if (here) await chrome.tabs.remove(here.id)
    }
  }
  function result(r) {
    const review = id === 'review:' && state.tabs
    show(review && reviewTabs(state.revision), !welcome && !review && changes(state.changes, me, state.revision), h('p', { className: 'sum' }, r?.source ? 'What came over' : 'Your browser is ready'),
      r?.source && dim(label(r.source)), r && summary(r),
      url && h('p', { className: 'text' }, 'Continue to ' + line(url)),
      !review && !state.changes?.pending && h('div', { className: 'acts' }, main(state.tabs ? 'Review tabs in Bloodline browser' : 'Open Bloodline browser', launch)),
      r?.extensions && extensionList(r.extensions))
  }
  async function run(action) {
    if (working) return
    working = true
    picker.disabled = true
    const preview = action === 'preview'
    const status = part => { note.textContent = (preview ? 'Counting' : 'Bringing over') + ' ' + part.toLowerCase() + '…' }
    progress = status
    status('your files')
    show(note, busy)
    try {
      const r = await move(action, action === 'skip' ? undefined : picker.value)
      if (preview) show(h('h2', {}, 'What will come over'), summary(r),
        h('div', { className: 'acts' }, main('Bring it over', () => run('bring')), skip))
      else {
        state = await move()
        result(r)
      }
    } catch (e) {
      show(h('p', { className: 'bad it', role: 'alert' }, line(e.message)),
        h('div', { className: 'acts' }, act('Check again', () => me.load()), skip))
    } finally {
      working = picker.disabled = false
      progress = null
    }
  }
  begin(root, me, {
    async load() {
      state = await move()
      if (state.installed) return result(state.result)
      const aside = state.changes?.last?.aside
      previous.textContent = aside ? 'Move undone. Your browser, including later changes, is set aside in ' + line(aside) : ''
      picker.replaceChildren(...state.profiles.map(p => h('option', { value: p.path }, label(p))))
      if (picker.length) run('preview')
      else show(dim('No browser profile found. Open your old browser once, then check again.'),
        h('div', { className: 'acts' }, main('Start empty', () => run('skip')), act('Check again', () => me.load())))
    },
    draw(box) {
      if (!body.isConnected) box.append(choose, body)
      choose.hidden = state.installed
      picker.hidden = !picker.length
      if (next !== shown) body.replaceChildren(...(shown = next).flat(Infinity).filter(Boolean))
    },
    over() { progress = null },
  })
}

function reviewTabs(revision) {
  const box = h('section')
  const forget = async () => {
    await move('forgetTabs', undefined, revision)
    box.replaceChildren(dim('The saved list was removed.'))
  }
  async function load() {
    const tabs = await move('tabs', undefined, revision)
    if (!tabs.length) return
    const list = h('ol', {}, tabs.map(({ url, group }) => h('li', {},
      group && h('strong', {}, line(group.style?.name) || 'Group', ' · '), line(url))))
    const open = async () => {
      // A second review page may already have dismissed this list.
      await move('forgetTabs', undefined, revision)
      const groups = new Map()
      for (const { url, group } of tabs) {
        if (!['http:', 'https:'].includes(new URL(url).protocol)) throw Error('Not a web address.')
        const tab = await chrome.tabs.create({ active: false, url })
        if (!group) continue
        if (!groups.has(group.id)) groups.set(group.id, { style: group.style, tabIds: [] })
        groups.get(group.id).tabIds.push(tab.id)
      }
      for (const { style, tabIds } of groups.values()) {
        const g = await chrome.tabs.group({ tabIds })
        const colors = ['grey', 'blue', 'red', 'yellow', 'green', 'pink', 'purple', 'cyan', 'orange']
        await chrome.tabGroups.update(g, { title: line(style?.name), color: colors[style?.color] || 'grey' })
      }
      box.replaceChildren(dim('Tabs opened in the background.'))
    }
    box.append(h('p', { className: 'sum' }, 'Open these pages?'),
      dim('They will load on your accounts. A page can send data when it opens.'), list,
      h('div', { className: 'acts' }, main('Open tabs and groups', open), act('Forget this list', forget)))
  }
  load().catch(e => box.replaceChildren(dim(line(e.message))))
  return box
}

function extensionList(n) {
  const box = h('section', {}, h('h2', {}, 'Extensions · ' + n))
  move('extensions').then(items => {
    for (const { id, name, icon, store, status } of items) {
      const img = icon ? h('img', { alt: '', width: 24, height: 24 }) : h('span', { className: 'dim' }, '◇')
      if (icon) {
        const url = URL.createObjectURL(new Blob([Uint8Array.fromBase64(icon)], { type: 'image/png' }))
        img.onload = img.onerror = () => URL.revokeObjectURL(url)
        img.src = url
      }
      const link = store && /^[a-p]{32}$/.test(id) && act('Open store', () =>
        call('desk.browser', { url: 'https://chromewebstore.google.com/detail/' + id }))
      box.append(h('div', { className: 'it' },
        h('div', { className: 'line' }, img, h('span', { className: 'name' }, line(name))),
        h('p', { className: 'from' }, h('span', {}, status), link || 'Not from the store')))
    }
  }).catch(e => box.append(dim(line(e.message))))
  return box
}

function changes({ last, pending, refresh, undo }, me, revision) {
  const box = h('section')
  const ask = async action => {
    await move(action, undefined, revision)
    await me.load()
  }
  if (pending) {
    const what = { again: 'Bring in newer sign-ins', undoAgain: 'Undo the last update', undo: 'Undo the whole move' }
    box.append(h('p', { className: 'sum' }, what[pending]),
      dim('Quit Bloodline browser and start it again to finish. Your old browser can stay open.'),
      h('div', { className: 'acts' }, act('Cancel', () => ask('cancel'), { kind: 'btn' })))
    return box
  }
  if (last?.error) box.append(h('p', { className: 'bad' }, line(last.error)))
  if (last?.changed != null) box.append(h('p', { role: 'status' },
    last.undone ? 'Last update undone. Cookies restored or removed: ' + last.changed
      : last.changed ? 'Newer sign-in cookies brought over: ' + last.changed : 'No newer sign-in cookies found.'))
  if (refresh) box.append(dim('Bring in only newer sign-in cookies from the same profile. Passwords, site storage and bookmarks stay as they are.'),
    h('div', { className: 'acts' }, main('Bring in again', () => ask('again')),
      undo && act('Undo last update', () => ask('undoAgain'))))
  box.append(h('details', { className: 'it' }, h('summary', {}, 'Undo the whole move'),
    dim('This sets the entire browser folder aside, including anything you added here. You will start again with an empty browser or choose another profile.'),
    act('Set aside and start over', () => ask('undo'), { kind: 'btn' })))
  return box
}
