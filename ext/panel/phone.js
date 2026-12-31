// Questions on his phone while the screen is locked. It goes over his own Tailscale network, and only when that is there.
import { call } from '../link.js'
import { tip } from './composer.js'
import { clock, h, line as plain, seconds } from './dom.js'
import { act, copy, told } from './know.js'
import { touch } from './state.js'

let code = null // shown once: the daemon keeps only its hash
async function load() {
  const [now, ready] = await Promise.all([call('reach.phone'), call('reach.phone', { ready: true })])
  if (now.paired || !now.until) code = null
  return { now, ready }
}
const paired = d => d.now.until > seconds() && d.now.paired
export default {
  title: 'Phone',
  load,
  state: d => (paired(d) ? `Paired until ${clock(d.now.until)}` : code ? 'Waits for your phone' : d.ready.host ? 'Not paired' : 'Needs Tailscale'),
  draw(box, d) {
    const { now, ready } = d
    const step = (words, command) => h('p', { className: 'from' }, h('span', {}, words), act('Copy the command', () => copy(command, 'Copied. Run it in a terminal.')))
    const intro = h('p', { className: 'dim' }, 'When the screen is locked, questions reach your phone with the same card. The way there is your own Tailscale network. Apple or Google carry only an empty alert.')
    if (paired(d)) return told(box, JSON.stringify(d), intro,
      h('p', { className: 'from' }, h('span', { dir: 'auto' }, `One phone${now.peer ? `, ${plain(now.peer)}` : ''}, until ${clock(now.until)}. ${now.alerts ? 'It rings.' : 'It doesn’t ring yet: turn on alerts in the app there.'}`), act('Turn off', () => call('reach.phone', { off: true }).then(() => tip('No question goes to the phone any more.')))),
      act('Pair another in its place', pair(ready), { kind: 'btn' }))
    if (!ready.host) return told(box, JSON.stringify(d), intro, ready.installed ? step(plain(ready.why) === 'Connect Tailscale first.' ? 'Tailscale is here and not connected.' : plain(ready.why), 'sudo tailscale up') : step('Tailscale isn’t on this computer.', 'sudo pacman -S --needed tailscale && sudo systemctl enable --now tailscaled && sudo tailscale up'),
      h('p', { className: 'dim' }, 'Your phone needs the Tailscale app too, with the same account.'))
    told(box, JSON.stringify([d, code]), intro, !ready.served && step('First, once: let your phone reach this computer.', ready.serve),
      code ? [h('p', { className: 'text' }, 'Scan this with the phone. On an iPhone, add the page to the Home Screen and open it there. Then enter the code.'),
        picture(ready.qr, ready.url), h('p', { className: 'code-to-type', 'aria-label': `Code ${[...code].join(' ')}` }, `${code.slice(0, 4)} ${code.slice(4)}`),
        h('p', { className: 'dim' }, `${ready.url} takes it until ${clock(now.until)}, five times at most.`), act('Never mind', () => ((code = null), call('reach.phone', { off: true })), { kind: 'btn' })]
        : act('Pair a phone', pair(ready), { kind: 'btn' }))
  },
}
const pair = ready => async () => {
  code = (await call('reach.phone', { host: ready.host })).code
  touch()
}
function picture(rows, url) {
  const n = rows.length + 8
  const c = h('canvas', { width: n * 5, height: n * 5, role: 'img', 'aria-label': `QR code for ${url}` })
  const at = c.getContext('2d')
  at.fillStyle = '#fff'
  at.fillRect(0, 0, c.width, c.height)
  at.fillStyle = '#000'
  rows.forEach((r, y) => [...r].forEach((dark, x) => dark === '1' && at.fillRect((x + 4) * 5, (y + 4) * 5, 5, 5)))
  return c
}
