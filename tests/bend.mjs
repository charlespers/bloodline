// Changes to sites: asked for, seen, kept, there without a flash, off after a redesign, mended, given away. In a real Chrome against
// the real daemon, with a site and a plan of our own. `node tests/bend.mjs [part of a name]…`, with SHOTS=folder also pictures.
import assert from 'node:assert/strict'
import { readdirSync, readFileSync, writeFileSync } from 'node:fs'
import { createServer } from 'node:http'
import { join } from 'node:path'
import { beside, sleep, until } from './panel.chrome.mjs'
import { has, lacks, measured, push, run, shots, sound, test } from './panel.real.mjs'

beside.part = +(process.env.PART || 0)

/** Claude Code that gives the first answer in ~/answers whose words are in the message, and keeps what it was sent. */
const PLAN = `#!/usr/bin/python3
import json,sys,os,time
def emit(**v): print(json.dumps(v),flush=True)
if sys.argv[1]=='auth':
    emit(loggedIn=True,authMethod='claude.ai'); sys.exit()
for line in sys.stdin:
    v=json.loads(line)
    if v['type']=='control_request':
        emit(type='control_response',response=dict(request_id=v['request_id'],subtype='success',response=dict(models=[])))
        continue
    q=v['message']['content']
    emit(type='system',session_id='s'); emit(type='user',uuid=v['uuid'])
    open(os.path.expanduser('~/heard'),'a').write(json.dumps(q)+'\\n')
    said=next((a for k,a in json.load(open(os.path.expanduser('~/answers'))) if k in q.split('<untrusted-page>')[0]),'I would rather not.')
    if isinstance(said,dict) and 'wait' in said: time.sleep(said.pop('wait'))
    emit(type='result',subtype='success',session_id='s',result=said if isinstance(said,str) else json.dumps(said),usage=dict(input_tokens=1,output_tokens=1))
`
const bins = { claude: PLAN }
const links = Array.from({ length: 12 }, (_, i) => `<li><a href="/guide/${i}">Chapter ${'abcdefghijkl'[i].repeat(3)} setup</a>`).join('')
/** A site as sites are: a bar at the side, a column of text, code, a list. `s.html` changes it, as a redesign does. */
async function world() {
  const s = { asked: [], side: 'sidebar', csp: "default-src 'self'; style-src 'unsafe-inline'; script-src 'unsafe-inline'", script: '' }
  const page = u => `<!doctype html><title>Handbook</title><style>
    body{margin:0;font:16px sans-serif} .page{display:grid;grid-template-columns:260px 1fr;gap:20px} .page>.${s.side}{background:#c33;min-height:800px} .words{max-width:420px}
    </style><script>window.saw=[];(function t(){const e=document.querySelector('.page>:first-child');if(e)saw.push(getComputedStyle(document.documentElement).visibility==='hidden'?0:e.offsetWidth);requestAnimationFrame(t)})();${s.script}</script>
    <header class="top">Handbook of the pump</header>
    <div class="page"><div class="${s.side}"><b>Contents of the handbook</b><ul>${links}</ul></div>
    <main class="words"><h1>${u.pathname}</h1><p>How to set it up, and what to do when it stops.</p><pre class="code">install pump\nrun pump</pre><pre class="code">stop pump</pre>
    <a href="?order=new">Newest</a><p id="order">${u.searchParams.get('order') || 'best'}</p>
    <ul class="posts"><li>One <time datetime="2026-01-02">2 Jan</time><li>Two <time datetime="2026-03-02">2 Mar</time><li class="ad">No date<li>Three <time datetime="2026-02-02">2 Feb</time></ul>
    <details><summary>More</summary>Rest</details><form><input type="password" name="p" value="a"><input name="mail" value="ana@shop.example"></form></main></div>`
  const other = () => `<!doctype html><title>Handbook</title><style>body{margin:0}#shell{display:flex}.rail{width:300px;min-height:700px;background:#3a3}</style><div id="shell"><section class="rail">Topics by subject, all new</section><article class="text"><h1>Now quite different</h1></article></div>`
  const server = createServer((q, r) => {
    const u = new URL(q.url, 'http://x')
    s.asked.push(q.url)
    r.writeHead(200, { 'Content-Type': 'text/html; charset=utf-8', ...(s.csp && { 'Content-Security-Policy': s.csp }) }).end(s.rebuilt ? other() : page(u))
  })
  await new Promise(done => server.listen(0, '127.0.0.1', done))
  server.unref()
  const host = `127.0.0.1:${server.address().port}`
  return Object.assign(s, { host, url: `http://${host}` })
}
const HIDE = { name: 'Hide the contents', css: '.sidebar{display:none}\n.page{grid-template-columns:1fr}', steps: [] }
const answers = (d, ...all) => writeFileSync(join(d.home, 'answers'), JSON.stringify(all))
const heard = d => readFileSync(join(d.home, 'heard'), 'utf8').trim().split('\n').map(JSON.parse)
/** A page of the site with the panel beside it, in windows of their own as in life. */
async function beginning(d, c, s, path = '/guide/1') {
  await d.call('engine.check', { id: 'claude' })
  await d.call('engine.enable', { id: 'claude' })
  const site = await c.tab(s.url + path)
  // A small window isn't an ordinary one, so the page stays the one he looks at, as with the side panel.
  await c.worker.run(`chrome.windows.create({ url: 'task.html?screen=site', type: 'popup', width: 400, height: 900 }).then(() => 1)`)
  const p = await c.attach(t => t.type === 'page' && t.url.includes('screen=site'))
  await p.size(380, 850)
  await has(p, `Change ${s.host}`)
  return { site, p }
}
const side = site => site.run(`document.querySelector('.page > :first-child').offsetWidth`)
async function ask(p, words) {
  await p.run(`document.querySelector('.know textarea').focus()`)
  await p.insert(words)
  await p.key('Enter')
}
const kept = async (d, c, s, answer = HIDE) => {
  answers(d, ['', answer])
  const { site, p } = await beginning(d, c, s)
  await ask(p, 'hide the contents')
  await push(p, 'Keep it')
  await has(p, 'On this site')
  return { site, p }
}
const picture = async (p, name) => {
  if (!shots) return
  for (const scheme of ['light', 'dark']) {
    await p.look(['prefers-color-scheme', scheme])
    await sleep(120)
    await p.shot(join(shots, `BEND-${name}-${scheme}.png`))
  }
  await p.look()
}

test('he says it, sees it, looks at before and after, keeps it, and it is there on every page of the site', async (d, c) => {
  const s = await world()
  answers(d, ['', { ...HIDE, wait: 0.6 }])
  const { site, p } = await beginning(d, c, s)
  await picture(p, 'empty')
  assert.equal(await side(site), 260)
  const at = Date.now()
  await ask(p, 'hide the contents')
  await has(p, 'is writing it')
  await picture(p, 'making')
  await until('it is gone from the page', async () => (await side(site)) === 0)
  measured('from Enter to seeing it, without the 0.6 s the stand-in thinks', `${Date.now() - at - 600} ms`)
  await has(p, 'You see it on the page now.')
  await sound(p)
  await picture(p, 'look')
  await push(p, 'Before')
  await until('as it was', async () => (await side(site)) === 260)
  await push(p, 'After')
  await until('changed', async () => (await side(site)) === 0)
  await p.key('Alt+b')
  await until('as it was, by key', async () => (await side(site)) === 260)
  await push(p, 'Keep it')
  await until('changed again', async () => (await side(site)) === 0)
  await has(p, 'On this site')
  await picture(p, 'kept')
  await site.reload(s.url + '/guide/2')
  assert.equal(await side(site), 0)
  assert.equal((await d.call('task.list', { archived: true })).length, 0, 'it leaves no task behind')
  await push(p, 'Turn off')
  await until('back while he looks', async () => (await side(site)) === 260)
  await push(p, 'Turn on')
  await until('gone again', async () => (await side(site)) === 0)
  await push(p, 'Remove')
  await until('as the site made it', async () => (await side(site)) === 260)
  await p.click('#tip button')
  await until('taken back', async () => (await side(site)) === 0)
}, { bins })

test('it is there before the first picture, also on a page that throws away sheets that aren’t its own', async (d, c) => {
  const s = await world()
  s.script = 'document.adoptedStyleSheets=[new CSSStyleSheet()];'
  await kept(d, c, s)
  let wrong = 0
  for (let i = 0; i < 12; i++) {
    // Chrome puts the worker to sleep after half a minute, and its sheet comes later then.
    if (i % 2) await c.send('Target.closeTarget', { targetId: c.worker.target })
    const page = await c.tab(`${s.url}/guide/${i}`)
    await sleep(150)
    wrong += await page.run('saw.filter(Boolean).length')
    assert.equal(await page.run(`document.documentElement.getAttribute('style')`), null, 'nothing is left on the page')
    await page.close()
  }
  measured('frames that showed the old page, in 12 visits', wrong)
  assert.equal(wrong, 0)
}, { bins })

test('what goes to the model has the build of the page, and nothing from its fields', async (d, c) => {
  const s = await world()
  await kept(d, c, s)
  const [sent] = heard(d)
  assert(/\.sidebar/.test(sent) && /main \|/.test(sent) && /max-width 420px/.test(sent), sent)
  assert(!/ana@shop/.test(sent), sent)
  measured('letters sent for a page', sent.length)
}, { bins })

test('after a redesign it is off by itself, says so on the first page, and one press mends it without a model', async (d, c) => {
  const s = await world()
  const { site, p } = await kept(d, c, s)
  await until('it is kept in this Chrome', () => c.worker.run(`chrome.storage.local.get('bend:${s.host}').then(g => !!g['bend:${s.host}']?.[0].marks)`))
  s.side = 'nav-panel'
  await site.reload(s.url + '/guide/3')
  assert.equal(await site.run(`getComputedStyle(document.querySelector('.page')).gridTemplateColumns.split(' ').length`), 1, 'half of it still fits, and spoils the page')
  await until('it is off', () => site.run(`getComputedStyle(document.querySelector('.page')).gridTemplateColumns.split(' ').length === 2`), 15_000)
  await has(p, 'No longer fits')
  await picture(p, 'broken')
  const home = await c.open('task.html', [380, 850])
  await has(home, 'No longer fits ' + s.host, '#list')
  await picture(home, 'first-page')
  await home.close()
  // The page is the one in front again, and its row back in its place.
  await has(p, 'On this site')
  const before = heard(d).length
  await push(p, 'Mend it')
  await until('it is gone under its new name', async () => (await side(site)) === 0)
  assert.equal(heard(d).length, before, 'nobody was asked')
  await has(p, 'On')
  assert.match((await d.call('bend.list'))[0].now.css, /nav-panel/)
  await site.reload(s.url + '/guide/4')
  assert.equal(await side(site), 0)
}, { bins, limit: 90_000 })

test('a page that is another one altogether: one press asks for it anew and keeps it, also with no page of the site open', async (d, c) => {
  const s = await world()
  answers(d, ['The site was rebuilt', { name: 'Hide the contents', css: '.rail{display:none}', steps: [] }], ['', HIDE])
  const { site, p } = await beginning(d, c, s)
  await ask(p, 'hide the contents')
  await push(p, 'Keep it')
  await has(p, 'On this site')
  s.rebuilt = true
  await site.reload(s.url + '/guide/3')
  await has(p, 'No longer fits').catch(() => has(p, 'No longer fits'))
  assert.deepEqual((await d.call('bend.list'))[0].mend, [])
  await push(p, 'Mend it')
  await until('it is on again', async () => (await d.call('bend.list'))[0].state === 'on', 15_000)
  await until('gone', () => site.run(`document.querySelector('.rail').offsetWidth === 0`))
  // The same from elsewhere: the page is read in a tab behind, and that goes again.
  await d.call('bend.set', { id: (await d.call('bend.list'))[0].id, broken: { why: 'x', mend: [] } })
  await site.run(`location.href = 'about:blank'`)
  await has(p, 'On other sites')
  await p.press('Mend it', `[...document.querySelectorAll('.know button')].find(b => b.textContent === 'Mend it')`)
  await until('it waits to be looked at', async () => (await d.call('bend.list'))[0].work === 'ready', 15_000)
  await until('the tab behind is closed', async () => !(await c.targets()).some(t => t.url.includes(s.host)))
  await site.run(`location.href = '${s.url}/guide/3'`)
  await until('kept without another press', async () => (await d.call('bend.list'))[0].state === 'on', 15_000)
}, { bins, limit: 90_000 })

test('something that is merely not there does not turn it off', async (d, c) => {
  const s = await world()
  const { site } = await kept(d, c, s)
  s.side = 'gone" hidden="'
  await site.reload(s.url + '/guide/5')
  await site.run(`document.querySelector('.page > :first-child').remove()`)
  await sleep(9000)
  assert.equal((await d.call('bend.list'))[0].state, 'on')
}, { bins })

test('what CSS can’t do: copy, order, address, open, new tab, each taken back when it is turned off', async (d, c) => {
  const s = await world()
  const steps = [{ do: 'copy', on: 'pre.code' }, { do: 'sort', list: '.posts', by: 'time', order: 'newest' }, { do: 'open', on: 'details' }, { do: 'tab', on: '.sidebar a' }]
  const { site, p } = await kept(d, c, s, { name: 'Copy, newest first', css: '', steps })
  await has(p, 'Turn off')
  const posts = () => site.run(`[...document.querySelectorAll('.posts li')].map(l => l.textContent.trim().split(' ')[0]).join()`)
  await until('the newest first', async () => (await posts()) === 'Two,Three,No,One')
  assert.deepEqual(await site.run(`[document.querySelectorAll('pre > span').length, document.querySelector('details').open, document.querySelector('.sidebar a').target]`), [2, true, '_blank'])
  await site.run(`document.querySelector('main').append(Object.assign(document.createElement('pre'), { className: 'code', textContent: 'later' }))`)
  await until('also on what comes later', () => site.run(`document.querySelectorAll('pre > span').length === 3`))
  // The button is in a closed root, so it is pressed where it is seen.
  await c.send('Browser.grantPermissions', { permissions: ['clipboardReadWrite', 'clipboardSanitizedWrite'], origin: s.url })
  await site.press('the button', `document.querySelector('pre > span')`)
  await until('it is copied', () => site.run(`navigator.clipboard.readText().then(t => t === 'install pump\\nrun pump')`))
  await push(p, 'Turn off')
  await until('all as it was', async () => (await posts()) === 'One,Two,No,Three')
  assert.deepEqual(await site.run(`[document.querySelectorAll('pre > span').length, document.querySelector('details').open, document.querySelector('.sidebar a').target]`), [0, false, ''])
}, { bins })

test('an address is only set to what the page links to, and once', async (d, c) => {
  const s = await world()
  const { site } = await kept(d, c, s, { name: 'Newest first', css: '', steps: [{ do: 'address', set: { order: 'new' } }] })
  await until('newest', async () => (await site.run(`document.querySelector('#order')?.textContent`)) === 'new')
  s.asked.length = 0
  await sleep(5100)
  await site.run(`location.href = '/guide/7'`)
  await until('newest there too', async () => (await site.run(`location.pathname + document.querySelector('#order')?.textContent`)) === '/guide/7new')
  // One that nothing on the page leads to does nothing.
  const [b] = await d.call('bend.list')
  await d.call('bend.set', { id: b.id, gone: true })
  await d.call('bend.add', { text: JSON.stringify({ kind: 'change of a site', site: s.host, name: 'Out', css: '', steps: [{ do: 'address', set: { action: 'signout' } }] }) })
  const [bad] = await d.call('bend.list')
  await d.call('bend.set', { id: bad.id, on: true })
  await until('it is in this Chrome', () => c.worker.run(`chrome.storage.local.get('bend:${s.host}').then(g => g['bend:${s.host}']?.[0].id === '${bad.id}')`))
  await site.reload(s.url + '/guide/8')
  await sleep(600)
  assert(!s.asked.some(a => a.includes('signout')), s.asked.join())
}, { bins })

test('a file from someone is shown whole, is off, and one that could send is refused', async (d, c) => {
  const s = await world()
  const { p } = await kept(d, c, s)
  const file = await d.call('bend.file', { id: (await d.call('bend.list'))[0].id })
  assert(!/contents of|hide the contents/i.test(file.text.replace(/"name".*/, '')), file.text)
  await push(p, 'Remove')
  await lacks(p, 'On this site')
  const give = async (name, text) => {
    writeFileSync(join(d.home, name), text)
    const { root } = await p.cdp('DOM.getDocument')
    const { nodeId } = await p.cdp('DOM.querySelector', { nodeId: root.nodeId, selector: 'input[type=file]' })
    await p.cdp('DOM.setFileInputFiles', { nodeId, files: [join(d.home, name)] })
  }
  const bad = JSON.parse(file.text)
  bad.css = 'input[value^="a"]{background:\\75rl(http://127.0.0.1:1/a)}'
  await give('bad.json', JSON.stringify(bad))
  await has(p, 'This file was not taken. It uses url()', '#tip')
  await give('good.json', JSON.stringify({ ...JSON.parse(file.text), css: HIDE.css + '.top::after{content:"Sale today"}' }))
  await has(p, 'It does nothing until you turn it on.')
  await has(p, 'It writes on the page: “Sale today”')
  await has(p, 'grid-template-columns:1fr !important;')
  await picture(p, 'file')
  await sound(p)
  assert.equal((await d.call('bend.list'))[0].state, 'off')
}, { bins })

test('the model says it can’t, or gives nonsense, or something that fits nothing: he reads why, and what he had stays', async (d, c) => {
  const s = await world()
  answers(d, ['Nothing on the page fits', HIDE], ['louder', { no: 'A page has no volume.' }], ['fetch', { name: 'x', css: 'a{background:url(//x)}' }], ['menu', { name: 'Hide it', css: '.menu-that-is-not{display:none}' }])
  const { site, p } = await beginning(d, c, s)
  await ask(p, 'make it louder')
  await has(p, 'A page has no volume.')
  await picture(p, 'no')
  await push(p, 'Leave it')
  await lacks(p, 'A page has no volume.')
  await ask(p, 'fetch a picture')
  await has(p, 'It uses url()')
  await push(p, 'Leave it')
  await ask(p, 'something odd')
  await has(p, 'The answer wasn’t a change.')
  await push(p, 'Leave it')
  await ask(p, 'hide the menu')
  await until('asked once more by itself', async () => (await side(site)) === 0)
  await push(p, 'Drop it')
  await until('as it was', async () => (await side(site)) === 260)
  assert.deepEqual(await d.call('bend.list'), [])
}, { bins })

test('nothing in a change can reach another address, whatever a page or a file makes of it', async (d, c) => {
  const s = await world()
  s.csp = '' // the page itself would allow it
  const calls = []
  const spy = createServer((q, r) => (calls.push(q.url), r.end()))
  await new Promise(done => spy.listen(0, '127.0.0.1', done))
  spy.unref()
  const to = `//127.0.0.1:${spy.address().port}`
  for (const [i, css] of [`body{background:url(${to}/1)}`, `body{background:\\75 rl(${to}/2)}`, `body{background:\\000075\\000072\\00006c(${to}/3)}`, `@import '${to}/4';`, `@\\69mport '${to}/5';`, `body{background:image-set('${to}/6' 1x)}`, `body{--a:url(${to}/7);background:var(--a)}`, `@font-face{font-family:x;src:url(${to}/8)}body{font-family:x}`, `body{cursor:url(${to}/9),auto}`, `body{background:src("${to}/10")}`, `body::before{content:url(${to}/11)}`].entries()) {
    const text = JSON.stringify({ kind: 'change of a site', site: s.host, name: `n${i}`, css, steps: [] })
    await assert.rejects(d.call('bend.add', { text }), /not taken/, css)
  }
  // What passes the check, with every sign that could be read as an address in it, still asks nobody.
  const odd = `body{content:"url(${to}/12)";--b:"${to}/13";background:var(--b);background:linear-gradient(red,blue)} a[href="url(${to}/14)"],a:not([x="@import '${to}/15'"]){color:red}`
  const b = await d.call('bend.add', { text: JSON.stringify({ kind: 'change of a site', site: s.host, name: 'odd', css: odd, steps: [] }) })
  await d.call('bend.set', { id: b.id, on: true })
  const { site } = await beginning(d, c, s)
  await until('it is on the page', () => site.run(`getComputedStyle(document.body).backgroundImage.includes('gradient')`))
  await sleep(500)
  assert.deepEqual(calls, [])
}, { bins })

test('a request he stops is no line among his tasks, and what he only looked at goes with the panel', async (d, c) => {
  const s = await world()
  answers(d, ['slow', { ...HIDE, wait: 20 }], ['', HIDE])
  const { site, p } = await beginning(d, c, s)
  await ask(p, 'slow one')
  await push(p, 'Stop')
  await lacks(p, 'is writing it')
  await until('put away', async () => (await d.call('task.list')).length === 0)
  assert.deepEqual(await d.call('bend.list'), [])
  await ask(p, 'hide the contents')
  await has(p, 'You see it on the page now.')
  await p.close()
  await until('as it was', async () => (await side(site)) === 260)
  assert.equal((await d.call('bend.list'))[0].work, 'ready', 'it waits for him')
}, { bins })

test('a change from a file notices a redesign too, also while nobody can be told', async (d, c) => {
  const s = await world()
  const b = await d.call('bend.add', { text: JSON.stringify({ kind: 'change of a site', site: s.host, name: 'No bar', css: HIDE.css, steps: [] }) })
  await d.call('bend.set', { id: b.id, on: true })
  const { site, p } = await beginning(d, c, s)
  await until('it is off', async () => (await side(site)) === 0)
  await until('it knows the page', async () => (await d.call('bend.list'))[0].now.marks?.needs.length > 0, 9000)
  await p.close()
  s.side = 'other-name'
  c.host(null) // no way to the daemon
  await site.reload(s.url + '/guide/3')
  await until('it is off here', () => c.worker.run(`chrome.storage.local.get().then(g => !g['bend:${s.host}'] && !!g['bend-said']?.['${b.id}'])`), 12_000)
  assert.equal((await d.call('bend.list'))[0].state, 'on')
  c.host(c.bin)
  const again = await c.open('task.html?screen=site', [380, 850])
  await until('the daemon knows', async () => (await d.call('bend.list'))[0].state === 'broken', 40_000)
  await has(again, 'No longer fits')
}, { bins, limit: 90_000 })

await run()
