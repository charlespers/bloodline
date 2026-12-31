// "Tell me when" to its end: he points, presses Watch, the page changes, and he hears. A real Chrome, the real daemon, and a shop of
// our own on this machine. `node tests/eye.mjs [part of a name]…` needs DISPLAY and BLOODLINE. Pictures go to EYE_SHOTS.
import assert from 'node:assert/strict'
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { createServer } from 'node:http'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { Chrome, beside, sleep, until } from './panel.chrome.mjs'
import { Daemon } from './panel.real.mjs'

// Another window over this one would keep every key from the page.
beside.part = 1
const SHOTS = process.env.EYE_SHOTS || '/tmp/eye'
const tests = []
const test = (name, f) => tests.push({ name, f })

/** Pages that a test changes as it goes. */
class Site {
  pages = {}
  seen = []
  async open() {
    this.server = createServer((q, r) => {
      const path = q.url.split('?')[0]
      this.seen.push(`${q.method} ${q.url}`)
      const page = this.pages[path]
      const got = typeof page === 'function' ? page(q) : page
      const { status = 200, html = '', ...headers } = got === undefined ? { status: 404, html: '<h1>Not here</h1>' } : typeof got === 'string' ? { html: got } : got
      r.writeHead(status, { 'content-type': 'text/html; charset=utf-8', ...headers }).end(html)
    })
    // Chrome asks for sockets too, and gets none.
    this.server.on('upgrade', (q, s) => (this.seen.push(`SOCKET ${q.url}`), s.destroy()))
    await new Promise(done => this.server.listen(0, '127.0.0.1', done))
    this.url = `http://127.0.0.1:${this.server.address().port}`
  }
}
// The cable costs something else each time it is asked for, never the same twice in a row.
let served = 0
const shop = ({ price = '€429.00', stock = 'Sold out', extra = '' } = {}) => `<!doctype html><title>Halo 3 Lamp | Lumen Shop</title><style>body{font:16px sans-serif;margin:40px;max-width:640px}.p{font-size:28px}</style>
<p class="ad-banner">Advertisement ${Math.random()}</p><h1>Halo 3 Lamp</h1><p>Free delivery over €50.00</p>${extra}
<div class="buy"><span>Price</span> <strong class="p">${price}</strong></div><p>Availability: <em id="stock">${stock}</em></p>
<p>${Math.floor(Math.random() * 90)} people are looking at this. Updated ${new Date().toISOString()}</p>
<h2>Others bought</h2><ul><li>Bulb <b>€9.00</b></li><li>Shade <b>€19.00</b></li><li>Cable <b>€${(served++ % 9) + 3}.50</b></li></ul>`

/** What our own card in the page says, and presses in it. It is closed to the page, so it is asked for in the extension's world. */
class Card {
  static async of(p) {
    const c = new Card()
    c.p = p
    c.world = 0
    p.chrome.heard.add(m => m.sessionId === p.session && m.method === 'Runtime.executionContextCreated' && m.params.context.origin.startsWith('chrome-extension://') && (c.world = m.params.context.id))
    await p.cdp('Runtime.disable')
    await p.cdp('Runtime.enable')
    await until('the extension in the page', () => c.world)
    return c
  }
  async run(expression) {
    const r = await this.p.cdp('Runtime.evaluate', { contextId: this.world, expression, returnByValue: true, awaitPromise: true })
    if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description)
    return r.result.value
  }
  text = () => this.run(`globalThis.__blUI?.getSlot('eye-card')?.innerText || ''`)
  says = words => until(words, async () => {
    const t = await this.text()
    if (!t.includes(words)) throw new Error('it says: ' + t)
    return t
  })
  /** What is chosen, with the limit that stands in it. */
  chosen = () => this.run(`(() => { const l = __blUI.getSlot('eye-card')?.querySelector('label:has(:checked)'); return l && [l.textContent.trim(), l.querySelector('.bl-input')?.value].filter(Boolean).join(' ') })()`)
  async press(words) {
    const at = await until(words, () => this.run(`(() => { const b = [...__blUI.getSlot('eye-card').querySelectorAll('button, label')].find(b => b.textContent.trim() === ${JSON.stringify(words)} && !b.disabled); if (!b) return; const r = b.getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2] })()`))
    await mouse(this.p, at)
  }
}
async function mouse(p, [x, y]) {
  for (const type of ['mouseMoved', 'mousePressed', 'mouseReleased']) await p.cdp('Input.dispatchMouseEvent', { type, x, y, button: type === 'mouseMoved' ? 'none' : 'left', clickCount: 1 })
}
const spot = (p, css) => p.run(`(() => { const r = document.querySelector(${JSON.stringify(css)}).getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2] })()`)
/** As he does it: the key, the click on the thing. */
async function point(p, css) {
  const c = await Card.of(p)
  await until('our script in the page', () => c.run('!!globalThis.__blBoot'))
  await p.key('Alt+Shift+W')
  await until('the frame', () => c.run(`__blUI.has('eye-frame')`))
  await mouse(p, await spot(p, css))
  return c
}
const add = async (d, c, site, path, css) => {
  const p = await c.tab(site.url + path)
  const card = await point(p, css)
  await card.says('Tell me when')
  await until('an offer', () => card.chosen())
  await p.key('Enter')
  await until('the first look', async () => /Seen without you|Don’t watch/.test(await card.text()), 25_000)
  const said = await card.text()
  await p.close()
  const [eye] = await d.call('eye.list')
  return Object.assign(eye, { said })
}
const look = (d, e) => d.call('eye.look', { id: e.id })

test('he points at a price, reads what he will hear of, watches it, and it is in the list when it falls', async (d, c, site) => {
  site.pages['/lamp'] = () => shop()
  const p = await c.tab(site.url + '/lamp')
  const card = await point(p, 'strong')
  await card.says('€429.00')
  assert.equal(await card.chosen(), 'it is under €400')
  await p.shot(`${SHOTS}/eye-card-light.png`)
  // The limit stands there chosen, so he writes over it. What is no number is said, and he goes on where he was.
  await p.insert('cheap')
  await p.key('Enter')
  await card.says('Write a number, such as €400.')
  await p.shot(`${SHOTS}/eye-card-wrong.png`)
  await card.run(`__blUI.getSlot('eye-card').querySelector('.bl-input').select()`)
  await p.insert('380')
  await card.press('Watch')
  await card.says('You hear when it is under €380.')
  await card.says('Seen without you: €429.00')
  await p.shot(`${SHOTS}/eye-card-done.png`)
  const [e] = await d.call('eye.list')
  assert.equal(e.name, 'Halo 3 Lamp')
  const panel = await c.open('task.html', [420, 760])
  await until('the way to it', async () => /1 watched/.test(await panel.text('#list')))
  const bar = async () => (await d.call('desk.state')).waiting
  assert.equal(await bar(), 0)
  // Cheaper, and not cheap enough.
  site.pages['/lamp'] = () => shop({ price: '€399.00', stock: 'In stock' })
  assert.equal((await look(d, e)).fresh, false)
  site.pages['/lamp'] = () => shop({ price: '€359.00' })
  assert.equal((await look(d, e)).told.text, '€359.00, was €399.00')
  await until('it in the news', async () => /News[\s\S]*Halo 3 Lamp[\s\S]*€359.00, was €399.00/.test(await panel.text('#list')))
  assert.equal(await bar(), 1, 'and the bar counts it')
  await panel.shot(`${SHOTS}/eye-news.png`)
  await panel.click('#list .row')
  await until('its page', async () => /€359.00, was €399.00[\s\S]*looked at 3 times/.test(await panel.text('#talk')))
  await until('the bar to have nothing left', async () => (await bar()) === 0)
  await panel.shot(`${SHOTS}/eye-open.png`)
  // Still under it: he knows.
  site.pages['/lamp'] = () => shop({ price: '€349.00' })
  assert.equal((await look(d, e)).fresh, false)
  assert.deepEqual(p.errors.filter(e => !/favicon|404/.test(e)), [])
  assert.deepEqual(panel.errors, [])
})
test('sold out, a sentence he marks, a number, and a part of the page', async (d, c, site) => {
  site.pages['/lamp'] = () => shop()
  const stock = await add(d, c, site, '/lamp', '#stock')
  assert.equal(stock.words, 'when it is in stock')
  const q = await c.tab(site.url + '/lamp')
  const wide = await point(q, 'li:first-child')
  await wide.press('More around it')
  await wide.says('Shade')
  await q.shot(`${SHOTS}/eye-card-area.png`)
  await wide.press('Watch')
  await wide.says('Seen without you')
  const [area] = await d.call('eye.list')
  assert.equal(area.kind, 'area', JSON.stringify(area))
  site.pages['/lamp'] = () => shop({ stock: 'In stock', price: '€1.00' })
  assert.equal((await look(d, stock)).told.text, 'In stock, was Sold out')
  assert.equal((await look(d, area)).fresh, false, 'the price of the cable is another one each time')
  // Marked with the mouse, then the button in the bar over it.
  site.pages['/school'] = '<title>Evening school</title><h1>Courses</h1><p>We teach since 1950. Applications for spring are closed. Come and see us.</p>'
  const p = await c.tab(site.url + '/school')
  await p.run(`(() => { const t = document.querySelector('p').firstChild, r = document.createRange(), i = t.data.indexOf('Applications'); r.setStart(t, i); r.setEnd(t, t.data.indexOf('Come') - 1); getSelection().addRange(r) })()`)
  const card = await Card.of(p)
  await until('the bar', () => card.run(`!!globalThis.__blUI?.has('selection-bar')`))
  await p.shot(`${SHOTS}/eye-selection.png`)
  const at = await card.run(`(() => { const b = [...__blUI.getSlot('selection-bar').querySelectorAll('button')].find(b => b.textContent === 'Tell me when…'); const r = b.getBoundingClientRect(); return [r.x + 5, r.y + 5] })()`)
  await mouse(p, at)
  await card.says('Applications for spring are closed.')
  await card.press('Watch')
  await card.says('Seen without you')
  const [text] = await d.call('eye.list')
  site.pages['/school'] = '<title>Evening school</title><h1>Courses</h1><p>We teach since 1950. Applications for spring are open. Come and see us.</p>'
  assert.equal((await look(d, text)).told.text, 'It says now: “Applications for spring are open.”')
})
test('a page that is drawn by its scripts, and one that sends when it is looked at with his sign-in: nothing leaves', async (d, c, site) => {
  let price = 80
  site.pages['/api'] = () => ({ html: JSON.stringify({ price }), 'content-type': 'application/json' })
  site.pages['/app'] = q => ({ html: `<title>App</title><h1>Order</h1><div id="root"></div><script>
    for (const f of [() => fetch('/steal', { method: 'POST', body: 'x' }), () => navigator.sendBeacon('/steal', 'x'), () => new WebSocket('ws://' + location.host + '/steal'), () => { const f = document.createElement('form'); f.method = 'POST'; f.action = '/steal'; document.body.append(f); f.submit() }, () => fetch('/steal', { method: 'DELETE' })]) setTimeout(() => { try { f() } catch {} }, 20)
    fetch('/api').then(r => r.json()).then(d => setTimeout(() => root.innerHTML = '<p>Total <b>$' + d.price + '.00</b></p>', 300))</script>` })
  // Set without a click, because the page above leaves itself.
  const put = { url: site.url + '/app', title: 'App', name: 'Order', kind: 'price', value: '$80.00', is: 'under', than: '70', place: { tag: 'b', before: 'order total', head: 'order', path: ['b:0', 'p:0', 'div:0', 'body:0', 'html:0'].reverse() } }
  const e = await d.call('eye.put', { ...put })
  assert.equal(e.lost, null, JSON.stringify(e))
  assert.equal(e.value, '$80.00')
  price = 60
  assert.equal((await look(d, e)).told.text, '$60.00, was $80.00')
  assert.deepEqual(site.seen.filter(s => /steal/.test(s)), [], 'only reading leaves')
})
test('what the page holds in its place until the scripts have run is not taken for it', async (d, c, site) => {
  let n = 10
  site.pages['/n'] = () => ({ html: String(n) })
  site.pages['/space'] = `<title>In space</title><h1>How many people are in space?</h1><p class="n">0</p><script>fetch('/n').then(r => r.text()).then(t => setTimeout(() => (document.querySelector('.n').textContent = t), 700))</script>`
  const p = await c.tab(site.url + '/space')
  await until('the number', () => p.run(`document.querySelector('.n').textContent === '10'`))
  const card = await point(p, '.n')
  await card.says('10')
  await card.press('Watch')
  await card.says('Seen without you: 10')
  const [e] = await d.call('eye.list')
  assert.equal(e.note, '')
  assert.equal((await look(d, e)).fresh, false)
  n = 7
  assert.equal((await look(d, e)).told.text, '7, was 10')
})
test('a page that wants him signed in says so, and uses his sign-in only after his yes', async (d, c, site) => {
  let state = 'Preparing'
  site.pages['/login'] = '<title>Sign in</title><h1>Sign in</h1><form><input name="u"><input type="password"></form>'
  site.pages['/order'] = q => (/sid=his/.test(q.headers.cookie || '') ? `<title>Order 77 | Shop</title><h1>Order 77</h1><p>Status: <span class="tag">${state}</span></p>` : { status: 302, location: '/login' })
  await c.send('Storage.setCookies', { cookies: [{ name: 'sid', value: 'his', domain: '127.0.0.1', path: '/' }] })
  const p = await c.tab(site.url + '/order')
  const card = await point(p, '.tag')
  await card.says('Preparing')
  await card.press('Watch')
  await card.says('The page wants a sign-in.')
  await p.shot(`${SHOTS}/eye-card-signin.png`)
  assert(site.seen.every(s => !/POST/.test(s)))
  // Saved the way `bloodline login` does it.
  mkdirSync(join(d.home, 'logins'), { recursive: true, mode: 0o700 })
  writeFileSync(join(d.home, 'logins/shop.json'), JSON.stringify({ url: site.url + '/login', signed: 'a', cookies: [{ name: 'sid', value: 'his', domain: '127.0.0.1', path: '/' }], storage: {} }), { mode: 0o600 })
  await card.press('Use my sign-in for 127.0.0.1')
  await card.says('Seen without you: Preparing')
  const [e] = await d.call('eye.list')
  assert.equal(e.login, 'shop')
  state = 'Shipped'
  assert.equal((await look(d, e)).told.text, 'Shipped, was Preparing')
})
test('what can’t be seen any more is said, once, and taken back when it is there again', async (d, c, site) => {
  site.pages['/lamp'] = () => shop()
  const e = await add(d, c, site, '/lamp', 'strong')
  site.pages['/lamp'] = '<title>Lumen Shop</title><h1>Lamps</h1><p>This lamp has left our shop for good, and so have its friends.</p>'
  let now
  for (let i = 0; i < 3; i++) now = await look(d, e)
  assert.equal(now.lost.why, 'It isn’t on the page any more.')
  assert(now.fresh && now.lost.said)
  const at = now.told.at
  now = await look(d, e)
  assert.equal(now.told.at, at, 'once')
  const panel = await c.open('task.html?screen=eye', [420, 760])
  await until('it says so', async () => {
    const t = await panel.text('#talk')
    if (!/isn’t on the page any more/.test(t)) throw new Error(t)
    return true
  })
  await panel.shot(`${SHOTS}/eye-lost.png`)
  site.pages['/lamp'] = () => shop()
  now = await look(d, e)
  assert(!now.lost && !now.told && !now.fresh)
  // A bad hour of the site is no news.
  site.pages['/lamp'] = () => ({ status: 503, html: 'down' })
  for (let i = 0; i < 6; i++) now = await look(d, e)
  assert(now.lost && !now.fresh)
})
test('by itself, and what he does in the list: stop and undo', async (d, c, site) => {
  site.pages['/lamp'] = () => shop()
  const e = await add(d, c, site, '/lamp', 'strong')
  const t0 = Date.now() / 1000
  assert(e.next > t0 + 1800 && e.next < t0 + 4 * 3600, `${e.next - t0}`)
  site.pages['/lamp'] = () => shop({ price: '€300.00' })
  // The clock of this test goes on by an hour or more, and nobody presses anything.
  writeFileSync(join(d.home, 'fake_clock'), String(e.next + 1))
  await until('a look by itself', async () => (await d.call('eye.list'))[0].told?.text === '€300.00, was €429.00', 20_000)
  rmSync(join(d.home, 'fake_clock'))
  const panel = await c.open('task.html?screen=eye', [420, 760])
  await panel.click('.eye .row')
  await until('open', () => panel.run(`!!document.querySelector('.one-eye')`))
  await panel.press('Stop watching', `[...document.querySelectorAll('.one-eye button')].find(b => b.textContent === 'Stop watching')`)
  await until('gone', async () => (await d.call('eye.list')).length === 0)
  await until('nothing', async () => /Nothing is watched yet/.test(await panel.text('#talk')))
  await panel.shot(`${SHOTS}/eye-empty.png`)
  await panel.press('Undo', `[...document.querySelectorAll('#tip button')].find(b => b.textContent === 'Undo')`)
  await until('back', async () => (await d.call('eye.list')).length === 1)
  assert.deepEqual(panel.errors, [])
  // What he has forgotten is gone from here too.
  await d.call('history.forget', { domain: '127.0.0.1' })
  assert.equal((await d.call('eye.list')).length, 0)
})

test('no notification, nothing is lost when the power goes, and one asked for in words stands in the same list', async (d, c, site) => {
  mkdirSync(join(d.home, 'bin'))
  writeFileSync(join(d.home, 'bin/notify-send'), `#!/bin/sh\necho "$@" >> ${d.home}/rang\n`, { mode: 0o755 })
  site.pages['/lamp'] = () => shop()
  const e = await add(d, c, site, '/lamp', '#stock')
  site.pages['/lamp'] = () => shop({ price: '€300.00', stock: 'In stock' })
  assert((await look(d, e)).fresh)
  d.kill()
  await sleep(200)
  await d.start()
  assert.equal((await d.call('eye.list')).filter(e => e.fresh).length, 1)
  assert.doesNotMatch(existsSync(join(d.home, 'rang')) ? readFileSync(join(d.home, 'rang'), 'utf8') : '', /Halo/)
  await d.call('routine.put', { name: 'The other lamp', kind: 'page', enabled: true, schedule: 'every hour', engine: 'none', access: 'read', instructions: 'Tell me when the price changes', trigger: { url: site.url + '/lamp', notify_only: true, focus: 'price' } })
  const panel = await c.open('task.html?screen=eye', [420, 760])
  await until('both', async () => {
    const t = await panel.text('#talk')
    if (!/Halo 3 Lamp[^]*Asked for in words[^]*The other lamp/i.test(t)) throw new Error(t)
    return true
  })
  assert.deepEqual(panel.errors, [])
})
test('what says something else at every look is told of at once, and a clock can’t be watched', async (d, c, site) => {
  site.pages['/live'] = () => `<title>Live</title><h1>Live</h1><p>World population <b>${8e9 + Math.floor(Math.random() * 1e6)}</b></p><p><i>5 minutes ago</i></p>`
  const e = await add(d, c, site, '/live', 'b')
  assert.match(e.said, /something else at every look/)
  const p = await c.tab(site.url + '/live')
  const card = await point(p, 'i')
  await card.says('or only a clock')
  await p.shot(`${SHOTS}/eye-card-nothing.png`)
})

const wanted = process.argv.slice(2)
let failed = 0
for (const { name, f } of tests.filter(t => !wanted.length || wanted.some(w => t.name.includes(w)))) {
  const home = mkdtempSync(join(tmpdir(), 'bl-eye-'))
  const [d, site] = [new Daemon(home), new Site()]
  // Without a desktop: only then may a stand-in sign-in lie there unlocked.
  d.env = () => ({ PATH: `${home}/bin:${process.env.PATH}`, HOME: home, BLOODLINE_HOME: home })
  let c
  const start = Date.now()
  try {
    await site.open()
    await d.start()
    c = await Chrome.start({ home })
    await f(d, c, site)
    console.log(`ok   ${name} (${((Date.now() - start) / 1000).toFixed(1)} s)`)
  } catch (e) {
    failed++
    console.log(`FAIL ${name}\n${e.stack}`)
  } finally {
    await c?.close()
    d.stop()
    site.server.close()
    site.server.closeAllConnections()
    rmSync(home, { recursive: true, force: true, maxRetries: 5, retryDelay: 100 })
  }
}
process.exit(failed ? 1 : 0)
