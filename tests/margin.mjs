// Marks, the reading view and going to a source, in a real Chrome against the real daemon, with sites on this computer.
// `node tests/margin.mjs [part of a name]…`. With SHOTS=folder it also keeps pictures.
import assert from 'node:assert/strict'
import { mkdirSync, readFileSync, readdirSync, writeFileSync } from 'node:fs'
import { createServer } from 'node:http'
import { join } from 'node:path'
import { sleep, until } from './panel.chrome.mjs'
import { has, lacks, look, measured, push, run, shots, sound, test } from './panel.real.mjs'

const lorem = i => `Paragraph ${i} says that slate roofs number ${i} were laid by hand in the year ${1700 + i}, when nails were dear.`
const SVG = `<svg width="300" height="120" onload="window.bad=1"><script>window.bad=1</script><rect width="300" height="120" fill="#ccd"/><text x="20" y="60">Drawing</text></svg>`
const article = ({ price = '40 euros', gone = false, late = false } = {}) => `<!doctype html><html lang=en><title>How roofs are laid | The Roof Paper</title><script>window.spied=[];addEventListener('keydown',e=>spied.push(e.key),true)</script><style>body{font-family:serif;margin:0}nav,footer{background:#eee;padding:20px}main{max-width:700px;margin:auto}</style>
<nav><a href=/>Home</a> <a href=/about>About</a> Slate lasts a century. </nav><main><article id=art><h1>How roofs are laid</h1>
${gone ? '' : `<p id=first>Slate lasts a <b>century</b>. Dr. Smith measured it in 1912, and paid ${price} for each square metre of the roof. Tiles are cheaper.</p>`}
<figure><img id=pic src=/pic.png width=320 height=160 alt="A roof"><figcaption>A roof in the rain</figcaption></figure>
<pre><code>def lay(row):\n    return row + 1\n\nprint(lay(1))</code><button>Copy</button></pre>
${SVG}<p>See <a href="#end">the end</a> and <a href="javascript:window.bad=1">this</a>. The formula is <span class=katex><span style="position:absolute;clip:rect(1px,1px,1px,1px)"><math><mi>x</mi><mo>+</mo><mn>1</mn></math></span><span aria-hidden=true>x+1</span></span>.</p>
${Array.from({ length: 40 }, (_, i) => `<p id=p${i}>${lorem(i)}</p>`).join('')}<h2 id=end>The end</h2><p>That is all there is.</p></article></main><footer>Subscribe to our letters</footer>
<script>window.keys=[];document.addEventListener('keydown',e=>keys.push(e.key))
${late ? "const a=art;a.remove();setTimeout(()=>document.querySelector('main').append(a),900)" : ''}</script>`
let page = {}
const png = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==', 'base64')
const site = createServer((q, s) => {
  const { pathname } = new URL(q.url, 'http://x')
  if (pathname === '/pic.png') return s.writeHead(200, { 'content-type': 'image/png' }).end(png)
  if (pathname !== '/text') s.writeHead(200, { 'content-type': 'text/html; charset=utf-8', 'content-security-policy': pathname === '/strict' ? "default-src 'none'; script-src 'unsafe-inline'; img-src 'self'" : '' })
  if (pathname === '/app') return s.end(`<!doctype html><title>App</title><main id=m></main><script>const views={'/app':'The first view speaks about copper gutters and their price.','/app/two':'The second view speaks about lead flashing and who may solder it.'};const draw=()=>{m.innerHTML='<p>'+views[location.pathname]+'</p>'};draw();window.go=p=>{history.pushState(null,'',p);draw()}</script>`)
  if (pathname === '/table') return s.end(`<!doctype html><html lang=ar dir=rtl><title>Table</title><main><h1>Roofs</h1><p>${lorem(1).repeat(20)}</p><table class="wikitable sticky-header"><thead><tr class="header"><th>Country</th><th>Roofs</th></tr></thead><tr><td>Wales</td><td>1912</td></tr></table><table class="sidebar"><tr><td>Other pages</td></tr></table></main>`)
  if (pathname === '/text') return s.writeHead(200, { 'content-type': 'text/plain' }).end(lorem(1).repeat(40))
  if (pathname === '/old') return s.end(`<title>Old</title><body text="#000000"><p>${lorem(1).repeat(20)}</p><table><tr><th>Year</th></tr><tr><td>Slate 1912</td></tr></table>`)
  if (pathname === '/thread') return s.end(`<!doctype html><title>A thread</title><table>${Array.from({ length: 30 }, (_, i) => `<tr><td>user${i}</td><td><div class="comment"><p>${lorem(i).repeat(i === 7 ? 6 : 2)}</p></div></td></tr>`).join('')}</table>`)
  if (pathname === '/short') return s.end('<title>Short</title><p>Hello.</p>')
  s.end(article(page))
}).listen(0, '127.0.0.1')
await new Promise(done => site.once('listening', done))
const at = `http://127.0.0.1:${site.address().port}`

// ---- helpers. What we add to a page can't be seen by its scripts, so it is read as Chrome's accessibility tree and as painted words.
const painted = (p, name = 'bl-mark') => p.run(`[...(CSS.highlights.get(${JSON.stringify(name)}) || [])].map(String)`)
const point = async (p, selector, dx = 20, dy = 10) => {
  const [x, y] = await p.run(`(() => { const r = document.querySelector(${JSON.stringify(selector)}).getBoundingClientRect(); return [r.x + ${dx}, r.y + ${dy}] })()`)
  await p.cdp('Input.dispatchMouseEvent', { type: 'mouseMoved', x, y })
}
const click = async (p, x, y) => { for (const type of ['mousePressed', 'mouseReleased']) await p.cdp('Input.dispatchMouseEvent', { type, x, y, button: 'left', clickCount: 1 }) }
const read = async p => (await p.cdp('Accessibility.getFullAXTree')).nodes.filter(n => !n.ignored)
const says = (p, words) => until(words, async () => (await read(p)).some(n => `${n.name?.value} ${n.value?.value}`.includes(words)))
const marks = async d => (await d.call('margin.list')).pages.flatMap(p => p.marks)
const press = async (p, name) => {
  const n = await until(name, async () => (await read(p)).find(n => /button|link/.test(n.role?.value) && n.name?.value.startsWith(name)))
  const { model } = await p.cdp('DOM.getBoxModel', { backendNodeId: n.backendDOMNodeId })
  const [x, y, , , x2, y2] = model.content
  await click(p, (x + x2) / 2, (y + y2) / 2)
}
const open = async (c, path = '/roofs') => { const p = await c.tab(at + path); await p.size(1200, 900); await p.cdp('Page.bringToFront'); await sleep(250); return p }

test('a key marks the sentence under the mouse, and it is there at the next visit', async (d, c) => {
  page = {}
  const folder = join(d.home, 'Notes')
  await d.call('margin.folder', { path: folder })
  let p = await open(c)
  await point(p, '#first', 200)
  const t = Date.now()
  await p.key('Alt+Shift+m')
  await until('painted', async () => (await painted(p)).length)
  measured('first mark on a page, from the key to the paint', `${Date.now() - t} ms`)
  assert.deepEqual(await painted(p), ['Dr. Smith measured it in 1912, and paid 40 euros for each square metre of the roof.'])
  const [m] = await until('kept', async () => (await marks(d)).length && marks(d))
  assert.equal(m.quote, 'Dr. Smith measured it in 1912, and paid 40 euros for each square metre of the roof.')
  assert.match(readFileSync(join(folder, 'How roofs are laid The Roof Paper.md'), 'utf8'), /> Dr\. Smith .* roof\. \^m/)
  assert.deepEqual(await p.run('keys.filter(k => /m/i.test(k))'), [], 'the page doesn’t hear the key')
  await p.close()
  // Without the daemon.
  d.stop()
  p = await open(c, '/roofs?utm_source=letter#p3')
  await until('there again', async () => (await painted(p))[0] === m.quote)
  assert.deepEqual(p.errors, [])
})

test('a note, a second press, undo, and marks made while bloodline is away', async (d, c) => {
  page = {}
  const p = await open(c)
  await point(p, '#p1')
  await p.key('Alt+Shift+n')
  await until('the note', async () => (await read(p)).some(n => n.role?.value === 'textbox' && n.name?.value === 'Your note'))
  await p.type('ask Ana')
  await p.key('Enter')
  await until('kept', async () => (await marks(d))[0]?.note === 'ask Ana')
  assert(!(await read(p)).some(n => n.role?.value === 'status' && /folder/.test(n.name?.value)), 'without a folder nothing is missing')
  assert.deepEqual(await p.run(`keys.filter(k => !/Alt|Shift/.test(k))`), [], 'what he writes isn’t the page’s')
  assert.deepEqual(await p.run(`spied.filter(k => !/Alt|Shift/.test(k))`), [], 'not even for one that listens first')
  // A click on the mark opens it again.
  const [x, y] = await p.run(`(() => { const r = [...CSS.highlights.get('bl-mark')][0].getBoundingClientRect(); return [r.x + 30, r.y + 8] })()`)
  await click(p, x, y)
  await says(p, 'ask Ana')
  if (shots) await p.shot(join(shots, 'MARGIN-page-note.png'))
  await p.key('Escape')
  // The same key again takes one without a note away, and Undo brings it back.
  await point(p, '#p2')
  await p.key('Alt+Shift+m')
  await until('two', async () => (await marks(d)).length === 2)
  await p.key('Alt+Shift+m')
  await until('one', async () => (await marks(d)).length === 1)
  await press(p, 'Undo')
  await until('two again', async () => (await marks(d)).length === 2)
  assert.equal((await painted(p)).length, 2)
})

test('the page changed a little, or the sentence is gone', async (d, c) => {
  page = {}
  let p = await open(c)
  await point(p, '#first', 200)
  await p.key('Alt+Shift+m')
  await until('kept', async () => (await marks(d)).length === 1)
  await p.close()
  page = { price: '55 euros', late: true }
  p = await open(c)
  await until('found', async () => (await painted(p, 'bl-mark-changed')).length === 1)
  assert.deepEqual(await painted(p, 'bl-mark-changed'), ['Dr. Smith measured it in 1912, and paid 55 euros for each square metre of the roof.'])
  await until('said', async () => (await marks(d))[0].state === 'changed', 12_000)
  await p.close()
  page = { gone: true }
  p = await open(c)
  await until('gone', async () => (await marks(d))[0].state === 'gone', 12_000)
  assert.deepEqual([await painted(p), await painted(p, 'bl-mark-changed')], [[], []])
  assert.match((await marks(d))[0].quote, /40 euros/)
  const s = await c.open('task.html?screen=margin', [380, 800])
  await has(s, 'No longer on the page.')
}, { limit: 90_000 })

test('an app that changes its address, and a page with a strict policy', async (d, c) => {
  const p = await open(c, '/app')
  await point(p, 'p')
  await p.key('Alt+Shift+m')
  await until('one', async () => (await painted(p)).length === 1)
  await p.run(`go('/app/two')`)
  await until('none', async () => (await painted(p)).length === 0)
  await point(p, 'p')
  await p.key('Alt+Shift+m')
  await until('the other', async () => (await painted(p))[0]?.startsWith('The second'))
  await p.run(`go('/app')`)
  await until('the first again', async () => (await painted(p))[0]?.startsWith('The first'))
  await until('two pages', async () => (await d.call('margin.list')).pages.length === 2)
  page = {}
  const q = await open(c, '/strict')
  await point(q, '#first', 200)
  await q.key('Alt+Shift+m')
  await until('painted', async () => (await painted(q)).length === 1)
  await q.key('Alt+Shift+r')
  await says(q, 'Reading view')
})

test('the reading view keeps pictures, code and his place, and nothing that acts', async (d, c) => {
  page = {}
  const p = await open(c)
  await p.run(`p20.scrollIntoView(); delete window.bad`) // its own script has run
  const t = Date.now()
  await p.key('Alt+Shift+r')
  await says(p, 'Reading view')
  measured('reading view, from the key', `${Date.now() - t} ms`)
  const all = (await read(p)).map(n => n.name?.value || '').join('\n')
  for (const words of ['A roof', 'return row + 1', 'Drawing', 'That is all there is.']) assert(all.includes(words), words)
  for (const words of ['Subscribe', 'Copy', 'About']) assert(!all.split('\n').includes(words) && !all.includes(`)${words}`), words)
  assert.equal(await p.run('window.bad'), undefined)
  if (shots) await p.shot(join(shots, 'MARGIN-reading-place.png'))
  // He begins at the paragraph he had before him.
  const top = async () => p.run(`(() => { const e = document.elementFromPoint(600, 100); return e?.tagName })()`)
  await top()
  // The sentence under the mouse, with one letter, and a note in the margin.
  await p.cdp('Input.dispatchMouseEvent', { type: 'mouseMoved', x: 600, y: 92 })
  await p.key('n')
  await until('the note', async () => (await read(p)).some(n => n.role?.value === 'textbox'))
  await p.type('mr')
  await p.key('Enter')
  const [m] = await until('kept', async () => (await marks(d))[0]?.note === 'mr' && marks(d))
  assert.match(m.quote, /^Paragraph (19|20|21) /)
  await says(p, 'mr')
  if (shots) await p.shot(join(shots, 'MARGIN-reading-note.png'))
  // On to the end: the page follows.
  await p.key('End')
  await sleep(100)
  await p.key('Escape')
  await until('closed', async () => !(await read(p)).some(n => n.name?.value === 'Reading view'))
  assert(await p.run('p38.getBoundingClientRect().top < innerHeight'), 'the page is where he stopped')
  assert.equal((await painted(p)).length, 1, 'the mark is on the page too')
  assert.deepEqual(await p.run(`keys.filter(k => !/Alt|Shift/.test(k))`), [])
  const q = await open(c, '/short')
  await q.key('Alt+Shift+r')
  await says(q, 'no longer text on this page')
  assert.deepEqual(p.errors, [])
})

test('the reading view keeps a table whose head stays in view, and its own bar reads from left to right on an Arabic page', async (d, c) => {
  const p = await open(c, '/table')
  await p.key('Alt+Shift+r')
  await says(p, 'Reading view')
  const all = await read(p)
  const view = all.slice(all.findIndex(n => n.name?.value === 'Reading view'))
  for (const words of ['Country', 'Wales', '1912']) assert(view.some(n => n.name?.value === words), words)
  assert(!view.some(n => n.name?.value === 'Other pages'))
  const x = async name => (await p.cdp('DOM.getBoxModel', { backendNodeId: view.find(n => n.role?.value === 'button' && n.name?.value.startsWith(name)).backendDOMNodeId })).model.content[0]
  assert(await x('Mark') < await x('Close'))
})

test('the reading view of a discussion has all of it, not the longest comment', async (d, c) => {
  const p = await open(c, '/thread')
  await p.key('Alt+Shift+r')
  await says(p, 'Reading view')
  const all = await read(p)
  const view = all.slice(all.findIndex(n => n.name?.value === 'Reading view')).map(n => n.name?.value).join(' ')
  for (const i of [0, 7, 29]) assert(view.includes(`roofs number ${i} `), `comment ${i}`)
})

test('a table of an old page can be read in the reading view of a dark desktop', async (d, c) => {
  const p = await open(c, '/old')
  await p.look(['prefers-color-scheme', 'dark'])
  await p.key('Alt+Shift+r')
  await says(p, 'Reading view')
  const cell = (await read(p)).filter(n => n.name?.value === 'Slate 1912' && n.backendDOMNodeId).at(-1)
  const { object } = await p.cdp('DOM.resolveNode', { backendNodeId: cell.backendDOMNodeId })
  const { result } = await p.cdp('Runtime.callFunctionOn', { objectId: object.objectId, functionDeclaration: 'function () { return getComputedStyle(this.closest ? this : this.parentElement).color }', returnByValue: true })
  assert.notEqual(result.value, 'rgb(0, 0, 0)')
})

test('the lines of a text file end where the reading view does', async (d, c) => {
  const p = await open(c, '/text')
  await p.key('Alt+Shift+r')
  await says(p, 'Reading view')
  const all = await read(p)
  const text = all.slice(all.findIndex(n => n.name?.value === 'Reading view')).find(n => n.role?.value === 'StaticText' && n.name?.value.startsWith('Paragraph 1'))
  const { model } = await p.cdp('DOM.getBoxModel', { backendNodeId: text.backendDOMNodeId })
  assert(model.width < 1200, `${model.width}`)
})

test('he goes on where he stopped, at another visit', async (d, c) => {
  page = {}
  let p = await open(c)
  await p.key('Alt+Shift+r')
  await says(p, 'Reading view')
  for (let i = 0; i < 2; i++) await p.key('PageDown'), await sleep(250)
  await p.key('Escape')
  await sleep(200)
  await p.close()
  p = await open(c)
  await p.key('Alt+Shift+r')
  await says(p, 'You stopped here last time.')
  await press(p, 'From the start')
})

test('a source opens the page at the words, for a moment', async (d, c) => {
  page = {}
  const t = await d.call('task.new', { title: 'Roofs', text: 'What did it cost?', engine: 'none' })
  const say = text => d.sql('INSERT INTO message(task,at,role,state,text,data) VALUES(?,?,?,?,?,?)', t.id, Date.now() / 1000, 'agent', 'done', text, '{}')
  say(`It cost 40 euros [The Roof Paper](${at}/roofs "Dr. Smith measured it in 1912, and paid 40 euros"). Laid (by hand) [there](${at}/roofs "in the year 1730, when nails (dear)") and [nowhere](${at}/roofs "The moon is made of green cheese, says the mayor").`)
  const s = await c.open(`task.html?id=${t.id}`, [420, 800])
  await has(s, 'It cost 40 euros')
  await s.click('a[data-quote]')
  const p = await c.attach(x => x.url.startsWith(at + '/roofs'))
  await until('shown', async () => (await painted(p, 'bl-here')).length)
  assert.deepEqual(await painted(p, 'bl-here'), ['Dr. Smith measured it in 1912, and paid 40 euros'])
  if (shots) await p.shot(join(shots, 'MARGIN-source.png'))
  await until('and gone again', async () => !(await painted(p, 'bl-here')).length, 9000)
  // The second goes to the same tab. The model wrote it a little differently.
  await s.cdp('Page.bringToFront')
  await s.press('the second', `document.querySelectorAll('a[data-quote]')[1]`)
  await until('shown', async () => (await painted(p, 'bl-here'))[0]?.includes('in the year 1730, when nails'))
  assert(await p.run(`(() => { const r = p30.getBoundingClientRect(); return r.top > 0 && r.bottom < innerHeight })()`))
  assert.equal((await c.targets()).filter(x => x.type === 'page' && x.url.startsWith(at)).length, 1)
  await s.cdp('Page.bringToFront')
  await s.run(`document.querySelectorAll('a[data-quote]')[2].click()`)
  await says(p, 'These words aren’t on this page')
  assert.equal((await marks(d)).length, 0, 'a source is no mark')
})

test('in a talk of 160 messages sources and tables are there at once, stay in place, and work at both ends', async (d, c) => {
  page = {}
  const t = await d.call('task.new', { title: 'Long', text: '', engine: 'none' })
  const at_ = Date.now() / 1000 - 9000
  const say = (i, role, text, data = '{}') => d.sql('INSERT INTO message(task,at,role,state,text,data) VALUES(?,?,?,?,?,?)', t.id, at_ + i, role, 'done', text, data)
  const cited = n => `It says so [The Roof Paper](${at}/roofs "in the year ${1700 + n}, when nails were dear").`
  for (let i = 0; i < 160; i++) i % 2 ? say(i, 'agent', i === 159 ? cited(30) + '\n\n' + 'A line that follows. '.repeat(40) : i === 1 ? cited(12) : `Answer ${i}. ` + 'More of it. '.repeat(20)) : say(i, 'user', `Question ${i}`)
  say(160, 'agent', '', JSON.stringify({ rows: [{ name: 'Slate', price: 40 }, { name: 'Tile', price: 12 }] }))
  const s = await c.open(`task.html?id=${t.id}`, [420, 800])
  await until('the table', () => s.run(`[...document.querySelectorAll('#talk table')].at(-1)?.getBoundingClientRect().top < innerHeight`))
  const place = () => s.run(`Math.round([...document.querySelectorAll('#talk a[data-quote]')].at(-1).getBoundingClientRect().top)`)
  const first = await place()
  await until('all of what came is drawn', () => s.run(`document.querySelectorAll('#talk [data-message]').length >= 50`))
  await sleep(400)
  assert(Math.abs((await place()) - first) <= 1, 'what comes above moves nothing')
  // To the very first, a part at a time.
  await until('the first', async () => (await s.run(`talk.scrollTop = 0, document.querySelectorAll('#talk [data-message]').length`)) === 161, 20_000)
  await s.press('the first source', `document.querySelector('#talk a[data-quote]')`)
  const p = await c.attach(x => x.url.startsWith(at + '/roofs'))
  await until('shown', async () => (await painted(p, 'bl-here'))[0]?.includes('1712, when nails'))
  assert.deepEqual(s.errors, [])
})

test('the list: search, edit, take away, folder and who may read', async (d, c) => {
  page = {}
  const project = await d.call('project.put', { name: 'Roof repair' })
  const put = (i, more) => d.call('margin.put', { id: `m${i}`, url: `${at}/roofs`, title: 'How roofs are laid', quote: lorem(i), at: i / 40, ...more })
  const s0 = await c.open('task.html?screen=margin', [380, 800])
  await has(s0, 'Nothing is marked yet.')
  await sound(s0)
  if (shots) await s0.shot(join(shots, 'MARGIN-list-empty.png'))
  await s0.close()
  await put(3, { note: 'Ask Ana about nails' })
  await put(5)
  await d.call('margin.put', { id: 'm99', url: 'https://b.example/x', title: '<b>Copper</b> gutters', quote: 'Copper turns green.', made: 1 })
  await d.call('margin.set', { id: 'm99', state: 'gone' })
  await look(c, 'task.html?screen=margin', 'MARGIN-list')
  const s = await c.open('task.html?screen=margin', [380, 800])
  await has(s, '3 marks on 2 pages.')
  await sound(s)
  await s.type('nails ana')
  await has(s, '1 mark with these words.')
  await lacks(s, 'Copper turns')
  await s.key('Escape')
  await has(s, 'Copper turns green.')
  // A note, with real keys.
  await push(s, 'Add note', '[data-mark=m5]')
  await s.type('second thoughts')
  await s.key('Enter')
  await until('kept', async () => (await marks(d)).find(m => m.id === 'm5').note === 'second thoughts')
  await push(s, 'Delete', '[data-mark=m99]')
  await until('gone', async () => (await marks(d)).length === 2)
  await push(s, 'Undo', '#tip')
  await until('back', async () => (await marks(d)).length === 3)
  // Files, in a new folder.
  mkdirSync(join(d.home, 'Notes'))
  await s.click('[aria-label="Folder for the files"]')
  await s.insert('~/Notes/Marks')
  await s.key('Enter')
  await has(s, 'One file for each page.')
  assert.equal(readdirSync(join(d.home, 'Notes/Marks')).length, 2)
  // Changed in the file, it is changed here.
  const file = join(d.home, 'Notes/Marks/How roofs are laid.md')
  writeFileSync(file, readFileSync(file, 'utf8').replace('second thoughts', 'third thoughts'))
  await s.reload('?screen=margin')
  await has(s, 'third thoughts')
  await s.click(`.may input`)
  await until('allowed', async () => (await d.call('margin.list')).projects[0] === project.id)
  // The words are a way to the page.
  await s.click('[data-mark=m5] .quoted')
  const p = await c.attach(x => x.url.startsWith(at + '/roofs'))
  await until('shown', async () => (await painted(p, 'bl-here'))[0] === lorem(5))
  await until('and marked', async () => (await painted(p)).length === 2)
})

test('his colours, a note beside its words, and what he had forgotten', async (d, c) => {
  page = {}
  const theme = join(d.home, '.local/state/omarchy/current/theme')
  mkdirSync(theme, { recursive: true })
  const paint = (bg, fg, accent) => writeFileSync(join(theme, 'colors.toml'), `background = "${bg}"\nforeground = "${fg}"\naccent = "${accent}"\n`)
  paint('#1a1b26', '#a9b1d6', '#7aa2f7')
  await d.call('desk.look')
  const p = await open(c)
  await point(p, '#first', 200)
  await p.key('Alt+Shift+n')
  await until('the note', async () => (await read(p)).some(n => n.role?.value === 'textbox'))
  await p.type('Is that the price with the nails')
  await p.key('Enter')
  await until('kept', async () => (await marks(d))[0]?.note.length > 9)
  await p.key('Alt+Shift+r')
  await says(p, 'Is that the price with the nails')
  const colour = async () => { const { data } = await p.cdp('Page.captureScreenshot', { format: 'png', clip: { x: 5, y: 300, width: 1, height: 1, scale: 1 } }); return c.worker.run(`(async () => { const b = await createImageBitmap(new Blob([Uint8Array.fromBase64('${data}')], { type: 'image/png' })); const x = new OffscreenCanvas(1, 1).getContext('2d'); x.drawImage(b, 0, 0); return '#' + [...x.getImageData(0, 0, 1, 1).data].slice(0, 3).map(v => v.toString(16).padStart(2, '0')).join('') })()`) }
  await until('his background', async () => (await colour()) === '#1a1b26')
  if (shots) await p.shot(join(shots, 'MARGIN-reading-dark.png'))
  await p.key('Escape')
  paint('#faf4ed', '#575279', '#56949f')
  await d.call('desk.look')
  await p.key('Alt+Shift+r')
  await until('the new one', async () => (await colour()) === '#faf4ed')
  if (shots) await p.shot(join(shots, 'MARGIN-reading-light.png'))
  await p.size(520, 800)
  if (shots) await sleep(200), await p.shot(join(shots, 'MARGIN-reading-narrow.png'))
  await p.key('Escape')
  // Forgotten in the daemon: the copy in Chrome goes too, also from its files.
  await d.call('history.forget', { domain: '127.0.0.1' })
  await until('no mark on the page', async () => (await painted(p)).length === 0, 12_000)
  const left = await c.worker.run(`chrome.storage.local.get().then(all => Object.keys(all).filter(k => /^(mark:http|place:)/.test(k)))`)
  assert.deepEqual(left, [])
})

test('marks made while pages are kept private wait in Chrome', async (d, c) => {
  page = {}
  const p = await open(c)
  const s = await c.open('task.html', [380, 800])
  const turn = off => s.run(`Promise.all([import('./pages.js'), import('./link.js')]).then(([p, l]) => p.turn(${off}, l.call))`)
  await turn(true)
  await p.cdp('Page.bringToFront')
  await point(p, '#p1')
  await p.key('Alt+Shift+m')
  await says(p, 'Kept in this Chrome for now.')
  assert.equal((await painted(p)).length, 1)
  assert.equal((await marks(d)).length, 0, 'nothing left the browser')
  await turn(false)
  await p.cdp('Page.bringToFront')
  await point(p, '#p2')
  await p.key('Alt+Shift+m')
  await until('both', async () => (await marks(d)).length === 2)
})

await run()
