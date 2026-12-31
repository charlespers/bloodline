// The page an agent works on in its own browser, small beside its task, as it changes. Everything else is on the page of wall.js.
import { call, onChange, onState, unwatch, watch } from '../link.js'
import { page } from './commands.js'
import { address, h, line } from './dom.js'
import { keyOf } from './state.js'

const WHY = { none: 'It has no page open now. The picture comes when it opens one.' }
let now = null // the one that is shown
const seen = () => document.visibilityState === 'visible'

/** To the large one, and with `take` the page is his as soon as it is there. */
export const large = async (task, take) => page.screen('wall', (await keyOf(task)) + (take ? '!' : ''))

async function start(me) {
  if (!seen()) return
  try {
    const key = await keyOf(me.task)
    if (now !== me) return
    me.scope = 'wall-open:' + key
    await watch(me.scope)
    await call('wall.look', { open: key })
  } catch (e) {
    if (now === me) me.say(line(e.message))
  }
}
/** `closed` is called when he has had enough. */
export function open(root, task, closed) {
  end()
  const img = h('img', { alt: 'The page it is on', hidden: true })
  const words = h('span', { role: 'status', dir: 'auto' }, 'Looking for its page')
  const take = h('button', { type: 'button', hidden: true, onclick: () => large(task, true).catch(e => me.say(line(e.message))) }, 'Take over')
  const node = h('figure', { className: 'look' }, img, h('figcaption', {}, words, take, h('button', { type: 'button', 'aria-label': 'Stop watching', title: 'Stop watching (Alt+W)', onclick: () => (end(), closed()) }, '×')))
  const me = (now = {
    task, node, scope: null, say: text => (words.textContent = text),
    see({ picture, url, why }) {
      if (why) {
        me.say(WHY[why] || line(why))
        img.hidden = take.hidden = true
      }
      if (!picture) return
      const old = img.src
      img.src = URL.createObjectURL(new Blob([Uint8Array.fromBase64(picture)], { type: 'image/jpeg' }))
      if (old) URL.revokeObjectURL(old)
      img.hidden = take.hidden = false
      me.say(address(url)?.host || 'An empty page')
    },
  })
  root.append(node)
  start(me)
}
export function end() {
  const had = now
  now = null
  if (!had) return
  if (had.scope) unwatch(had.scope)
  had.node.remove()
  URL.revokeObjectURL(had.node.querySelector('img').src)
}
onChange(m => now && m.live && m.scope === now.scope && now.see(m.live))
onState(({ on }) => on && now && start(now))
document.addEventListener('visibilitychange', () => {
  if (!now) return
  if (seen()) start(now)
  else if (now.scope) unwatch(now.scope)
})
