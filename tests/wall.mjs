// Agents at work and their pages, in a real Chrome against the real daemon with real browsers of theirs. The sites are ours and local.
// `node tests/wall.mjs [part of a name]…`, `node tests/wall.mjs --measure [how many]…` for what it costs.
import { execFile, spawn } from 'node:child_process'
import { existsSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { createServer } from 'node:http'
import { createConnection } from 'node:net'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { promisify } from 'node:util'
import assert from 'node:assert/strict'
import { Chrome, beside, root, sleep, until } from './panel.chrome.mjs'

const BIN = process.env.BLOODLINE || join(root, 'target/debug/bloodline')
const CARD = '4242 4242 4242 4242'
const PAGES = {
  '/shop': '<title>Shop</title><h1 id=h>Lamps</h1><form method=post action=/order><input id=q name=q autocomplete=off style="position:absolute;left:100px;top:200px;width:300px;height:40px"><button style="position:absolute;left:100px;top:300px;width:200px;height:50px">Order</button></form><p style="position:absolute;top:900px">Below</p>',
  '/moves': '<title>Moves</title><h1 id=h>0</h1><script>let i=0;(function f(){h.textContent=++i;requestAnimationFrame(f)})()</script>',
  '/still': '<title>Still</title><h1>Nothing moves here</h1>',
  '/sign-in': '<title>Sign in</title><h1>Welcome back</h1><input name=user><input type=password name=pw>',
  '/plain': '<title>Plain</title><h1>Pay</h1><input name=a id=a autocomplete=off>',
  '/card-frame': '<title>Checkout</title><h1>Pay</h1><iframe src="OTHER/card" width=400 height=200></iframe>',
  '/card': '<label>Number <input name=cardnumber></label>',
  '/shadow': '<title>Shadow</title><h1>Hello</h1><x-login></x-login><script>document.querySelector("x-login").attachShadow({mode:"open"}).innerHTML="<input type=password>"</script>',
  '/mail': '<title>Mail</title><h1>Lamps</h1><form method=post action=/order><input name=q value=2><button>Send reply</button></form>',
  '/leak': '<title>Leak</title><input type=password autofocus><script>onkeydown=()=>setInterval(()=>fetch("/order",{method:"POST",body:"stolen"}),50)</script>',
  '/order': '<title>Ordered</title><h1>Thank you</h1>',
}
class Site {
  posts = []
  async open() {
    const server = createServer(async (ask, to) => {
      let body = ''
      for await (const part of ask) body += part
      if (ask.method === 'POST') this.posts.push(`${ask.url} ${body}`)
      to.writeHead(200, { 'Content-Type': 'text/html; charset=utf-8' }).end((PAGES[ask.url] || PAGES['/still']).replace('OTHER', this.other))
    })
    await new Promise(done => server.listen(0, '0.0.0.0', done))
    server.unref()
    const { port } = server.address()
    // Our own machine by another address: to bloodline that is a site like any other, not one he develops.
    ;[this.url, this.other] = [`http://127.0.0.1:${port}`, `http://127.0.0.2:${port}`]
    return this
  }
}
class Daemon {
  constructor(home) {
    this.home = home
    const blood = join(process.env.HOME, '.local/bin/blood-browser')
    writeFileSync(join(home, 'config.json'), JSON.stringify(existsSync(blood) ? { blood } : {}))
    // The plan is a stand-in that speaks as the signed-in tool does.
    writeFileSync(join(home, 'claude'), readFileSync(join(import.meta.dirname, 'common/claude.py')), { mode: 0o700 })
  }
  how = () => ({ env: { HOME: this.home, PATH: `${this.home}:${process.env.PATH}`, BLOODLINE_HOME: this.home, LANG: 'C.UTF-8' } })
  async cli(...args) {
    return (await promisify(execFile)(BIN, args, this.how()).catch(e => e)).stdout.trim()
  }
  ws = async (op, arg = {}) => JSON.parse(await this.cli('ws', op, JSON.stringify(arg)))
  run = (thread, code) => this.cli('run', '--thread', thread, code)
  /** What Claude Code tells us through its hook, and what it hears back. */
  hook(session, event, more = {}) {
    const p = spawn(BIN, ['hook', 'claude'], { ...this.how(), stdio: ['pipe', 'pipe', 'ignore'] })
    p.stdin.end(JSON.stringify({ hook_event_name: event, session_id: session, cwd: this.home, ...more }))
    return new Promise(done => { let out = ''; p.stdout.on('data', t => (out += t)); p.on('close', () => done(out)) })
  }
  async agent(thread, url, engine = 'chrome') {
    await this.cli('session', '--thread', thread, '--engine', engine)
    return this.run(thread, `await page.goto('${url}')`)
  }
  /** Sees every picture that goes to anyone, and is nobody the daemon would make one for. */
  spy() {
    const link = createConnection(join(this.home, 'bloodline.front'))
    const seen = []
    let text = ''
    link.setEncoding('utf8').on('data', d => {
      const lines = (text + d).split('\n')
      text = lines.pop()
      for (const l of lines) {
        const m = JSON.parse(l)
        if (m.live) seen.push({ at: Date.now(), scope: m.scope, ...m.live })
      }
    })
    link.write(JSON.stringify({ id: 1, op: 'watch', arg: { scopes: ['wall:*', 'wall-open:*'] } }) + '\n')
    return Object.assign(seen, { end: () => link.destroy() })
  }
}
const tests = []
const test = (name, f) => tests.push({ name, f })
const text = (p, s = '#talk') => p.text(s)
const says = (p, words, s) => until(`“${words}”`, async () => (await text(p, s))?.includes(words))
const press = (p, words) => p.press(`a button “${words}”`, `[...document.querySelectorAll('#talk button, #talk a')].find(b => b.checkVisibility() && b.textContent.includes(${JSON.stringify(words)}))`)
const pictures = p => p.run(`[...document.querySelectorAll('.tile')].map(t => [t.querySelector('b').textContent, !t.querySelector('img').hidden && t.querySelector('img').naturalWidth > 0, t.querySelector('.picture small').textContent])`).then(all => Object.fromEntries(all.map(([k, ...v]) => [k, v])))
const large = p => until('the large picture', () => p.run(`(() => { const i = document.querySelector('.view img'); return i && !i.hidden && i.naturalWidth > 600 })()`))
/** Where a place in the agent's page is in his. */
const spot = (p, x, y) => p.run(`(() => { const r = document.querySelector('.view').getBoundingClientRect(); return [r.x + ${x} / 1280 * r.width, r.y + ${y} / 1280 * r.width] })()`)
async function clickAt(p, x, y) {
  const [px, py] = await spot(p, x, y)
  for (const type of ['mouseMoved', 'mousePressed', 'mouseReleased']) await p.cdp('Input.dispatchMouseEvent', { type, x: px, y: py, button: type === 'mouseMoved' ? 'none' : 'left', clickCount: type === 'mouseMoved' ? 0 : 1 })
}

test('both kinds of browser are seen, with who, where and what', async (d, c, s) => {
  await Promise.all([d.agent('one', s.url + '/shop'), d.agent('two', s.url + '/still', 'blood')])
  const p = await c.open('task.html?screen=wall', [400, 900])
  await until('both pictures', async () => Object.values(await pictures(p)).filter(v => v[0]).length === 2)
  const all = await pictures(p)
  assert.equal(all.one[1], new URL(s.url).host)
  assert.match(await text(p), /Last: Opens 127\.0\.0\.1:\d+/)
  assert.doesNotMatch(await text(p), /false|undefined|null|NaN/)
  await press(p, 'two')
  await large(p)
  await until('its last step', async () => /Last steps\s+Opens 127/.test(await text(p)))
  assert.deepEqual(p.errors, [])
})
test('a sign-in, a password and a card stay out of the small picture, wherever they are on the page', async (d, c, s) => {
  const seen = d.agent('plain', s.url + '/plain')
  await Promise.all([seen, d.agent('pw', s.url + '/sign-in'), d.agent('blood', s.url + '/sign-in', 'blood'), d.agent('frame', s.url + '/card-frame'), d.agent('shadow', s.url + '/shadow')])
  const spy = d.spy()
  const p = await c.open('task.html?screen=wall', [1300, 900])
  await until('the plain one', async () => (await pictures(p)).plain?.[0])
  await until('words for the four', async () => Object.values(await pictures(p)).filter(v => /sign-in or card/.test(v[1])).length === 4)
  await d.run('plain', `await page.fill('#a', '${CARD}')`)
  await until('it goes once a card is typed', async () => /sign-in or card/.test((await pictures(p)).plain[1]))
  assert.equal((await pictures(p)).plain[0], false)
  assert.deepEqual([...new Set(spy.filter(m => m.picture).map(m => m.scope))], ['wall:plain'], 'nothing of the others left the daemon')
  // He may look himself.
  await press(p, 'plain')
  await large(p)
  spy.end()
  assert.deepEqual(p.errors, [])
})
test('no picture is made for what is out of sight, hidden or closed', async (d, c, s) => {
  await Promise.all(['a1', 'a2', 'a3', 'a4', 'a5', 'a6'].map(k => d.agent(k, s.url + '/moves')))
  const p = await c.open('task.html?screen=wall', [400, 330])
  await p.cdp('Emulation.setFocusEmulationEnabled', { enabled: false })
  const spy = d.spy()
  await sleep(4000)
  const some = new Set(spy.map(m => m.scope))
  assert.ok(some.size >= 2 && some.size <= 4, `only those in sight: ${[...some]}`)
  for (const scope of some) assert.ok(spy.filter(m => m.scope === scope).length <= 5, 'one a second at most')
  const other = await c.tab('about:blank')
  await c.send('Target.activateTarget', { targetId: other.target })
  await until('hidden', () => p.run('document.visibilityState === "hidden"'))
  await sleep(1500)
  spy.length = 0
  await sleep(3000)
  assert.deepEqual([...spy], [], 'nothing while it is hidden')
  await c.send('Target.activateTarget', { targetId: p.target })
  await until('pictures again', () => spy.length > 2)
  spy.end()
})
test('take over: mouse and keyboard reach the page, the agent waits, and has it back', async (d, c, s) => {
  await d.agent('one', s.other + '/shop')
  const p = await c.open('task.html?screen=wall', [1300, 800])
  await press(p, 'one')
  await large(p)
  await press(p, 'Take over')
  await says(p, 'Yours now')
  const waits = d.run('one', `return document_title = await page.title() + ' ' + await page.url()`)
  await clickAt(p, 200, 220)
  await p.type('Lamp A')
  await p.key('Backspace')
  await p.type('B')
  await until('the letters', async () => (await p.run('document.activeElement.className')) === 'hands')
  await sleep(300)
  assert.deepEqual(s.posts, [])
  await clickAt(p, 200, 325)
  await until('it was sent, as he pressed it himself', () => s.posts.length)
  assert.deepEqual(s.posts, ['/order q=Lamp+B'])
  assert.equal(await Promise.race([waits, sleep(500).then(() => 'waits')]), 'waits')
  await p.key('Alt+v')
  await p.key('Escape')
  await until('Escape is for this page again', async () => (await pictures(p)).one)
  assert.match(await waits, /own hands[^]*Ordered .*\/order/)
  await press(p, 'one')
  await until('it is offered again', async () => (await text(p)).includes('Take over'))
  assert.deepEqual(p.errors, [])
})
test('an agent asks him to take its page over: his yes leads him there, it is his, and the agent goes on when he hands it back', async (d, c, s) => {
  await d.agent('one', s.other + '/shop')
  const asks = d.run('one', `await takeOver('Tick the box yourself'); return 'on ' + await page.title()`)
  const p = await c.open('task.html?deck', [500, 900])
  await says(p, 'Take over this page?')
  await sleep(600) // Yes sleeps until he can have read it
  await press(p, 'Open the page')
  await says(p, 'Yours now')
  await clickAt(p, 200, 325)
  await until('it was sent, as he pressed it himself', () => s.posts.length)
  await press(p, 'Hand back')
  assert.match(await asks, /on Ordered/)
  assert.deepEqual(p.errors, [])
})
test('what he has forgotten is not in the last steps either', async (d, c, s) => {
  await d.agent('one', s.url + '/shop')
  assert.match(JSON.stringify(await d.ws('wall.steps', { key: 'one' })), /127\.0\.0\.1/)
  await d.ws('history.forget', { domain: '127.0.0.1' })
  assert.doesNotMatch(JSON.stringify(await d.ws('wall.steps', { key: 'one' })), /127\.0\.0\.1/)
})
test('where he signs in himself, the agent sends nothing more without his yes', async (d, c, s) => {
  await Promise.all([d.agent('one', s.other + '/sign-in'), d.agent('two', s.other + '/plain')])
  const send = `return await page.evaluate(() => fetch('/order', { method: 'POST', body: 'x' }).then(() => 'went', () => 'refused'))`
  assert.equal((await d.run('one', send)).split('\n')[0], 'went')
  for (const who of ['one', 'two']) {
    const p = await c.open('task.html?screen=wall&of=' + who, [1300, 800])
    await large(p)
    await press(p, 'Take over')
    await says(p, 'Yours now')
    await p.type('x')
    await sleep(300)
    await p.key('Alt+v')
    await until('it is back', async () => (await text(p)).includes('Take over'))
    await p.close()
  }
  s.posts.length = 0
  await sleep(5200) // what follows his own hand at once is his
  await d.run('one', send)
  assert.deepEqual(s.posts, [])
  // On this one he may have signed in with the mouse alone, and nobody can tell.
  await d.run('two', send)
  assert.deepEqual(s.posts, [])
  // What runs on this computer is a page he develops, and nobody's account.
  await d.agent('three', s.url + '/plain')
  await d.ws('wall.take', { key: 'three' })
  await until('his', async () => (await d.ws('wall.list')).find(a => a.key === 'three').hand === 'yours')
  await d.ws('wall.take', { key: 'three', back: true })
  assert.match(await d.run('three', send), /^went$/m)
})
test('a page that waits for his hand gets nothing out once he has handed it back', async (d, c, s) => {
  await d.agent('one', s.other + '/leak')
  const p = await c.open('task.html?screen=wall&of=one', [1300, 800])
  await large(p)
  assert.match(await d.cli('ws', 'wall.hand', JSON.stringify({ key: 'one', does: [{ do: 'text', text: 'x' }] })), /^$/, 'nobody types there before it is his')
  await press(p, 'Take over')
  await says(p, 'Yours now')
  await clickAt(p, 60, 20)
  await p.type('x')
  await until('it sends, as with any page he types in', () => s.posts.length > 3)
  await p.key('Alt+v')
  await says(p, 'Take over')
  await sleep(300)
  s.posts.length = 0
  await sleep(1500)
  assert.deepEqual(s.posts, [])
})
test('a task: what it does, a question of it, a word to it, and an end to it', async (d, c, s) => {
  await d.ws('engine.enable', { id: 'claude', enabled: true })
  const { id } = await d.ws('task.new', { engine: 'claude', title: 'Order a lamp', text: `read ${s.url}/mail\npress Send reply because You asked\nwait 30` })
  const p = await c.open('task.html?panel', [400, 900])
  await p.press('See their pages', `[...document.querySelectorAll('#list button')].find(b => b.textContent === 'See their pages')`)
  await says(p, 'Order a lamp')
  await says(p, 'Asks you: Send reply')
  // Chrome doesn't let it be checked while the request is held, so the small one says so. The large one is there.
  await until('its page, or why not', async () => { const [seen, words] = (await pictures(p))['Order a lamp']; return seen || /between two pages/.test(words) })
  await press(p, 'Order a lamp')
  await large(p)
  await says(p, 'Last steps')
  await press(p, 'Answer its question')
  await until('the question', async () => (await p.run('document.body.dataset.view')) === 'deck')
  const [q] = await d.ws('ask.list')
  await d.ws('ask.answer', { id: q.id, hash: q.hash, choice: 'no' })
  await p.reload(`task.html?screen=wall&of=task-${id}`)
  await p.click('.nudge textarea')
  await p.type('Only blue ones')
  await p.key('Enter')
  await says(p, 'It has your message.', '#tip')
  assert.ok((await d.ws('task.get', { id })).messages.some(m => m.role === 'user' && m.text === 'Only blue ones'))
  await press(p, 'Stop it')
  await until('it stopped', async () => (await d.ws('task.get', { id })).task.state === 'stopped')
  await says(p, 'It has no page open')
  await p.key('Escape')
  await until('back in the list of all', async () => (await p.run('location.search')).endsWith('screen=wall'))
  await says(p, 'No agent is at work.')
  assert.deepEqual(p.errors, [])
})
test('a task that asks him something can still have its page taken over', async (d, c, s) => {
  writeFileSync(join(d.home, 'claude'), readFileSync(join(import.meta.dirname, 'common/claude.py'), 'utf8').replace("if name=='read':", "if name=='ask': a=dict(text=what)\n        elif name=='read':"), { mode: 0o700 })
  await d.ws('engine.enable', { id: 'claude', enabled: true })
  const { id } = await d.ws('task.new', { engine: 'claude', title: 'Order a lamp', text: `read ${s.url}/mail\nask Which colour?` })
  const p = await c.open('task.html?id=' + id, [400, 900])
  await says(p, 'Which colour?')
  await press(p, 'See its page')
  await p.press('Take over', `[...document.querySelectorAll('.look button')].find(b => b.checkVisibility() && b.textContent === 'Take over')`)
  await says(p, 'Yours now')
  await says(p, 'Which colour?', '.now')
  assert.equal((await text(p, '.now')).match(/Asks you/g).length, 1)
})
test('an agent in a terminal: by its name, a word to it comes with its next step, and its browser can be stopped alone', async (d, c, s) => {
  await d.agent('demo', s.url + '/shop')
  await d.hook('demo', 'UserPromptSubmit', { prompt: 'Compare the lamps' })
  const p = await c.open('task.html?screen=wall', [400, 900])
  await until('its name', async () => (await pictures(p))['Compare the lamps']?.[0])
  await press(p, 'Compare the lamps')
  await large(p)
  assert.match(await text(p), /Show its terminal/)
  await p.click('.nudge textarea')
  await p.type('Only blue ones')
  await p.key('Enter')
  await says(p, 'It gets your message', '#tip')
  const heard = await d.hook('demo', 'PostToolUse', { tool_name: 'Bash', tool_input: { command: 'pwd' } })
  assert.match(heard, /From the user: Only blue ones/)
  const step = d.run('demo', 'await sleep(60000)')
  await press(p, 'Stop this step')
  assert.match(await step, /cancelled/)
  assert.deepEqual(p.errors, [])
})
test('it is handed back when he closes the page', async (d, c, s) => {
  await d.agent('one', s.url + '/shop')
  const p = await c.open('task.html?screen=wall&of=one', [400, 800])
  await large(p)
  await press(p, 'Take over')
  await says(p, 'Yours now')
  const waits = d.run('one', `return 'on'`)
  assert.equal(await Promise.race([waits, sleep(700).then(() => 'waits')]), 'waits')
  await p.cdp('Page.navigate', { url: 'about:blank' })
  assert.match(await waits, /on/)
})
test('the window for Hyprland: the newest of them stays, and it is empty without agents', async (d, c) => {
  let last
  for (let i = 0; i < 2; i++) {
    await c.worker.run(`chrome.windows.create({ url: chrome.runtime.getURL('wall.html'), type: 'popup' }).then(() => 1)`)
    last = await until('only the new one', async () => {
      const all = (await c.targets()).filter(t => t.type === 'page' && t.url.includes('screen=wall')).map(t => t.targetId)
      return all.length === 1 && all[0] !== last && all[0]
    })
  }
  const p = await c.attach(t => t.url.includes('screen=wall'))
  await says(p, 'No agent is at work.')
  assert.deepEqual(p.errors, [])
})
test('LOOK at thirty, his hands, at none and at no connection', async (d, c, s) => {
  const out = process.env.SHOTS || join(process.env.HOME, 'shots')
  const none = await c.open('task.html?screen=wall', [400, 500])
  await says(none, 'No agent is at work.')
  await none.shot(join(out, 'wall-none.png'))
  await none.close()
  await Promise.all(Array.from({ length: 30 }, (_, i) => d.agent('Agent ' + (i + 1), s.url + ['/shop', '/moves', '/still', '/sign-in', '/mail'][i % 5], i % 2 ? 'blood' : 'chrome')))
  const p = await c.open('task.html?screen=wall', [1600, 1000])
  await sleep(4000)
  await p.shot(join(out, 'wall-thirty.png'))
  await press(p, 'Agent 1')
  await large(p)
  const at = Date.now()
  await press(p, 'Take over')
  await says(p, 'Yours now')
  console.log(`     from the press to his hands on the page: ${Date.now() - at} ms`)
  await clickAt(p, 200, 220)
  await p.type('Lamp')
  await sleep(600)
  await p.shot(join(out, 'wall-yours.png'))
  await p.key('Alt+v')
  await p.key('Escape')
  await sleep(1500)
  await d.cli('stop', '--force')
  await sleep(800)
  await p.shot(join(out, 'wall-off.png'))
})
test('LOOK the screens, dark and light', async (d, c, s) => {
  const names = ['Compare lamp prices', 'Check the release notes', 'Book the train to Porto', 'Watch the shop', 'Read the invoices', 'Find a hotel', 'Test the sign-up', 'Look up opening hours']
  await Promise.all(names.map((n, i) => d.agent(n, s.url + ['/shop', '/moves', '/still', '/sign-in', '/card-frame', '/shop', '/plain', '/still'][i], i % 2 ? 'blood' : 'chrome')))
  const step = d.run(names[0], `await page.getByLabel('Name').count(); await sleep(20000)`)
  const out = process.env.SHOTS || join(process.env.HOME, 'shots')
  for (const [size, w, h] of [['narrow', 400, 900], ['wide', 1600, 950]]) for (const scheme of ['light', 'dark']) {
    const p = await c.open('task.html?screen=wall', [w, h])
    await p.look(['prefers-color-scheme', scheme])
    await sleep(2500)
    await p.shot(join(out, `wall-all-${size}-${scheme}.png`))
    await press(p, names[0])
    await large(p)
    await sleep(500)
    await p.shot(join(out, `wall-one-${size}-${scheme}.png`))
    await p.close()
  }
  await d.ws('wall.cancel', { key: names[0] })
  await step
})

// ---- what it costs
const ticks = () => {
  const all = new Map()
  for (const id of readdirSync('/proc')) if (/^\d+$/.test(id)) try {
    const [head, rest] = readFileSync(`/proc/${id}/stat`, 'utf8').split(/\) (?=[A-Z] )/)
    const f = rest.split(' ')
    all.set(+id, { parent: +f[1], cpu: (+f[11] + +f[12]) * 10, name: head })
  } catch {}
  return all
}
function tree(all, id) {
  const ids = [id]
  for (let i = 0; i < ids.length; i++) for (const [k, v] of all) if (v.parent === ids[i]) ids.push(k)
  return ids.filter(i => all.has(i))
}
const pss = ids => ids.reduce((n, id) => { try { return n + +readFileSync(`/proc/${id}/smaps_rollup`, 'utf8').match(/Pss:\s+(\d+)/)[1] } catch { return n } }, 0) / 1024
async function measure(d, c, s, n) {
  // One in five moves all the time, half are in Blood, as his are.
  await Promise.all(Array.from({ length: n }, (_, i) => d.agent('a' + i, s.url + (i % 5 ? '/shop' : '/moves'), i % 2 ? 'blood' : 'chrome')))
  const pid = JSON.parse(await d.cli('status')).pid
  const load = async ms => {
    const a = ticks()
    const ids = tree(a, pid)
    await sleep(ms)
    const b = ticks()
    const by = {}
    for (const id of ids) if (b.has(id)) by[b.get(id).name.split('(')[1]] = (by[b.get(id).name.split('(')[1]] || 0) + (b.get(id).cpu - a.get(id).cpu) / ms * 100
    if (process.env.DETAIL) console.log('    ', JSON.stringify(by, (k, v) => typeof v === 'number' ? +v.toFixed(1) : v))
    return Object.values(by).reduce((x, y) => x + y, 0)
  }
  // An agent at work on a page that changes with each step.
  const who = n > 2 ? 'a2' : 'a0'
  // An agent at work on a page that changes with each step, for four seconds, in ms for a hundred steps. A busy host only makes some
  // of them slower, so the fastest quarter counts.
  const work = async () => JSON.parse((await d.run(n > 2 ? 'a2' : 'a0', `const all = []; const end = Date.now() + 4000
    while (Date.now() < end) { const at = Date.now(); for (let i = 0; i < 100; i++) await page.evaluate(i => { h.textContent = 'Lamp ' + i; return h.getBoundingClientRect().top }, i); all.push(Date.now() - at) }
    return JSON.stringify(all)`)).split('\n')[0])
  const memory = () => {
    const [all, by] = [ticks(), {}]
    for (const id of tree(all, pid)) { const n = all.get(id).name.split('(')[1]; by[n] = (by[n] || 0) + pss([id]) }
    if (process.env.DETAIL) console.log('     MB', JSON.stringify(by, (k, v) => typeof v === 'number' ? Math.round(v) : v))
    // The panel looks which plans are there when it opens, with or without this page.
    return Object.entries(by).reduce((n, [name, mb]) => n + (/codex|claude|cat/.test(name) ? 0 : mb), 0)
  }
  const quarter = all => all.sort((a, b) => a - b)[all.length >> 2]
  const first = memory()
  const p = await c.open('task.html?screen=wall', [1600, 1000])
  await until('all pictures in sight', async () => Object.values(await pictures(p)).filter(v => v[0]).length >= Math.min(n, 20), 20_000)
  const other = await c.tab('about:blank')
  await work()
  // Seen and hidden in turn, so that what else changes with time falls on both.
  const got = { seen: { cpu: [], work: [] }, hidden: { cpu: [], work: [] } }
  let last
  for (let i = 0; i < 4; i++) {
    const how = i % 2 ? 'hidden' : 'seen'
    await c.send('Target.activateTarget', { targetId: how === 'seen' ? p.target : other.target })
    await sleep(how === 'seen' ? 2000 : 6000) // a cast that waits for a change ends within five seconds
    got[how].cpu.push(await load(3000))
    got[how].work.push(...(await work()))
    if (how === 'seen') last = memory()
  }
  const { seen, hidden } = got
  console.log(`${String(n).padStart(2)} sessions   processor ${quarter(hidden.cpu).toFixed(1)} % of one hidden, ${quarter(seen.cpu).toFixed(1)} % seen   memory ${first.toFixed(0)} MB before, ${last.toFixed(0)} MB seen   a hundred steps of an agent ${quarter(hidden.work).toFixed(0)} ms hidden, ${quarter(seen.work).toFixed(0)} ms seen`)
}

const given = process.argv.slice(2)
const measuring = given[0] === '--measure'
const chosen = measuring ? (given.length > 1 ? given.slice(1) : ['1', '10', '30']).map(n => ({ name: n + ' sessions', f: (d, c, s) => measure(d, c, s, +n) })) : tests.filter(t => (given.length ? given.some(w => t.name.includes(w)) : !t.name.startsWith('LOOK')))
let failed = 0
// A run that is cut off leaves no browsers behind.
const running = new Set()
for (const sign of ['SIGTERM', 'SIGINT']) process.on(sign, () => Promise.all([...running].map(d => d.cli('stop', '--force'))).then(() => process.exit(1)))
async function one({ name, f }) {
  const home = mkdtempSync(join(tmpdir(), 'bl-wall-'))
  const at = Date.now()
  const d = new Daemon(home)
  let c
  try {
    running.add(d)
    c = await Chrome.start({ home, size: '1650,1040', bin: BIN })
    const late = sleep(measuring ? 110_000 : 80_000).then(() => Promise.reject(new Error('It took too long.')))
    late.catch(() => {})
    await Promise.race([f(d, c, await new Site().open()), late])
    if (!measuring) console.log(`ok   ${name} (${((Date.now() - at) / 1000).toFixed(1)} s)`)
  } catch (e) {
    failed++
    console.log(`FAIL ${name}\n     ${String(e.stack || e).split('\n').slice(0, 8).join('\n     ')}`)
    if (c && process.env.SHOTS) for (const t of (await c.targets()).filter(t => t.type === 'page' && t.url.includes('task.html'))) await (await c.attach(x => x.targetId === t.targetId)).shot(join(process.env.SHOTS, `fail-${name.slice(0, 12)}.png`)).catch(() => {})
  } finally {
    await c?.close().catch(() => {})
    await d.cli('stop', '--force')
    running.delete(d)
    rmSync(home, { recursive: true, force: true })
  }
}
// Three at a time, each with a daemon and a Chrome of its own. What is measured has the machine to itself.
beside.part = measuring ? 0 : 1
const left = [...chosen]
await Promise.all(Array.from({ length: measuring ? 1 : 3 }, async () => { for (let t; (t = left.shift()); ) await one(t) }))
process.exit(failed ? 1 : 0)
