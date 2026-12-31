// tests/apart.sh env DISPLAY=:7 node tests/tide.mjs  (a private Xvfb screen)
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { mkdtempSync, readFileSync, readdirSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { createServer } from 'node:http'
import { Chrome, until, root } from './panel.chrome.mjs'

const bin = process.env.BLOODLINE || join(root, 'target/debug/bloodline')
process.env.CHROME ||= execFileSync('sh', ['-c', 'command -v google-chrome-stable || command -v google-chrome || command -v chromium']).toString().trim()
const home = mkdtempSync(join(tmpdir(), 'bl-tide-'))
process.env.HOME = home
function cli(...args) {
  return execFileSync(bin, args, { env: { ...process.env, BLOODLINE_HOME: home }, stdio: 'pipe', timeout: 10000 }).toString()
}
const ws = (op, arg) => JSON.parse(cli('ws', op, JSON.stringify(arg)))
const search = query => ws('memory.search', { query, only: 'shelf' }).hits
async function kill() {
  const { pid, state } = JSON.parse(cli('status'))
  assert.equal(state, home)
  process.kill(pid, 'SIGKILL')
  // An old listener may still accept and reset a connection until its last thread exits.
  await until('daemon exit', () => {
    // The first thread is a zombie while the others still end.
    try { return readFileSync('/proc/' + pid + '/stat', 'utf8').includes(') Z ') && readdirSync('/proc/' + pid + '/task').length === 1 }
    catch (e) { return e.code === 'ENOENT' }
  })
}

const site = createServer((req, res) => {
  const special = {
    '/shore': '<p>Brackish lagoon</p><svg width=20 height=20><rect width=20 height=20 /></svg><select><option>One<option>Two</select>',
    '/draft': '<textarea></textarea>',
    '/password': '<input type=password>',
    '/media': '<video muted></video><script>onload=()=>document.querySelector("video").srcObject = new MediaStream()</script>',
    '/film': '<video src=/film.webm></video>',
    '/frame': '<iframe src="/draft"></iframe>',
    '/shadow': '<div id=s></div><script>s.attachShadow({mode:"closed"}).innerHTML="<input value=draft>"</script>',
  }[req.url] || ''
  if (req.url === '/film.webm') {
    const all = readFileSync(join(root, 'tests/reel/talk.webm'))
    const from = +/bytes=(\d+)/.exec(req.headers.range || '')?.[1] || 0
    return res.writeHead(206, { 'Content-Type': 'video/webm', 'Accept-Ranges': 'bytes', 'Content-Range': `bytes ${from}-${all.length - 1}/${all.length}` }).end(all.subarray(from))
  }
  res.setHeader('Content-Type', 'text/html').end(`<title>Field notes ${req.url}</title>${special}<h1>Sandpipers and the northern tide</h1><p style="height:6000px">On the beach</p>`)
})
await new Promise(done => site.listen(0, '127.0.0.1', done))
const base = 'http://127.0.0.1:' + site.address().port
const tab = path => c.tab(base + '/' + path)
const tabs = () => c.worker.run('chrome.tabs.query({})')
const get = async name => (await tabs()).find(t => t.url === base + '/' + name)
async function shots(p, name) {
  if (!process.env.SHOTS) return
  for (const scheme of ['light', 'dark']) {
    await p.look(['prefers-color-scheme', scheme])
    await p.shot(join(process.env.SHOTS, 'TIDE-' + name + '-' + scheme + '.png'))
  }
}
const screen = () => c.open('task.html?screen=tide', [364, 765])
const check = p => p.run("chrome.runtime.sendMessage({tide:'check'})")
let c
async function start(more = {}) {
  process.env.BLOODLINE_BROWSER = '1' // a second profile would wait to be allowed
  c = await Chrome.start({ home, bin })
  await c.worker.run(`chrome.storage.local.set({ tide: ${JSON.stringify({ away: true, hours: 12, ...more })} })`)
  await until('the clock', () => c.worker.run('chrome.alarms.get("tide")'))
}
async function chosen() {
  c = await Chrome.start({ home, bin })
  await tab('shore')
  assert.equal(await c.worker.run('chrome.alarms.get("tide")'), undefined, 'nothing runs before he asks for it')
  const p = await c.open('task.html', [364, 765])
  await until('connected', () => p.run("import('./panel/state.js').then(m=>m.S.live.tasks)"))
  await p.key('Ctrl+k')
  await until('Find', () => p.run('!!document.querySelector("dialog[open] [role=combobox]")'))
  await p.type('put away')
  await until('command', async () => (await p.text('#found')).includes('Tabs put away'))
  await p.key('Enter')
  await until('off', () => p.run('document.querySelector(".know input[type=checkbox]")?.checked === false'))
  await shots(p, 'off')
  await p.click('.know input[type=checkbox]')
  await until('on', () => c.worker.run('chrome.alarms.get("tide")'))
  await p.run("document.querySelector('.know select').focus()")
  await p.key('ArrowDown')
  await until('one day', () => c.worker.run('chrome.storage.local.get("tide").then(r=>r.tide.away&&r.tide.hours===24)'))
  await p.run("Promise.all([import('./pages.js'),import('./link.js')]).then(([m,l])=>m.turn(true,l.call))")
  await until('no checks', async () => !(await c.worker.run('chrome.alarms.get("tide")')))
  await until('said', async () => (await p.text('.know')).includes('keep your pages to yourself'))
  await shots(p, 'disconnected')
  await p.run("Promise.all([import('./pages.js'),import('./link.js')]).then(([m,l])=>m.turn(false,l.call))")
  await until('pages back', () => c.worker.run('chrome.alarms.get("tide")'))
  await c.close()
  rmSync(c.dir, { recursive: true, force: true })
  console.log('ok: off until he turns it on, time setting, page switch')
}
async function shelf() {
  await start()
  const draft = await tab('draft')
  await draft.click('textarea')
  await draft.type('unsent')
  await draft.run('document.querySelector("textarea").remove()')
  for (const name of ['password','frame','media','shadow','pinned','group','quiet','login']) await tab(name)
  await (await tab('film')).run('new Promise(done => { const v = document.querySelector("video"); v.onseeked = done; v.currentTime = 40 })')
  await c.worker.run(`chrome.tabs.update(${(await get('pinned')).id}, { pinned:true })`)
  await c.worker.run(`chrome.tabs.group({tabIds:${(await get('group')).id}})`)
  const story = await tab('shore')
  await story.run('scrollTo(0,1500)')
  const p = await screen()
  await until('ready', () => p.run('!!document.querySelector(".know select")'))
  await shots(p, 'empty')
  assert.equal((await check(p)).count, 0)
  await c.worker.run('const clock = Date.now; Date.now = () => clock() + 13*3600000')
  await p.click('.know .quiet')
  await until('removed', async () => !(await get('shore')))
  await until('shelf', () => p.run('document.querySelectorAll("[data-shelf]").length===2'))
  for (const name of ['draft','password','frame','media','film','shadow','pinned','group','login']) assert(await get(name), name)
  assert.equal(search('unsent').length, 0)
  const { id } = search('shore')[0]
  assert.equal(ws('tide.get', { id }).y, 1500)
  await shots(p, 'shelf')
  const phrase = 'what was that page last week about brackish lagoon'
  assert.equal(search(phrase)[0].id, id)
  await p.click('.know input[type=search]')
  await p.type(phrase)
  await until('one result', () => p.run('document.querySelectorAll("[data-shelf]").length===1'))
  await p.click(`[data-shelf="${id}"] .quiet`)
  await until('readable copy', async () => (await p.text('[data-shelf]')).includes('Brackish lagoon'))
  await shots(p, 'search')
  await p.click(`[data-shelf="${id}"] .btn`)
  await until('scroll', async () => (await get('shore'))?.status === 'complete')
  const restored = await c.attach(t => t.url.endsWith('/shore'))
  await until('scroll position', async () => await restored.run('scrollY') === 1500)
  await restored.close()
  await p.cdp('Page.bringToFront')
  await p.key('Ctrl+k')
  await until('Find', () => p.run('!!document.querySelector("dialog[open] [role=combobox]")'))
  await p.type(phrase)
  await until('Find sees saved text', async () => (await p.text('#found')).includes('put away,'))
  await shots(p, 'find')
  await p.key('Enter')
  await until('Find opened it', async () => (await get('shore'))?.status === 'complete')
  const fromFind = await c.attach(t => t.url.endsWith('/shore'))
  await until('Find also restores the scroll', async () => await fromFind.run('scrollY') === 1500)
  assert.deepEqual([...c.worker.errors,...p.errors],[])
  console.log('ok: real Chrome and native host, protected tabs, save and restore')
}
// Hold the actual renderer result at a hand-off, not for a guessed number of milliseconds.
async function gate(name, capture) {
  const id = (await get(name)).id
  await c.worker.run(`(() => {
    const run = chrome.scripting.executeScript
    globalThis.waiting = false
    chrome.scripting.executeScript = async options => {
      const result = await run.call(chrome.scripting, options)
      if (options.target.tabId === ${id} && options.func.name === "inspect" && options.args[2] === ${capture}) {
        chrome.scripting.executeScript = run
        await new Promise(resolve => { globalThis.release = resolve; globalThis.waiting = true })
      }
      return result
    }
  })()`)
  await c.worker.run("chrome.alarms.onAlarm.dispatch({name:'tide'})")
  await until('handoff', () => c.worker.run('waiting'))
}
async function crashes() {
  await c.close()
  await start()
  await tab('interrupt')
  const p = await screen()
  await c.worker.run('const clock = Date.now; Date.now = () => clock() + 13*3600000')
  await gate('interrupt', true)
  await kill()
  assert(await get('interrupt'), 'before sending: original tab')
  assert.equal(search('interrupt').length, 0)
  await c.worker.run('release()')
  await check(p)
  await c.close()
  await start()
  await tab('racing')
  await tab('committed')
  await screen()
  await c.worker.run('const clock = Date.now; Date.now = () => clock() + 13*3600000')
  await gate('racing', false)
  const race = await get('racing')
  await c.worker.run(`chrome.tabs.update(${race.id}, { pinned:true })`)
  await c.worker.run('release()')
  await until('other copy', () => search('committed').length)
  assert(await get('racing'), 'pinned during the save')
  await until('after close', async () => !(await get('committed')))
  await kill()
  await c.kill()
  const checkCopy = name => {
    const rows = search(name)
    assert.equal(rows.length, 1)
    assert.match(ws('tide.get', { id: rows[0].id }).text, /Sandpipers/)
    return rows[0].id
  }
  checkCopy('committed')
  await start()
  await tab('boundary')
  await screen()
  await c.worker.run('const clock = Date.now; Date.now = () => clock() + 13*3600000')
  await gate('boundary', false)
  assert(await get('boundary'))
  await c.kill()
  await kill()
  const id = checkCopy('boundary')
  await start()
  const panel = await screen()
  await panel.click(`[data-shelf="${id}"] .btn`)
  await until('reopened', () => get('boundary'))
  await c.kill()
  await kill()
  assert.equal(checkCopy('boundary'), id)
  console.log('ok: SIGKILL before save, after commit, after close and after reopening')
}
async function duplicates() {
  await start()
  const original = await tab('twin')
  await original.run('scrollTo(0,1234)')
  await tab('twin')
  const both = async () => (await tabs()).filter(t => t.url === base + '/twin')
  assert.equal((await both()).length, 2, 'only once he asked for it')
  const [first, extra] = await both()
  await c.worker.run(`chrome.tabs.remove(${extra.id})`)
  const p = await screen()
  await p.click('.know label:last-of-type input')
  await until('chosen', () => c.worker.run('chrome.storage.local.get("tide").then(r=>r.tide.once)'))
  await c.worker.run(`chrome.tabs.update(${first.id}, { active: true })`)
  const second = await c.worker.run(`chrome.tabs.create({url:'${base}/twin'})`)
  await until('back to the first tab', async () => {
    const all = await tabs()
    return all.find(t => t.id === first.id)?.active && !all.some(t => t.id === second.id)
  })
  assert.equal(await original.run('scrollY'), 1234)
  assert.deepEqual([...c.worker.errors,...p.errors],[])
  console.log('ok: the same page twice goes to the first tab, once he has asked for it')
}
async function older() {
  await c.close()
  await start()
  const p = await screen()
  for (let n = 0; n < 51; n++) ws('tide.save', { pages: ws('desk.state', {}).pages.number, seen: Date.now() / 1000, document: 'day' + n, title: 'Day ' + n, text: 'Today on the water', url: base + '/day' + n, x: 0, y: n })
  await until('next page', () => p.run("!!document.querySelector('.know section > button:not([hidden])')"))
  await p.click('.know section > button')
  await until('older tabs', async () => (await p.text('#talk')).includes('Day 0'))
  await p.click('.know h2 button')
  await until('newest', async () => (await p.text('#talk')).includes('Day 50'))
  assert(!c.worker.errors.length)
  console.log('ok: older ones')
}
try {
  await chosen()
  await shelf()
  await crashes()
  await duplicates()
  await older()
} finally {
  if (c) {
    if (c.worker.errors.length) console.log(c.worker.errors)
    await c.close()
  }
  site.close()
  cli('stop', '--force')
  rmSync(home, { recursive: true, force: true })
}
