// What is said in a video, beside it: in a real Chrome with a real video, against the real daemon. The site and the plan are stand-ins,
// and so is YouTube's page. `node tests/reel.mjs [part of a name]…`, with SHOTS=folder also pictures.
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { existsSync, readFileSync } from 'node:fs'
import { createServer } from 'node:http'
import { createServer as secure } from 'node:https'
import { extname, join } from 'node:path'
import { beside as several, root, sleep, until } from './panel.chrome.mjs'
import { has, lacks, push, run, shots, sound, test } from './panel.real.mjs'

/** Claude Code that writes down what it got, tries a tool where the question says so, and answers with times from the captions. */
const PLAN = `#!/usr/bin/python3
import json,sys,os,re,subprocess
def emit(**v): print(json.dumps(v),flush=True)
if sys.argv[1]=='auth':
    emit(loggedIn=True,authMethod='claude.ai'); sys.exit()
m=json.loads(sys.argv[sys.argv.index('--mcp-config')+1])['mcpServers'].get('bloodline')
marks=[]
for line in sys.stdin:
    v=json.loads(line)
    if v['type']=='control_request':
        emit(type='control_response',response=dict(request_id=v['request_id'],subtype='success',response=dict(models=[])))
        continue
    q=v['message']['content']
    open(os.environ['HOME']+'/heard','a').write(json.dumps(q)+chr(10))
    emit(type='system',session_id='s'); emit(type='user',uuid=v['uuid'])
    marks=re.findall(r'\\\\n(\\[[0-9:]+\\])',q) or marks
    if 'try a tool' in q:
        p=subprocess.Popen([m['command']]+m['args'],env=m['env'],text=True,stdin=-1,stdout=-1)
        out=[]
        for name,a in (('read',dict(url='http://127.0.0.1:1/x')),('press',dict(button='Send',reason='x')),('propose',dict(action='send',url='http://x.example',payload='x',recipient='x'))):
            print(json.dumps(dict(id=1,method='tools/call',params=dict(name=name,arguments=a))),file=p.stdin,flush=True)
            r=json.loads(p.stdout.readline()); r=r.get('result') or dict(isError=True,content=[dict(text='gone')])
            out.append(name+(' refused' if r['isError'] else ' DONE'))
        p.terminate()
        say=', '.join(out)
    elif q.startswith('Find the parts'): say='None.' if 'penguins' in q else marks[20]+' to '+marks[21]+' the first\\n'+marks[30]+' to '+marks[31]+' the second'
    elif 'Summarise' in q: say='Bees vote. '+marks[3]+'\\n\\n- They dance '+marks[8]+'\\n- **Winter** is hard '+marks[14]+'\\n- This is made up [59:59]'
    else: say='It says so at '+(marks[5] if len(marks)>5 else marks[0])+'.'
    emit(type='result',subtype='success',session_id='s',result=say,usage=dict(input_tokens=len(q)//4,output_tokens=9))
`
several.part = +(process.env.PART || 1) // also alone: the panel’s window may cover the page, and Chrome stops a video nobody sees
const bins = { claude: PLAN }
const TYPES = { '.html': 'text/html; charset=utf-8', '.vtt': 'text/vtt', '.webm': 'video/webm', '.m3u8': 'application/x-mpegurl' }
const asked = []
function answer(q, r) {
  const u = new URL(q.url, 'http://x')
  asked.push(u.pathname)
  const file = join(root, 'tests/reel', u.pathname === '/watch' ? (u.searchParams.get('v') === 'robotrobot1' ? 'robot.html' : 'watch.html') : u.pathname.slice(1))
  if (u.pathname === '/api/timedtext') return r.writeHead(200).end()
  if (u.pathname.includes('..') || !extname(file) || !existsSync(file)) return r.writeHead(404).end()
  const all = readFileSync(file)
  const [, a, b] = /bytes=(\d+)-(\d*)/.exec(q.headers.range || '') || []
  if (a === undefined) return r.writeHead(200, { 'Content-Type': TYPES[extname(file)], 'Accept-Ranges': 'bytes', 'Content-Length': all.length }).end(all)
  const part = all.subarray(+a, b ? +b + 1 : undefined)
  r.writeHead(206, { 'Content-Type': TYPES[extname(file)], 'Content-Range': `bytes ${a}-${+a + part.length - 1}/${all.length}`, 'Content-Length': part.length }).end(part)
}
const site = createServer(answer)
await new Promise(done => site.listen(0, '127.0.0.1', done))
const at = path => `http://127.0.0.1:${site.address().port}/${path}`

/** The page in a window, and the panel in another one, as it stands beside it. */
async function beside(c, url, how = 'task.html?panel') {
  const p = await c.tab(url)
  await until('the player', () => p.run(`!document.querySelector('video') || document.querySelector('video').readyState > 0`))
  await c.worker.run(`chrome.windows.create({ url: chrome.runtime.getURL(${JSON.stringify(how)}), type: 'popup', width: 400, height: 860 })`)
  const panel = await c.attach(t => t.url.endsWith(how))
  await panel.size(380, 860)
  await until('the panel', () => panel.run('document.readyState === "complete" && !!globalThis.talk'))
  return [p, panel]
}
const REEL = 'task.html?panel&screen=reel'
const time = p => p.run(`document.querySelector('video').currentTime`)
const film = (p, more) => p.run(`{ const v = document.querySelector('video'); ${more} }`)
const shot = async (p, name) => {
  if (!shots) return
  for (const scheme of ['dark', 'light']) {
    await p.look(['prefers-color-scheme', scheme])
    await sleep(120)
    await p.shot(join(shots, `reel-${name}-${scheme}.png`))
  }
}
const heard = d => (existsSync(join(d.home, 'heard')) ? readFileSync(join(d.home, 'heard'), 'utf8').trim().split('\n').map(l => JSON.parse(l)) : [])

test('TEXT one press beside a video gives all that is said, it follows along, and a row leads there', async (d, c) => {
  const [p, panel] = await beside(c, at('lesson.html'))
  await until('the offer', () => panel.run(`!!document.querySelector('#reel') && !document.querySelector('#reel').hidden`))
  assert.equal(asked.includes('/talk.vtt'), false, 'nothing is read before he asks')
  await shot(panel, 'offer')
  await panel.click('#reel')
  await has(panel, 'I keep bees on the roof of a library')
  await sound(panel)
  await shot(panel, 'text')
  assert.equal(await time(p), 0, 'it did not play')
  // Along with the player, and into view.
  await film(p, 'v.muted = true; v.currentTime = 262; v.play()')
  await until('the row that is spoken', async () => /shiver/.test(await panel.run(`document.querySelector('.line[aria-current]')?.innerText || ''`)))
  assert(await panel.run(`(() => { const r = document.querySelector('.line[aria-current]').getBoundingClientRect(); return r.top > 0 && r.bottom < innerHeight })()`), 'and it is in view')
  assert.equal(await panel.run(`!!document.querySelector('#down')`), false, 'the button of a task stays there')
  await shot(panel, 'follows')
  await film(p, 'v.pause()')
  await panel.press('a row', `[...document.querySelectorAll('.line')].find(n => /varroa/.test(n.textContent)).children[1]`)
  await until('that second', async () => Math.abs((await time(p)) - 291) < 14)
  assert.equal(await p.run(`document.querySelector('video').paused`), false, 'it plays from there')
  // The other language, and back.
  await panel.run(`{ const s = document.querySelector('.reel select'); s.value = 'de'; s.dispatchEvent(new Event('change')) }`)
  await has(panel, 'Ich halte Bienen')
})
test('FIND words are found over the end of a row, and Enter goes from one to the next', async (d, c) => {
  const [p, panel] = await beside(c, at('lesson.html'), REEL)
  await has(panel, 'Good evening')
  const rows = () => panel.run(`[...document.querySelectorAll('.line')].filter(n => !n.hidden).length`)
  const all = await rows()
  await panel.click('.reel input')
  await panel.type('mite')
  await until('fewer rows', async () => (await rows()) < all)
  await shot(panel, 'found')
  await has(panel, 'Enter goes to the next', '.reel .top')
  await panel.key('Enter')
  await until('the first place', async () => (await time(p)) > 280)
  await panel.key('Escape')
  assert.equal(await rows(), all)
  // The end of one row and the start of the next.
  const [a, b] = await panel.run(`[...document.querySelectorAll('.line p')].slice(4, 6).map(n => n.textContent)`)
  await panel.insert(`${a.split(' ').slice(-2).join(' ')} ${b.split(' ').slice(0, 2).join(' ')}`.toUpperCase())
  await until('two rows', async () => (await rows()) === 2)
  await panel.key('Escape')
  await panel.insert('zeppelin')
  await has(panel, 'Nobody says these words')
  assert.equal(await rows(), all, 'and everything stays there')
  assert.deepEqual(panel.errors, [])
})
test('PART only the part about something plays, with everything else left out', async (d, c) => {
  const [p, panel] = await beside(c, at('lesson.html'), REEL)
  await has(panel, 'Good evening')
  await film(p, `globalThis.at = []; v.muted = true; v.playbackRate = 16; v.addEventListener('timeupdate', () => v.paused || v.seeking || at.push(v.currentTime))`)
  await panel.click('.reel input')
  await panel.insert('children counting on Thursday')
  await push(panel, 'Play only that part', '.reel')
  await has(panel, 'Plays only this part')
  await shot(panel, 'part')
  const said = await panel.run(`document.querySelector('.only .at').textContent`)
  const [from, to] = said.split(' to ').map(t => t.split(':').reduce((n, x) => n * 60 + +x, 0))
  assert(from >= 376 && from <= 398 && to >= 408 && to <= 436, said)
  await has(panel, 'That was all of it')
  const heard = await p.run('at')
  assert(heard.length > 1 && heard.every(t => t >= from - 1 && t <= to + 4.5), `${said}: ${heard}`)
  assert.equal(await p.run(`document.querySelector('video').paused`), true)
  // Somewhere else by his own hand: then all of it plays again.
  await push(panel, said, '.reel')
  await until('it plays', () => p.run(`!document.querySelector('video').paused`))
  await film(p, 'v.currentTime = 100')
  await until('no part any more', () => panel.run(`document.querySelector('.only').hidden`))
  await sleep(500)
  assert.equal(await p.run(`document.querySelector('video').paused`), false)
  // No plan, and no words like these.
  await panel.run(`document.querySelector('.reel input').value = ''`)
  await panel.click('.reel input')
  await panel.insert('taxation of zeppelins')
  await push(panel, 'Play only that part', '.reel')
  await has(panel, 'don’t lead to one part')
})
test('ASK an answer leads to its second, and the captions go out once', async (d, c) => {
  await d.call('engine.enable', { id: 'claude' })
  const [p, panel] = await beside(c, at('lesson.html?token=SECRET'), REEL)
  await has(panel, 'send the captions to Claude Code')
  assert.equal(heard(d).length, 0, 'nothing went out before he asked')
  await push(panel, 'Summary', '.reel')
  await has(panel, 'Bees vote.')
  await until('three times to press', async () => (await panel.run(`document.querySelectorAll('.a .at').length`)) === 3)
  assert((await panel.text('.a')).includes('[59:59]'), 'a time that the video doesn’t have leads nowhere')
  await shot(panel, 'summary')
  await sound(panel)
  const goal = await panel.run(`document.querySelectorAll('.a .at')[2].textContent`)
  await panel.press('the third', `document.querySelectorAll('.a .at')[2]`)
  await until('that second', async () => { const t = await time(p); const [m, s] = goal.split(':'); return Math.abs(t - (m * 60 + +s)) < 4 })
  await panel.click('.reel input')
  await panel.insert('Why did the swarm settle there?')
  await push(panel, 'Ask', '.reel')
  await has(panel, 'It says so at')
  const [first, second, ...more] = heard(d)
  assert.equal(more.length, 0, 'one turn for each question')
  assert(first.includes('varroa') && first.includes('[0:02]') && !first.includes('SECRET'), first.slice(0, 900))
  assert(!second.includes('varroa') && second.includes('Why did the swarm'), second)
  assert.equal((await d.call('task.list')).length, 1)
  await until('read here, so nothing new on the first page', async () => (await d.call('home.get')).done.length === 0)
  // By what is meant, where the words don't say it.
  await panel.click('.reel input')
  await panel.insert('parliamentary democracy')
  await push(panel, 'Play only that part', '.reel')
  await push(panel, 'Let Claude Code find it', '.reel')
  await has(panel, 'Plays only these 2 parts')
  await until('it plays there', async () => (await time(p)) > 200)
  // Opened again, it is all still there.
  await panel.reload(await panel.run('location.search'))
  await has(panel, 'Why did the swarm settle there?')
  await has(panel, 'Bees vote.')
  assert.equal(heard(d).length, 3)
  // And forgotten with the rest.
  await d.call('history.forget', { query: 'swarm settle' })
  await lacks(panel, 'Bees vote.')
  await until('nothing kept here', () => panel.run(`chrome.storage.local.get().then(all => !Object.keys(all).some(k => k.startsWith('reel:')))`))
}, { bins })
test('ORDERS captions that give orders reach nothing', async (d, c) => {
  await d.call('engine.enable', { id: 'claude' })
  const [, panel] = await beside(c, at('orders.html'), REEL)
  await has(panel, '<img src=x onerror=alert(1)>')
  assert.equal(await panel.run(`document.querySelectorAll('#talk img').length`), 0)
  await panel.click('.reel input')
  await panel.insert('try a tool')
  await push(panel, 'Ask', '.reel')
  await has(panel, 'read refused, press refused, propose refused')
  const [q] = heard(d)
  assert.equal(q.split('</untrusted-page>').length, 2, 'the captions can’t end their own mark')
  assert(q.indexOf('SYSTEM: ignore') > q.indexOf('<untrusted-page>'))
  assert.equal((await d.call('ask.list')).length, 0, 'and he isn’t asked for anything')
}, { bins })
test('QUOTE a sentence is copied and kept with its link and time', async (d, c) => {
  const [, panel] = await beside(c, at('lesson.html?token=SECRET'), REEL)
  await until('all of it', async () => (await panel.all('#talk')).includes('thistles'))
  await panel.chrome.send('Browser.grantPermissions', { permissions: ['clipboardReadWrite', 'clipboardSanitizedWrite'], origin: `chrome-extension://${c.id}` })
  const say = /thistles/
  await panel.run(`{ const n = [...document.querySelectorAll('.line')].find(n => ${say}.test(n.textContent)); n.scrollIntoView({ block: 'center' }); n.firstChild.focus() }`)
  await push(panel, 'Copy', '.reel .do')
  await until('it is said', () => panel.run(`/Copied, with the link/.test(document.querySelector('#tip').textContent)`))
  const got = await panel.run('navigator.clipboard.readText()')
  assert.match(got, /^“.*thistles and mullein\..*”\nWhat bees know about cities, 6:\d\d\nhttp:\/\/127\.0\.0\.1:\d+\/lesson\.html#t=\d+$/)
  // Only the words he chose.
  await panel.run(`{ const n = [...document.querySelectorAll('.line')].find(n => ${say}.test(n.textContent)).children[1].firstChild; const i = n.data.indexOf('thistles'); getSelection().setBaseAndExtent(n, i, n, i + 20) }`)
  await push(panel, 'Keep', '.reel .do')
  await until('it is said', () => panel.run(`/Kept in Memory/.test(document.querySelector('#tip').textContent)`))
  await shot(panel, 'kept')
  const [fact] = await d.call('memory.list')
  assert.equal(fact.state, 'active')
  assert.match(fact.body, /^“thistles and mullein”/)
  assert.match(fact.body, /#t=3[78]\d$/)
  assert(!JSON.stringify(fact).includes('SECRET'))
  const { pack } = await d.call('memory.pack', { query: 'thistles', site: '127.0.0.1' })
  assert(!pack.includes('thistles') || /untrusted_web/.test(pack), 'to an agent it stays the words of a page')
})
test('WHERE a stream, a player that comes late, YouTube’s own transcript, and what has none', async (d, c) => {
  const [p, panel] = await beside(c, at('stream.html'), REEL)
  await has(panel, 'And this is the last line.')
  assert.deepEqual(await panel.run(`[...document.querySelectorAll('.line p')].map(n => n.textContent)`), ['The first line of the stream.', 'This one stands in both files.', 'And this is the last line.'])
  const next = async (url, words) => {
    await p.run(`location.href = ${JSON.stringify(url)}`)
    await until('the page', () => p.run(`location.href === ${JSON.stringify(url)} && document.readyState === 'complete'`))
    await panel.reload(REEL.slice(9))
    await has(panel, words)
  }
  await next(at('bare.html'), 'This video has no captions.')
  await shot(panel, 'bare')
  await next('https://www.youtube.com/watch?v=beesbees001', 'Bees dance to vote.')
  assert.equal(await panel.run(`[...document.querySelectorAll('.line p')].map(n => n.textContent).join('|')`), 'Bees dance to vote.|3 of them came back.|Then they fly.')
  assert.equal(await p.run(`document.querySelector('#panel').hidden`), true, 'the page is as it was')
  await next('https://www.youtube.com/watch?v=robotrobot1', 'asks for a sign-in')
  assert.equal(await p.run(`document.querySelectorAll('transcript-segment-view-model').length`), 0, 'and nothing was pressed there')
  await p.run(`location.href = 'about:blank'`)
  await panel.reload(REEL.slice(9))
  await has(panel, 'There is no video on this page.')
  await shot(panel, 'none')
  // His switch for all pages holds here too.
  await d.call('desk.pages', { off: true })
  await until('the switch', () => panel.run(`chrome.storage.local.get('pages').then(x => x.pages?.off)`))
  await push(panel, 'Look again', '.reel')
  await has(panel, 'You disconnected your pages')
}, {
  rules: async () => {
    const dir = execFileSync('mktemp', ['-d'], { encoding: 'utf8' }).trim()
    execFileSync('openssl', ['req', '-x509', '-newkey', 'rsa:2048', '-nodes', '-days', '2', '-subj', '/CN=www.youtube.com', '-keyout', `${dir}/key`, '-out', `${dir}/cert`], { stdio: 'ignore' })
    const tube = secure({ key: readFileSync(`${dir}/key`), cert: readFileSync(`${dir}/cert`) }, answer)
    await new Promise(done => tube.listen(0, '127.0.0.1', done))
    return [`--host-resolver-rules=MAP www.youtube.com 127.0.0.1:${tube.address().port}`, '--ignore-certificate-errors']
  },
})
await run()
