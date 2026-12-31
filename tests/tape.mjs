// The tape in the panel: real Chrome, the real daemon, a real page in the agent's own Chrome. Only the plan is a stand-in.
// `node tests/tape.mjs [part of a name]…`, with SHOTS=folder for pictures of the screens.
import assert from 'node:assert/strict'
import { copyFileSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from 'node:fs'
import { createServer } from 'node:http'
import { join } from 'node:path'
import { root, sleep, until } from './panel.chrome.mjs'
import { has, measured, push, run, shots, sound, test } from './panel.real.mjs'

// The plan of do.rs: it does the steps that stand in a file.
const plan = readFileSync(join(root, 'tests/do.rs'), 'utf8').split("install('claude',r'''")[1].split("''')")[0]
const how = { bins: { claude: plan } }

const SHOP = `<title>Shop</title><style>body{font:17px sans-serif;margin:30px}input,select,button{font:inherit;padding:6px;margin:6px}</style><h1>Mugs and more</h1><p>Signed in as Pat Moss, pat@example.com</p>
<form action=/order method=post><section><label>Name <input name=name></label><button type=button onclick="this.parentNode.hidden=true;document.querySelector('div').hidden=false">Next</button></section>
<div hidden><label>Colour <select name=colour><option>Red<option>Blue</select></label><button>Order the mug</button></div></form><button onclick="fetch('/news')">Join the club</button>`
async function site() {
  const hits = []
  const server = createServer((ask, to) => {
    hits.push(ask.method + ' ' + ask.url)
    to.setHeader('Content-Type', 'text/html').end(ask.url === '/shop' ? SHOP : ask.url === '/order' ? '<body style="font:17px sans-serif;margin:30px"><h1>Thank you</h1><p>Order 1182 is on its way to Pat.</p>' : '<h1>Else</h1>')
  })
  await new Promise(done => server.listen(0, '127.0.0.1', done))
  server.unref()
  return { url: `http://127.0.0.1:${server.address().port}`, hits }
}
const read = url => ['read', { url }]
const press = (steps, more = {}) => ['press', { steps: steps.map(([action, target, value = '']) => ({ action, target, value })), reason: 'He asked for it', ...more }]
/** Lets a task do these steps, says yes to what it asks, and waits until its tape is whole. */
async function does(d, home, text, steps, more = {}) {
  writeFileSync(join(home, 'steps'), JSON.stringify(steps))
  const t = more.task || (await d.call('task.new', { text, engine: 'claude', ...more }))
  await until('the end of the task', async () => {
    for (const q of await d.call('ask.list')) await d.call('ask.answer', { id: q.id, hash: q.hash, choice: 'yes' }).catch(() => {})
    return /done|failed/.test((await d.call('task.get', { id: t.id })).task.state)
  }, 40_000)
  await until('its last picture', async () => (await d.call('tape.get', { task: t.id })).steps.at(-1)?.after)
  return t
}
const chosen = p => p.run(`document.querySelector('.film [aria-selected]')?.querySelector('b').textContent`)
const picture = (p, side = 'after') => p.run(`(() => { const [b, a] = document.querySelectorAll('.tape figure'); const f = ${side === 'after' ? 'a' : 'b'}; const i = f.querySelector('img'); return f.checkVisibility() && !i.hidden && i.complete && i.naturalWidth })()`)
async function screens(p, name) {
  if (!shots) return
  for (const [width, height] of [[380, 740], [1200, 800]])
    for (const scheme of ['light', 'dark']) {
      await p.size(width, height)
      await p.look(['prefers-color-scheme', scheme])
      await sleep(250)
      await p.shot(join(shots, `TAPE-${name}-${width}-${scheme}.png`))
    }
  await p.look(['prefers-color-scheme', 'light'])
  await p.size(380, 740)
  await sleep(150)
}

test('TAPE from the task to the step that went wrong, with the keyboard alone', async (d, c) => {
  await d.call('engine.enable', { id: 'claude' })
  const s = await site()
  const shop = s.url + '/shop'
  const t = await does(d, d.home, `Order a blue mug for Pat at ${shop}`, [read(shop), read(shop), press([['fill', 'Name', 'Pat'], ['click', 'Next'], ['choose', 'Colour', 'Blue']], { button: 'Order the mug' }), press([['click', 'Track it']])])
  const p = await c.open('task.html?id=' + t.id, [380, 740])
  await has(p, 'What it did: 7 steps, 1 went wrong')
  if (shots) await p.shot(join(shots, 'TAPE-door-380-light.png'))
  await p.key('Alt+s')
  await until('the step that went wrong', async () => (await chosen(p)) === 'Tried to press “Track it”')
  assert.match(await p.text('.says'), /It didn’t find this on the page/)
  await until('its picture', () => picture(p))
  await screens(p, 'wrong')
  await p.key('ArrowUp')
  await until('the order', async () => (await chosen(p)) === 'Pressed “Order the mug”')
  assert.match(await p.text('.says'), /Sent, HTTP 200, with your yes, after \d+ s/)
  await p.key('ArrowLeft')
  await until('the page he said yes to', () => picture(p, 'before'))
  assert(await p.run(`document.querySelector('.tape figure i').getBoundingClientRect().width > 20`), 'the button is marked')
  await screens(p, 'sent')
  await push(p, 'Do it again from here', '.tape')
  await has(p, 'that goes out a second time', 'dialog')
  if (shots) await p.shot(join(shots, 'TAPE-twice-380-light.png'))
  await p.key('Escape')
  await until('the steps', () => p.run(`!document.querySelector('dialog') && document.activeElement.className === 'film'`))
  await p.key('Shift+ArrowDown')
  assert.equal(await chosen(p), 'Tried to press “Track it”')
  await p.key('Shift+ArrowDown')
  assert.equal(await chosen(p), `Opened ${shop.slice(7)}`)
  assert.match(await p.text('.says'), /It did this before/)
  await p.key('Home')
  assert.match(await p.text('.film [aria-selected]'), /^1\s+Opened/)
  await sound(p)
  await p.key('Escape')
  await until('the task again', async () => (await p.text('#title')).startsWith('Order a blue mug') && (await p.text('#talk')).includes('What it did'))
}, how)

test('TAPE a rule in his words, the step again, and the way back', async (d, c) => {
  await d.call('engine.enable', { id: 'claude' })
  const s = await site()
  const shop = s.url + '/shop'
  const project = await d.call('project.put', { name: 'Mugs' })
  const steps = [read(shop), press([['click', 'Join the club']]), press([['fill', 'Name', 'Pat']])]
  const t = await does(d, d.home, `Look around at ${shop}`, steps, { project: project.id })
  assert(s.hits.includes('GET /news'))
  const p = await c.open('task.html?id=' + t.id, [380, 740])
  await has(p, 'What it did: 3 steps')
  await p.key('Alt+s')
  await until('the steps', async () => (await chosen(p))?.startsWith('Typed'))
  await p.key('ArrowUp')
  await push(p, 'Never do this step again', '.tape')
  await until('the words', async () => (await p.run('document.activeElement.value')) === `Never press “Join the club” on ${s.url.slice(7)}.`)
  if (shots) await p.shot(join(shots, 'TAPE-rule-380-light.png'))
  await p.insert('Never join any club.')
  await p.key('Enter')
  await has(p, 'Never again in Mugs')
  await has(p, 'Never join any club.')
  s.hits.length = 0
  await push(p, 'Do it again from here', '.tape')
  await until('the field', async () => (await p.run('document.activeElement.tagName')) === 'TEXTAREA')
  if (shots) await p.shot(join(shots, 'TAPE-again-380-light.png'))
  await p.insert('Without the club this time')
  await p.key('Enter')
  await has(p, 'Do it again from step 2, on ' + shop)
  await has(p, 'Without the club this time')
  assert(!(await p.text('#talk')).includes('untrusted_data'), 'what goes along for the agent is not shown as his words')
  await does(d, d.home, '', steps, { task: t })
  assert(s.hits.includes('GET /shop') && !s.hits.includes('GET /news'), String(s.hits))
  await p.key('Alt+s')
  await until('what was refused', async () => (await chosen(p)) === 'Tried to press “Join the club”')
  assert.match(await p.text('.says'), /The user said: Never join any club\./)
  await push(p, 'Allow it again', '.rules')
  await until('no rule', async () => (await d.call('tape.get', { task: t.id })).rules.length === 0)
  await push(p, 'Forget', '.tape')
  await push(p, 'Forget it', 'dialog')
  await has(p, 'There is nothing on the tape.')
  if (shots) await p.shot(join(shots, 'TAPE-empty-380-light.png'))
  assert.deepEqual(readdirSync(join(d.home, 'tape')), [])
}, how)

test('TAPE a file for somebody else: seen first, without names, and it asks nobody for anything', async (d, c) => {
  await d.call('engine.enable', { id: 'claude' })
  const s = await site()
  const shop = s.url + '/shop'
  const t = await does(d, d.home, `Order one for pat@example.com at ${shop}`, [read(shop), press([['fill', 'Name', 'Quartz Moss'], ['click', 'Next']], { button: 'Order the mug' })])
  const down = join(d.home, 'down')
  mkdirSync(down)
  await c.send('Browser.setDownloadBehavior', { behavior: 'allow', downloadPath: down })
  const p = await c.open('task.html?screen=tape&of=' + t.id, [380, 740])
  await until('the pictures', async () => (await picture(p)) || Promise.reject(new Error(await p.text('#talk'))))
  await push(p, 'Save as a file', '.tape')
  const paper = `document.querySelector('.paper').shadowRoot`
  await until('the file', () => p.run(`!!document.querySelector('.paper')`))
  assert.equal(readdirSync(down).length, 0, 'nothing is saved before he has seen it')
  await until('its pictures', () => p.run(`[...${paper}.querySelectorAll('img')].every(i => i.complete && i.naturalWidth)`))
  if (shots) for (const [w, height] of [[380, 740], [1200, 800]]) (await p.size(w, height), await sleep(200), await p.shot(join(shots, `TAPE-file-${w}-light.png`)))
  // The last step goes out with a click, and one that he took out by mistake comes back.
  await p.press('the last step', `[...${paper}.querySelectorAll('b')].at(-1)`)
  await until('it is gone', async () => (await p.run(`${paper}.querySelectorAll('li').length`)) === 3)
  await push(p, 'Put it back', 'dialog')
  assert.equal(await p.run(`${paper}.querySelectorAll('li').length`), 4)
  await p.press('the first step', `${paper}.querySelector('b')`)
  await push(p, 'Save it', 'dialog')
  const file = await until('the file', () => readdirSync(down).find(f => f.endsWith('.html')))
  const text = readFileSync(join(down, file), 'utf8')
  assert(!/pat@example|Quartz|blob:|<script|hidden/.test(text), text.replace(/base64,[^"]+/g, '').slice(0, 2000))
  assert(text.includes('Sent, HTTP 200') && !text.includes('1. Opened') && /data:image\/webp;base64,\w{100}/.test(text))
  const asked = []
  const q = await c.open('icons/16.png')
  await q.cdp('Network.enable')
  c.heard.add(m => m.sessionId === q.session && m.method === 'Network.requestWillBeSent' && asked.push(m.params.request.url.slice(0, 60)))
  await q.cdp('Page.navigate', { url: 'file://' + join(down, file) })
  await until('it opens by itself', () => q.run(`location.protocol === 'file:' && document.images.length > 1 && [...document.images].every(i => i.naturalWidth)`))
  assert.deepEqual(asked.filter(u => !/^(file|data):/.test(u)), [])
  if (shots) (await q.size(900, 900), await q.shot(join(shots, 'TAPE-saved-900.png')))
  // Where his name and address stood, the picture is grey.
  const grey = await q.run(`(async () => { const c = new OffscreenCanvas(640, 400).getContext('2d'); c.drawImage(document.images[0], 0, 0); const d = c.getImageData(0, 0, 640, 200).data; let n = 0; for (let i = 0; i < d.length; i += 4) if (Math.abs(d[i] - 138) < 6 && Math.abs(d[i + 1] - 138) < 6 && Math.abs(d[i + 2] - 138) < 6) n++; return n })()`)
  assert(grey > 500, `${grey} grey dots`)
}, how)

test('TAPE two hundred steps go by in ten seconds, each with its picture', async (d, c) => {
  await d.call('engine.enable', { id: 'claude' })
  const s = await site()
  const t = await does(d, d.home, `Read ${s.url}/shop`, [read(s.url + '/shop')])
  const [{ after }] = (await d.call('tape.get', { task: t.id })).steps
  const [{ view }] = d.sql('SELECT view FROM tape_picture')
  for (let i = 0; i < 199; i++) {
    copyFileSync(join(d.home, 'tape', after), join(d.home, 'tape', 'copy' + i))
    d.sql('INSERT INTO tape_picture VALUES(?,?,unixepoch(),15000,?,0,?)', 'copy' + i, t.id, s.url, view)
    d.sql(`INSERT INTO tape(id,task,message,ended,kind,label,value,url,error,spot,signed,before,after) VALUES(?,?,(SELECT max(id) FROM message),?,'click',?,'',?,?,'',0,?,?)`, Date.now() * 1000 + i * 1e6, t.id, Date.now() / 1000 + i + 0.5, 'Button ' + i, s.url + '/shop', i === 120 ? 'The site returned HTTP 500.' : null, i ? 'copy' + (i - 1) : after, 'copy' + i)
  }
  const p = await c.open('task.html?id=' + t.id, [380, 740])
  await has(p, '200 steps, 1 went wrong')
  const at = Date.now()
  await p.key('Alt+s')
  await until('the one that went wrong', async () => (await chosen(p)) === 'Tried to press “Button 120”')
  await until('its picture', () => picture(p))
  measured('from the key to the picture of the step that went wrong, ms', Date.now() - at)
  await until('every picture', () => p.run(`performance.now() && document.querySelectorAll('.film .row').length === 200`))
  await p.key('Home')
  if (process.env.PROFILE) await p.cdp('Profiler.enable'), await p.cdp('Profiler.start')
  // One key in each frame, as a held key does it, and in each frame the picture has to be there.
  const got = await p.run(`(async () => {
    const film = document.querySelector('.film'), begun = performance.now()
    let missing = 0
    for (let i = 0; i < 199; i++) {
      film.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true, cancelable: true }))
      await new Promise(done => requestAnimationFrame(done))
      const img = document.querySelectorAll('.tape figure img')[1]
      if (img.hidden || !img.complete) missing++
    }
    return { ms: Math.round(performance.now() - begun), missing }
  })()`)
  if (process.env.PROFILE) {
    const { profile } = await p.cdp('Profiler.stop')
    const [time, name] = [new Map(), new Map(profile.nodes.map(n => [n.id, `${n.callFrame.functionName} ${n.callFrame.url.split('/').at(-1)}:${n.callFrame.lineNumber}`]))]
    profile.samples.forEach((id, i) => time.set(name.get(id), (time.get(name.get(id)) || 0) + profile.timeDeltas[i] / 1000))
    console.log([...time].sort((a, b) => b[1] - a[1]).slice(0, 12).map(([k, v]) => `${Math.round(v)} ms ${k}`).join('\n'))
  }
  measured('199 steps with the arrow key', JSON.stringify(got))
  assert(got.ms < 10_000 && got.missing < 10, JSON.stringify(got))
  assert.equal(await chosen(p), 'Pressed “Button 198”')
  if (shots) await p.shot(join(shots, 'TAPE-long-380-light.png'))
}, how)
await run()
