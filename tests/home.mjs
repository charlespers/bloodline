// The first page of the Bloodline browser in a real Chrome, with the real daemon. `node tests/home.mjs [part of a name]…`
// SHOTS=folder keeps a picture of each screen.
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { mkdtempSync, readFileSync } from 'node:fs'
import { createServer } from 'node:http'
import { join } from 'node:path'
import { Chrome, press, root, sleep, until } from './panel.chrome.mjs'
import { measured, now, run, shots, test } from './panel.real.mjs'

process.env.BLOODLINE_BROWSER = '1' // as `bloodline browser` starts it
const P = 'He wrote about the river, the bridge and the people who crossed it every morning on their way to work. '.repeat(4)
const PAGES = {
  '/article': `<title>The bridge at Mostar</title><article><h1>The bridge</h1>${`<p>${P}</p>`.repeat(160)}</article>`,
  '/book': `<title>A long book</title><h1>A long book</h1>${`<p>${P}</p>`.repeat(1600)}`,
  '/list': `<title>Many small ones</title>${`<article><p>${P}</p></article>`.repeat(60)}`,
  '/form': `<title>Apply for a stand</title><form action="/sent"><input name="name"><input name="mail" type="email"><input name="firm"><textarea name="why"></textarea><input name="pin" type="password"><button>Send</button></form>`,
  '/video': `<title>A talk on engines</title><video controls width="400" src="/talk.wav"></video>`,
}
/** 200 seconds of nothing, which a <video> plays like any other. */
const TALK = Buffer.alloc(44 + 200 * 3000, 128)
TALK.write('RIFF'), TALK.writeUInt32LE(TALK.length - 8, 4), TALK.write('WAVEfmt ', 8), TALK.writeUInt32LE(16, 16), TALK.writeUInt16LE(1, 20), TALK.writeUInt16LE(1, 22), TALK.writeUInt32LE(3000, 24), TALK.writeUInt32LE(3000, 28), TALK.writeUInt16LE(1, 32), TALK.writeUInt16LE(8, 34), TALK.write('data', 36), TALK.writeUInt32LE(200 * 3000, 40)
async function site() {
  const server = createServer((ask, to) => {
    if (ask.url !== '/talk.wav') return page(ask, to)
    const from = +(ask.headers.range?.match(/\d+/)?.[0] || 0)
    to.writeHead(206, { 'Content-Type': 'audio/wav', 'Accept-Ranges': 'bytes', 'Content-Range': `bytes ${from}-${TALK.length - 1}/${TALK.length}` }).end(TALK.subarray(from))
  })
  const page = (ask, to) => to.setHeader('Content-Type', 'text/html; charset=utf-8').end(PAGES[new URL(ask.url, 'http://x').pathname] ?? `<title>Page ${ask.url}</title>Other`)
  await new Promise(done => server.listen(0, '127.0.0.1', done))
  server.unref()
  return `http://127.0.0.1:${server.address().port}`
}
const ANSWER = '## Three hotels in Lisbon\n\nThe best for your dates is **Casa do Largo**. It is 10 minutes from the venue.\n\n| Hotel | Price | Walk |\n| --- | --- | --- |\n| Casa do Largo | €142 | 10 min |\n| Pensão Nova | €96 | 25 min |\n| Hotel Rio | €188 | 4 min |\n\n- All three can be cancelled until the day before.\n- Hotel Rio is full on Friday.'
/** Work in all its states. */
function fill(d) {
  const t = (id, title, state, line, ago, more = {}) => d.sql('INSERT INTO task(id,project,title,state,line,source,made,changed,seen) VALUES(?,?,?,?,?,?,?,?,?)', id, more.project ?? null, title, state, line, more.source ?? 'user', now() - ago - 60, now() - ago, more.seen ?? 0)
  const said = (id, role, text) => d.sql('INSERT INTO message(task,at,role,state,text) VALUES(?,?,?,?,?)', id, now(), role, 'done', text)
  for (const [id, name] of [['p1', 'Shop'], ['p2', 'Bloodline'], ['p3', 'Taxes 2026']]) d.sql('INSERT INTO project(id,name,made) VALUES(?,?,?)', id, name, now() - 9000)
  t('hotels', 'Compare three hotels in Lisbon', 'done', 'The best for your dates is Casa do Largo.', 840)
  said('hotels', 'user', 'Compare three hotels in Lisbon')
  said('hotels', 'agent', ANSWER)
  t('logs', 'Why did the import fail last night?', 'done', 'The disk was full from 02:10 to 02:40. Nothing was lost.', 5400, { project: 'p2' })
  said('logs', 'agent', 'The disk was full from 02:10 to 02:40. Nothing was lost.')
  t('read', 'Something he has read', 'done', 'Old', 900, { seen: now() })
  t('other', 'Work of another agent', 'done', 'Not his', 900, { source: 'agent:x' })
  t('broke', 'Renew the certificate', 'failed', 'The plan was signed out. Sign in and go on.', 3000)
  t('stopped', 'One he stopped', 'stopped', 'Stopped', 300)
  t('works', 'Rewrite the checkout', 'working', 'Running tests', 20, { project: 'p1' })
  d.sql('INSERT INTO agent(id,title,folder,state,line,since,changed) VALUES(?,?,?,?,?,?,?)', 'claude:77', 'Fix the login test', '/home/x/shop', 'done', 'All 14 tests pass. The clock was read twice.', now() - 200, now() - 200)
}
const ask = (d, more = {}) => d.call('ask.question', { title: 'Which hotel should I hold?', words: 'Both can be cancelled.', choices: [{ key: 'a', label: 'Casa do Largo' }, { key: 'b', label: 'Hotel Rio' }], ...more })
const rows = (p, list) => p.run(`[...document.querySelectorAll('[data-list=${list}] .row b')].map(e => e.textContent)`)
const ways = p => p.run(`[...document.querySelectorAll('#ways .row b')].map(e => e.textContent)`)
const at = p => p.run(`document.activeElement.id || document.activeElement.querySelector('b')?.textContent || document.activeElement.textContent`)
const ready = p => until('the daemon’s answer', () => p.run(`performance.getEntriesByName('sure').length > 0`))
async function pictures(p, name) {
  if (!shots) return
  for (const [w, height] of [[500, 900], [1900, 1000]])
    for (const scheme of ['light', 'dark']) {
      await p.size(w, height)
      await p.look(['prefers-color-scheme', scheme])
      await sleep(120)
      await p.shot(join(shots, `HOME-${name}-${w}-${scheme}.png`))
    }
}

test('it shows what waits and what was finished, and nothing he has read or stopped', async (d, c) => {
  fill(d)
  await ask(d)
  const p = await c.open('home.html', [1300, 900])
  await until('the lists', async () => { const r = await rows(p, 'done'); if (r.length !== 3) throw new Error(JSON.stringify([r, p.errors, await p.text()])); return true })
  assert.deepEqual(await rows(p, 'waits'), ['Which hotel should I hold?', 'Renew the certificate'])
  assert.deepEqual(await rows(p, 'done'), ['Fix the login test', 'Compare three hotels in Lisbon', 'Why did the import fail last night?'])
  assert.deepEqual(await rows(p, 'projects'), ['Shop', 'Bloodline', 'Taxes 2026'])
  await pictures(p, 'all')
  assert.deepEqual(p.errors, [])
})

test('a result is read in place, stays while he is here, and is gone the next time', async (d, c) => {
  fill(d)
  const p = await c.open('home.html', [1300, 900])
  await until('the lists', async () => (await rows(p, 'done')).length === 3)
  await ready(p)
  for (const key of ['ArrowDown', 'ArrowDown', 'ArrowDown']) await p.key(key)
  assert.equal(await at(p), 'Compare three hotels in Lisbon')
  const began = Date.now()
  await p.key('Enter')
  await until('the table', () => p.run(`document.querySelectorAll('.inside td').length === 9`))
  measured('from Enter to the whole result, ms', Date.now() - began)
  await pictures(p, 'result')
  await until('it counts as read', () => d.sql('SELECT seen >= changed AS is_ FROM task WHERE id = ?', 'hotels')[0].is_ === 1)
  await sleep(500)
  assert.equal((await rows(p, 'done')).length, 3, 'it stays')
  // On to what goes with it, and back.
  for (let i = 0; i < 12 && (await at(p)) !== 'Go on with this task'; i++) await p.key('ArrowDown')
  assert.equal(await at(p), 'Go on with this task')
  await p.key('Escape')
  assert.equal(await at(p), 'Compare three hotels in Lisbon')
  assert.equal(await p.run(`document.querySelector('.inside')`), null)
  await p.key('Escape')
  assert.equal(await at(p), 'line')
  const next = await c.open('home.html', [1300, 900])
  await ready(next)
  await until('one less', async () => !(await rows(next, 'done')).includes('Compare three hotels in Lisbon'))
  // Work that is done again is new again.
  d.sql('UPDATE task SET changed = ? WHERE id = ?', now(), 'hotels')
  await d.call('task.set', { id: 'hotels', title: 'Compare three hotels in Lisbon again' })
  await until('it is back by itself', async () => (await rows(next, 'done'))[0] === 'Compare three hotels in Lisbon again')
  assert.deepEqual([...p.errors, ...next.errors], [])
})
test('a source in a result opens the page at its words', async (d, c) => {
  fill(d)
  const site = createServer((q, r) => r.writeHead(200, { 'Content-Type': 'text/html' }).end('<title>Largo</title><h1>Casa do Largo</h1><p>Rooms cost 142 euros in May. Breakfast is extra.</p>')).listen(0, '127.0.0.1')
  await until('the site', () => site.listening)
  const url = `http://127.0.0.1:${site.address().port}/largo`
  d.sql('INSERT INTO message(task,at,role,state,text,data) VALUES(?,?,?,?,?,?)', 'hotels', now(), 'agent', 'done', `It costs 142 euros [Largo](${url} "Rooms cost 142 euros in May.").`, '{}')
  const p = await c.open('home.html', [1300, 900])
  await until('the lists', async () => (await rows(p, 'done')).length === 3)
  await p.click('[data-id="hotels"] .row')
  await until('the source', () => p.run(`!!document.querySelector('.said a[data-quote]')`))
  await p.click('.said a[data-quote]')
  const there = await c.attach(t => t.url === url)
  await until('its words', () => there.run(`[...(CSS.highlights.get('bl-here') || [])].map(String)[0] === 'Rooms cost 142 euros in May.'`))
  assert.deepEqual([...p.errors, ...c.worker.errors], [])
  site.close()
})
test('what he takes off the list is gone, and one press brings it back', async (d, c) => {
  fill(d)
  const p = await c.open('home.html', [1300, 900])
  await ready(p)
  await p.run(`document.querySelector('[data-id="claude:77"] .row').focus()`)
  for (const type of ['rawKeyDown', 'keyUp']) await p.cdp('Input.dispatchKeyEvent', { type, key: 'Delete', code: 'Delete', windowsVirtualKeyCode: 46 })
  await until('it is gone', async () => (await rows(p, 'done')).length === 2)
  assert.equal(await at(p), 'Compare three hotels in Lisbon', 'the cursor is on the next')
  await until('kept', () => d.sql(`SELECT * FROM home_seen WHERE id = 'claude:77'`).length === 1)
  await p.click('#said button')
  await until('it is back', async () => (await rows(p, 'done')).length === 3)
  await sleep(600)
  assert.equal((await rows(p, 'done')).length, 3)
  await p.press('Clear', `[...document.querySelectorAll('h2 button')].find(b => b.textContent === 'Clear')`)
  await until('all gone', async () => (await rows(p, 'done')).length === 0)
  await until('in the store', async () => (await d.call('home.get')).done.length === 0)
})
test('a question is answered in place, by one key once it was on the screen', async (d, c) => {
  fill(d)
  const { id } = await ask(d)
  await ask(d, { title: 'A second one?' })
  const p = await c.open('home.html', [1300, 900])
  await ready(p)
  await until('both', async () => (await rows(p, 'waits')).length === 3)
  await p.key('ArrowDown')
  await p.key('Enter')
  await until('the card', () => p.run(`document.querySelectorAll('.inside .choice').length === 2`))
  await pictures(p, 'question')
  await until('it may be answered', () => p.run(`document.querySelector('.choice').getAttribute('aria-disabled') === 'false'`))
  await p.key('2')
  await until('the answer', async () => (await d.call('ask.get', { id })).state === 'answered')
  assert.equal((await d.call('ask.get', { id })).choice, 'b')
  await until('the row is gone', async () => (await rows(p, 'waits'))[0] === 'A second one?')
  assert.equal(await at(p), 'A second one?', 'the next one is under his hand')
  assert.match(await p.text('#said'), /Hotel Rio/)
  assert.deepEqual(p.errors, [])
})
test('a long question can’t be said yes to before all of it was on the screen', async (d, c) => {
  const { id } = await ask(d, { words: 'One more line to read.\n'.repeat(120) })
  const p = await c.open('home.html', [700, 700])
  await ready(p)
  await p.key('ArrowDown')
  await p.key('Enter')
  await until('the card', () => p.run(`document.querySelectorAll('.inside .choice').length === 2`))
  await sleep(700)
  await p.key('1')
  await sleep(300)
  assert.equal((await d.call('ask.get', { id })).state, 'open')
})
test('he sees what Enter does before he presses it', async (d, c) => {
  const url = await site()
  const p = await c.open('home.html', [1300, 900])
  await ready(p)
  const first = async text => {
    await p.run(`line.value = ''`)
    await p.insert(text)
    return (await ways(p))[0]
  }
  for (const [text, does] of [
    ['example.com', 'Go to example.com'], ['https://a.example/x?q=1', 'Go to a.example/x?q=1'], ['localhost:3000', 'Go to localhost:3000'], ['192.168.1.1', 'Go to 192.168.1.1'], ['bbc.co.uk/news', 'Go to bbc.co.uk/news'],
    ['node.js', 'Search the web for node.js'], ['v1.2', 'Search the web for v1.2'], ['weather lisbon', 'Search the web for weather lisbon'], ['what is 3.5 percent of 80', 'Search the web for what is 3.5 percent of 80'], ['ana@example.com', 'Search the web for ana@example.com'], ['javascript:alert(1)', 'Search the web for javascript:alert(1)'],
    ['find me a hotel\nnear the river', 'Give an agent: find me a hotel\nnear the river'],
  ]) assert.equal(await first(text), does)
  await first('weather lisbon')
  assert((await ways(p)).includes('Give an agent: weather lisbon'), 'and the other one is there')
  await pictures(p, 'typing')
  // Escape brings the lists back.
  await p.key('Escape')
  assert.equal(await p.run(`document.getElementById('ways').hidden && !lists.hidden`), true)
  await first(url.slice(7) + '/there')
  await p.key('Enter')
  await until('the site', () => p.run(`location.href === '${url}/there'`))
})
test('a host he knows comes with its first letters, and pages with the words in their name', async (d, c) => {
  const url = await site()
  for (const path of ['/one', '/two', '/report?x=1']) await (await c.tab(url + path)).close()
  const p = await c.open('home.html', [1300, 900])
  await ready(p)
  await until('the history', async () => {
    await p.run(`line.value = ''`)
    await p.insert('127')
    return (await ways(p))[0].startsWith('Go to 127.0.0.1:')
  })
  await p.run(`line.value = ''`)
  await p.insert('report page')
  assert.equal((await ways(p)).at(-1), 'Page /report?x=1')
  await p.key('ArrowUp')
  await p.key('Enter')
  await until('the page', () => p.run(`location.href.endsWith('/report?x=1')`))
})
test('without a plan his words go along to where he connects one', async (d, c) => {
  const p = await c.open('home.html', [1300, 900])
  await ready(p)
  await p.insert('Book the train to Porto')
  await until('it says so', async () => /No plan takes work/.test(await p.text('#ways')))
  await p.key('Ctrl+Enter')
  await until('the panel’s page', () => p.run(`location.pathname === '/task.html' && window.box?.value === 'Book the train to Porto'`))
})

const kept = c => c.worker.run(`chrome.storage.local.get().then(all => Object.fromEntries(Object.entries(all).filter(([k]) => k.startsWith('home:page:')).map(([k, v]) => [v.title, v])))`)
/** Our browser knows itself and has the script that notices, before a page is opened. */
const owned = c => until('the script', () => c.worker.run(`chrome.scripting.getRegisteredContentScripts({ ids: ['middle'] }).then(all => all.length === 1)`))
const watched = async (c, url) => {
  const p = await c.tab(url + '/video')
  await until('the video', () => p.run(`document.querySelector('video').duration > 199`))
  await p.run(`new Promise(done => { const v = document.querySelector('video'); v.onseeked = done; v.currentTime = 76 })`)
  return p
}
test('pages he leaves halfway are there, and one press goes back to the place', async (d, c) => {
  await owned(c)
  const url = await site()
  const a = await c.tab(url + '/article#two')
  const height = await a.run('document.documentElement.scrollHeight')
  await sleep(8200) // that he looks at it for a while is part of it
  await a.run(`scrollTo(0, ${height * 0.5})`)
  await sleep(100)
  const top = await a.run('scrollY')
  const list = await c.tab(url + '/list')
  await list.run('scrollTo(0, 9000)')
  const f = await c.tab(url + '/form')
  for (const [field, text] of [['name', 'Ana Prado'], ['mail', 'ana@example.com'], ['pin', '1234']]) {
    await f.click(`[name=${field}]`)
    await f.type(text)
  }
  const v = await watched(c, url)
  await sleep(2500) // Chrome writes down what is in a form a moment after the last letter
  for (const p of [a, list, f, v]) await p.close()
  const got = await until('all three', async () => { const all = await kept(c); if (Object.keys(all).length < 3) throw new Error(JSON.stringify(all)); return all })
  assert.deepEqual(Object.keys(got).sort(), ['A talk on engines', 'Apply for a stand', 'The bridge at Mostar'])
  assert.deepEqual([got['Apply for a stand'].part, got['Apply for a stand'].of], [2, 4], 'the password doesn’t count')
  assert(!JSON.stringify(got).includes('Prado'), 'nothing he typed is kept')
  const p = await c.open('home.html', [1300, 900])
  await until('the list', async () => (await rows(p, 'middle')).length === 3)
  await pictures(p, 'middle')
  const back = async title => {
    const p = await c.open('home.html', [1300, 900])
    const before = new Set((await c.targets()).map(t => t.targetId))
    await p.press(title, `[...document.querySelectorAll('[data-list=middle] .row')].find(r => r.textContent.includes(${JSON.stringify(title)}))`)
    const to = await c.attach(t => t.type === 'page' && t.url.startsWith(url) && (t.targetId === p.target || !before.has(t.targetId)))
    await until('it is loaded', () => to.run('document.readyState === "complete"'))
    return to
  }
  const form = await back('Apply for a stand')
  await until('what he typed', async () => (await form.run(`document.querySelector('[name=name]').value + document.querySelector('[name=mail]').value`)) === 'Ana Pradoana@example.com')
  const read = await back('The bridge at Mostar')
  await until('the place', async () => Math.abs((await read.run('scrollY')) - top) < 200)
  // Chrome keeps the last 25 closed tabs. After that a page has only its address.
  await read.close()
  await c.worker.run(`chrome.sessions.getRecentlyClosed().then(async all => { for (let i = 0; i < 27; i++) { const t = await chrome.tabs.create({ url: ${JSON.stringify(url)} + '/x' + i, active: false }); await new Promise(r => setTimeout(r, 80)); await chrome.tabs.remove(t.id) } })`)
  const again = await back('The bridge at Mostar')
  await until('the place, by its address', async () => { const y = await again.run('scrollY'); if (Math.abs(y - top) > 200) throw new Error(`${y} for ${top}`); return true })
  const talk = await back('A talk on engines')
  await until('the minute', () => talk.run(`document.querySelector('video').currentTime === 76`))
  // Sent is done.
  await form.click('button')
  await until('the form is done', async () => !(await kept(c))['Apply for a stand'])
})
test('a book of which he has read five screens is there too, and opens at the line', async (d, c) => {
  await owned(c)
  const url = await site()
  const a = await c.tab(url + '/book')
  await sleep(8200)
  await a.run('scrollTo(0, 4500)')
  await a.close()
  await until('kept', async () => (await kept(c))['A long book'])
  // By its address alone, as after a restart.
  const at = 'home:page:' + url + '/book'
  await c.worker.run(`chrome.storage.local.get(${JSON.stringify(at)}).then(all => chrome.storage.local.set({ [${JSON.stringify(at)}]: { ...all[${JSON.stringify(at)}], go: Date.now() } }))`)
  const p = await c.tab(url + '/book')
  await until('the line', async () => { const y = await p.run('scrollY'); if (Math.abs(y - 4500) > 20) throw new Error(y); return true })
  const h = await c.open('home.html', [1300, 900])
  await until('how far', async () => /\b\d% read/.test(await h.text()))
})

test('what goes from Chrome’s history or is forgotten goes from here too', async (d, c) => {
  await owned(c)
  const url = await site()
  const v = await watched(c, url)
  await v.close()
  await until('it is kept', async () => (await kept(c))['A talk on engines'])
  await c.worker.run(`chrome.history.deleteUrl({ url: ${JSON.stringify(url + '/video')} })`)
  await until('gone with the history', async () => !(await kept(c))['A talk on engines'])
  fill(d)
  const w = await watched(c, url)
  await w.close()
  const p = await c.open('home.html', [1300, 900])
  await ready(p)
  await until('it is there', async () => (await rows(p, 'middle')).length === 1 && (await rows(p, 'done')).length === 3)
  await d.call('history.forget', { query: 'hotels' })
  await until('the words are gone', async () => !(await p.text()).includes('Compare three hotels'))
  await until('and from the disk', async () => !(await c.worker.run('chrome.storage.local.get().then(JSON.stringify)')).includes('Compare three hotels'))
})
/** Presses the real key, and gives the page that comes. */
async function fresh(c, key = 'ctrl+t') {
  const before = new Set((await c.targets()).map(t => t.targetId))
  const at = Date.now()
  press(key)
  const t = await until('a new tab', async () => (await c.targets()).find(t => t.type === 'page' && !before.has(t.targetId) && /home.html|newtab|new-tab-page/.test(t.url)))
  return { t, at }
}
test('a new tab of this browser is this page with the cursor in it, and that of his Chrome is not', async (d, c) => {
  await owned(c)
  await sleep(500)
  for (const key of ['ctrl+t', 'ctrl+n', 'ctrl+t']) {
    const { t } = await fresh(c, key)
    const p = await c.attach(x => x.type === 'page' && x.url.endsWith('/home.html') && (x.targetId === t.targetId || !t.url.includes('home.html')))
    await until('the page', () => p.run('document.readyState === "complete" && document.hasFocus()'))
    press('h', 'i')
    await until('the letters', async () => (await p.run('line.value')) === 'hi')
    assert.equal((await c.targets()).filter(t => t.type === 'page' && /newtab|new-tab-page/.test(t.url)).length, 0)
    await p.close()
    await sleep(300)
  }
})
test('Ctrl+Shift+T brings back the page he closed, not an empty new tab', async (d, c) => {
  await owned(c)
  const url = await site()
  await c.tab(url + '/his')
  await sleep(300)
  press('ctrl+w')
  await until('it is closed', async () => !(await c.targets()).some(t => t.url === url + '/his'))
  await c.worker.run('chrome.storage.session.set({ woke: 1 })') // it is on for a while
  for (let i = 0; i < 2; i++) {
    await fresh(c)
    await until('ours', async () => (await c.targets()).some(t => t.url.endsWith('/home.html')))
    await sleep(300)
    press('ctrl+w')
    await until('closed', async () => !(await c.targets()).some(t => t.url.endsWith('/home.html')))
    await sleep(200)
  }
  press('ctrl+shift+t')
  await until('his page', async () => (await c.targets()).some(t => t.url === url + '/his'))
  await until('and only that', async () => !(await c.targets()).some(t => t.url.endsWith('/home.html')))
})
/** Claude Code as documented, for tests: it answers with the words it got. */
const claude = readFileSync(join(root, 'tests/common/claude.py'), 'utf8')
test('work given on the line is begun, and its result is the first thing on the next new tab', async (d, c) => {
  const p = await c.open('home.html', [1300, 900])
  await ready(p)
  await d.call('engine.check', { id: 'claude' })
  await d.call('engine.enable', { id: 'claude' })
  await p.insert('Compare the two offers')
  await until('it names the plan', async () => /Claude Code gets these words/.test(await p.text('#ways')))
  await p.key('Ctrl+Enter')
  await until('its task', () => p.run(`location.pathname === '/task.html' && location.search.startsWith('?id=')`))
  const id = await p.run(`new URLSearchParams(location.search).get('id')`)
  assert.equal((await d.call('task.get', { id })).task.access, 'full')
  await until('it is done', async () => (await d.call('task.get', { id })).task.state === 'done', 15_000)
  await p.close()
  const next = await c.open('home.html', [1300, 900])
  // The task's own page was before his eyes when it ended, so it is new only if it wasn't read there.
  d.sql('UPDATE task SET seen = 0')
  await d.call('task.set', { id, title: 'Compare the two offers' })
  await until('the result', async () => (await rows(next, 'done'))[0] === 'Compare the two offers')
}, { bins: { claude } })
test('without bloodline the line still goes to sites, and what is there is what he saw last', async (d, c) => {
  fill(d)
  const p = await c.open('home.html', [1300, 900])
  await ready(p)
  await p.close()
  c.host(null)
  const q = await c.open('home.html', [1300, 900])
  await until('it says why', async () => /can’t reach bloodline/.test(await q.text('#off')))
  assert.equal((await rows(q, 'done')).length, 3)
  await pictures(q, 'off')
  await q.insert('do my taxes')
  await q.key('Ctrl+Enter')
  await until('his words stay', async () => /Your words stay here/.test(await q.text('#said')))
  assert.equal(await q.run('line.value'), 'do my taxes')
  c.host(c.bin)
})
test('with nothing to show it says what will be here', async (d, c) => {
  const p = await c.open('home.html', [1300, 900])
  await ready(p)
  await until('the words', async () => /Nothing waits for you/.test(await p.text('#calm')))
  await pictures(p, 'empty')
})
test('it is drawn at once with 5,000 pages in the history, and nothing moves when the daemon answers', async (d, c) => {
  fill(d)
  await c.worker.run(`(async () => { for (let i = 0; i < 5000; i += 100) await Promise.all(Array.from({ length: 100 }, (_, k) => chrome.history.addUrl({ url: 'https://site' + (i + k) % 300 + '.example/page/' + (i + k) }))) })()`)
  await (async p => (await ready(p), p.close()))(await c.open('home.html', [1300, 900]))
  const paint = async path => {
    const p = await c.open(path)
    const at = await until('a paint', () => p.run(`performance.getEntriesByName('first-contentful-paint')[0]?.startTime`))
    if (path === 'home.html') {
      await ready(p)
      await sleep(300)
      const [drawn, moved] = await p.run(`new Promise(done => { let all = 0; new PerformanceObserver(l => l.getEntries().forEach(e => (all += e.value))).observe({ type: 'layout-shift', buffered: true }); setTimeout(() => done([performance.getEntriesByName('drawn')[0].startTime, all]), 50) })`)
      assert(drawn <= at, 'the lists are in the first picture')
      assert.equal(moved, 0)
    }
    await p.close()
    return at
  }
  // In turn, so that both have the same machine.
  const all = []
  for (let i = 0; i < 9; i++) all.push([await paint('icons/16.png'), await paint('home.html')])
  const [empty, ours] = [0, 1].map(k => all.map(a => a[k]).sort((a, b) => a - b)[4])
  measured('first paint with 5,000 pages, ms, median of 9', `${Math.round(ours)}; a lone picture: ${Math.round(empty)}`)
  assert(ours < empty + 40, `${ours} against ${empty}`)
})
test('the new tab of his own Chrome stays as it is, and nothing is written down there', async () => {
  delete process.env.BLOODLINE_BROWSER
  const c = await Chrome.start({ home: mkdtempSync(join(process.env.HOME, 'his-')) })
  try {
    await until('it knows', () => c.worker.run(`chrome.storage.local.get('own').then(({ own }) => own === false)`))
    await sleep(500)
    const { t } = await fresh(c)
    await sleep(600)
    assert.match((await c.targets()).find(x => x.targetId === t.targetId).url, /newtab|new-tab-page/)
    assert.equal(await c.worker.run(`chrome.scripting.getRegisteredContentScripts({ ids: ['middle'] }).then(all => all.length)`), 0)
  } finally {
    await c.close()
    process.env.BLOODLINE_BROWSER = '1'
    execFileSync(c.bin, ['stop', '--force'], { env: { ...process.env, BLOODLINE_HOME: c.home } })
  }
})

await run()
