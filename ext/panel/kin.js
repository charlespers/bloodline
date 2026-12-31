// One profile per choice. Counts arrive separately so a busy browser can't hide the others.
import { call } from '../link.js'
import { h, exact, line } from './dom.js'
import { count } from './know.js'

export async function choose(change) {
  const all = await call('history.chrome')
  const box = h('div', { role: 'radiogroup', 'aria-label': 'Browser and profile' })
  if (!all.length) {
    box.append(h('p', { className: 'dim' }, 'No browser profiles found. Open your browser and visit a site first.'))
    return box
  }
  const group = crypto.randomUUID()
  const show = p => change(p.path, p.sites || [], p.error ?? (p.sites ? '' : 'Counting sites…'), p.title)
  for (const p of all) {
    const same = all.some(q => q !== p && q.app === p.app && line(q.name) === line(p.name))
    p.title = [p.app, p.name, same && p.path.split('/').pop()].filter(Boolean).join(' · ')
    p.note = h('span', { className: 'dim' }, 'Counting…')
    p.input = h('input', { type: 'radio', name: group, checked: p === all[0], onchange: () => show(p) })
    box.append(h('label', { className: 'from' }, h('span', { className: 'name', dir: 'auto' }, p.input, ' ', exact(p.title)), p.note))
  }
  show(all[0])
  async function load(p) {
    try {
      const result = await call('login.chrome', { profile: p.path })
      if (result.profile !== p.path) throw new Error('Choose the profile again.')
      p.sites = result.sites
      p.note.textContent = count(p.sites.length, 'site')
    } catch (e) {
      p.error = e.message
      p.note.textContent = 'Unavailable'
    }
    if (p.input.checked) show(p)
  }
  // Serialize the private database copies, and stop if he leaves.
  const next = async () => {
    for (const p of all) {
      await load(p)
      if (!box.isConnected) break
    }
  }
  next()
  return box
}
