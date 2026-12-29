// The page an agent works on in its own browser, small, as it changes. Pictures come only while this is open and in sight.
import { call, onChange, onState, unwatch, watch } from '../link.js'
import { tip } from './composer.js'
import { address, h, line } from './dom.js'

const WHY = { none: 'It has no page open now. The picture comes when it opens one.', yours: 'You have this page, in a window called Take over. Press Hand back there when you are done.' }
let now = null // the one that is shown
const seen = () => document.visibilityState === 'visible'

async function start(me) {
  if (!seen()) return
  try {
    me.scope = 'look:' + (await call('look.start', me.whose)).key
    if (now !== me) return
    await watch(me.scope)
    await call('look.start', me.whose)
  } catch (e) {
    if (now === me) me.say(line(e.message))
  }
}
/** `whose` is { task } or { thread }. `closed` is called when he has had enough. */
export function open(root, whose, closed) {
  end()
  const img = h('img', { alt: 'The page it is on', hidden: true })
  const words = h('span', { role: 'status', dir: 'auto' }, 'Looking for its page')
  const take = h('button', { type: 'button', hidden: true, onclick: async () => {
    take.hidden = true
    me.say(WHY.yours)
    // Said below: the next picture writes over what stands here.
    tip(await call('look.take', whose).then(r => (r.handed ? 'You handed it back. The agent looks at the page again.' : 'The window is closed. The agent goes on.'), e => line(e.message)))
    take.hidden = img.hidden
  } }, 'Take over')
  const node = h('figure', { className: 'look' }, img, h('figcaption', {}, words, take, h('button', { type: 'button', 'aria-label': 'Stop watching', title: 'Stop watching (Alt+W)', onclick: () => (end(), closed()) }, '×')))
  const me = (now = {
    whose, node, scope: null, say: text => (words.textContent = text),
    take({ picture, url, why }) {
      if (why) {
        me.say(WHY[why])
        img.hidden = take.hidden = true
        return
      }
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
onChange(m => now && m.live && m.scope === now.scope && now.take(m.live))
onState(({ on }) => on && now && start(now))
document.addEventListener('visibilitychange', () => {
  if (!now) return
  if (seen()) start(now)
  else if (now.scope) unwatch(now.scope)
})
