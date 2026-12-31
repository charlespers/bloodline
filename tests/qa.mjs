// "Check app" in the panel, to its end: the problem, its steps and picture, the saved test, and a site that isn't on his computer. Real
// Chrome, real daemon, a page of our own. SHOTS=... BLOODLINE=... node tests/qa.mjs
import assert from 'node:assert/strict'
import { createServer } from 'node:http'
import { join } from 'node:path'
import { has, push, run, shots, sound, test } from './panel.real.mjs'
import { until } from './panel.chrome.mjs'

const seen = []
const server = createServer((q, r) => {
  seen.push(`${q.method} ${q.url}`)
  r.setHeader('content-type', 'text/html').end(`<title>Drafts</title><h1>Drafts</h1><label>Title <input id="title" onblur="this.value=''"></label> <button id="view">View</button> <button onclick="fetch('/order');this.textContent='Sorted'">Sort</button>`)
})
await new Promise(done => server.listen(0, '127.0.0.1', done))
server.unref()
const at = `http://127.0.0.1:${server.address().port}`
async function pictures(p, name) {
  for (const scheme of ['light', 'dark']) {
    await p.look(['prefers-color-scheme', scheme])
    await sound(p)
    if (shots) await p.shot(join(shots, `qa-${name}-${scheme}.png`))
  }
}
const type = async (p, text) => {
  await p.click('#talk input')
  await p.run(`document.querySelector('#talk input').select()`)
  await p.insert(text)
}
test('his own app is tried: what is wrong, the way there, a picture and a test to keep', async (d, c) => {
  const p = await c.open('task.html?screen=qa', [400, 900])
  await has(p, 'For an app on your computer')
  await pictures(p, 'start')
  await push(p, 'Check app')
  await has(p, 'Enter an address first.')
  await type(p, at)
  await push(p, 'Check app')
  await has(p, 'The field emptied after typing and pressing Tab')
  await has(p, 'Nothing happens when this button is pressed')
  await push(p, 'Steps and picture')
  await until('the picture', () => p.run(`document.querySelector('#talk details[open] img')?.naturalWidth > 300`))
  await pictures(p, 'found')
  assert(await p.run(`document.querySelector('#talk a[download="check.spec.mjs"]').href.startsWith('blob:')`))
  assert(seen.every(s => s.startsWith('GET ')) && seen.includes('GET /order'))
})
test('a site that isn’t on his computer is only looked at until he says yes', async (d, c) => {
  const p = await c.open('task.html?screen=qa', [400, 900])
  const [far, host] = [at.replace('127.0.0.1', 'shop.localhost'), at.slice(7).replace('127.0.0.1', 'shop.localhost')]
  seen.length = 0
  await type(p, far)
  await push(p, 'Check app')
  await has(p, 'This isn’t on your computer, so nothing was pressed or typed.')
  assert(!seen.includes('GET /order'), String(seen))
  await pictures(p, 'looked')
  await push(p, `Press buttons on ${host} too`)
  await has(p, 'Nothing happens when this button is pressed')
  assert(seen.includes('GET /order'))
})
await run()
