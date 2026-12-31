// What the extension does when things go wrong around it, in a real Chrome with the small daemon. `node tests/ext.mjs [part of a name]…`
import assert from 'node:assert/strict'
import { mkdtempSync, rmSync } from 'node:fs'
import { createServer } from 'node:http'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { Chrome, sleep, until } from './panel.chrome.mjs'
import { Fake } from './panel.fake.mjs'

const tests = []
const test = (name, f) => tests.push({ name, f })
const heard = (d, op) => d.calls.filter(c => c.op === op).map(c => c.arg)
async function site(pages) {
  const s = createServer((q, r) => {
    const page = pages[new URL(q.url, 'http://x').pathname] ?? '<title>Other</title>Other'
    r.setHeader('Content-Type', Buffer.isBuffer(page) ? 'application/pdf' : 'text/html; charset=utf-8').end(page)
  })
  await new Promise(ok => s.listen(0, '127.0.0.1', ok))
  s.unref()
  return `http://127.0.0.1:${s.address().port}`
}
/** One page with nothing on it. */
const PDF = (() => {
  const parts = ['<< /Type /Catalog /Pages 2 0 R >>', '<< /Type /Pages /Kids [3 0 R] /Count 1 >>', '<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] >>']
  let all = '%PDF-1.4\n'
  const at = parts.map((p, i) => { const from = all.length; all += `${i + 1} 0 obj\n${p}\nendobj\n`; return from })
  return Buffer.from(`${all}xref\n0 4\n0000000000 65535 f \n${at.map(a => `${String(a).padStart(10, '0')} 00000 n \n`).join('')}trailer\n<< /Size 4 /Root 1 0 R >>\nstartxref\n${all.length}\n%%EOF\n`)
})()
/** Runs `f` where our scripts in that page run. */
const inside = (c, url, f, ...args) => c.worker.run(`(async () => { const [t] = await chrome.tabs.query({ url: ${JSON.stringify(url)} }); return (await chrome.scripting.executeScript({ target: { tabId: t.id }, args: ${JSON.stringify(args)}, func: ${f} }))[0].result })()`)
const pages = async c => (await c.targets()).filter(t => t.type === 'page').map(t => t.url)

test('the script in one page gets nothing of another', async (d, c) => {
  const at = await site({ '/bank': '<title>Bank</title><main><h1>Balance</h1><p>8,120.00</p></main>', '/other': '<title>Other</title><main><h1>Mine</h1><p>Words</p></main>' })
  await c.tab(at + '/bank')
  await c.tab(at + '/other')
  const id = await c.worker.run(`chrome.tabs.query({ url: '${at}/bank' }).then(([t]) => t.id)`)
  const got = await inside(c, at + '/other', `id => chrome.runtime.sendMessage({ type: 'page.action', tabId: id, action: 'read-once' })`, id)
  assert.equal(got.page.title, 'Other')
  // Our own page may name a tab.
  const p = await c.open('task.html')
  assert.equal(await p.run(`chrome.runtime.sendMessage({ type: 'page.action', tabId: ${id}, action: 'read-once' }).then(r => r.page.title)`), 'Bank')
})

test('Shift+click in a page from before an update still opens the link', async (d, c) => {
  const at = await site({ '/': '<title>Page</title><p><a id=a href="/next">a link</a>' })
  const p = await c.tab(at + '/')
  await c.send('Extensions.loadUnpacked', { path: c.ext })
  await until('the old scripts are cut off', async () => (await pages(c)).length && sleep(800).then(() => true))
  await p.click('#a', { modifiers: 8 })
  await until('the link', async () => (await pages(c)).includes(at + '/next'))
})

test('Alt+Shift+H with a mail open asks who gets it, and starts nothing', async (d, c) => {
  const at = await site({ '/': '<title>Mail</title><main role=main><h2 class=hP data-legacy-thread-id="abc12345">Budget</h2><div class="a3s">Private words</div></main>' })
  const p = await c.tab(at + '/')
  await c.worker.run(`chrome.tabs.query({ url: '${at}/' }).then(([t]) => chrome.scripting.executeScript({ target: { tabId: t.id }, files: ['page/ui.js', 'page/handle-this.js'] })).then(() => 1)`)
  await p.key('Alt+Shift+h')
  await until('the window', async () => (await pages(c)).some(u => u.includes('task.html')))
  await sleep(700)
  assert.equal(heard(d, 'task.new').length, 0)
})

test('what he circles or points at goes along as a picture, and never that of another tab', async (d, c) => {
  const at = await site({ '/': '<title>Chart</title><h1>Chart</h1>', '/bank': '<title>Bank</title>8,120.00' })
  await c.tab(at + '/')
  const rect = { x: 0, y: 0, width: 50, height: 40 }
  const lasso = `rect => chrome.runtime.sendMessage({ type: 'page.lasso.capture', rect })`
  const got = await inside(c, at + '/', lasso, rect)
  assert.deepEqual([got.error, got.width, got.height], [undefined, 50, 40])
  assert.equal([...d.blobs.values()].at(-1).data.subarray(1, 4).toString(), 'PNG')
  const point = await inside(c, at + '/', `rect => chrome.runtime.sendMessage({ type: 'page.point.submit', remark: 'Too small', url: location.href, element: { tag: 'h1', selector: 'h1', rect } })`, rect)
  assert.ok(point.picture?.id)
  // He went on to his bank meanwhile.
  await c.tab(at + '/bank')
  const had = d.blobs.size
  assert.match((await inside(c, at + '/', lasso, rect)).error, /other tab/)
  assert.equal(d.blobs.size, had)
})

test('a PDF is read in its own tab, with his sign-in', async (d, c) => {
  const at = await site({ '/bill.pdf': PDF })
  d.page_pdf = ({ blob }) => ({ text: 'Total 12.00', pages: 1, size: d.blobs.get(blob).data.length })
  await c.send('Target.createTarget', { url: at + '/bill.pdf' })
  const p = await c.open('task.html')
  const id = await until('the PDF', () => c.worker.run(`chrome.tabs.query({}).then(all => all.find(t => t.url.endsWith('.pdf') && t.status === 'complete')?.id)`))
  await sleep(500)
  const got = await p.run(`chrome.runtime.sendMessage({ type: 'page.action', tabId: ${id}, action: 'read-pdf', summarise: true })`)
  assert.deepEqual([got.error, got.pdf?.size], [undefined, PDF.length])
  assert.match(heard(d, 'task.new')[0].text, /Total 12\.00/)
})

test('a task that ends while the worker asks what goes on is over', async (d, c) => {
  const at = await site({})
  const [t, other] = [d.task({ title: 'Long one', state: 'working' }), d.task({ title: 'Compare hotels', state: 'working' })]
  const p = await c.open('home.html')
  await p.run(`chrome.runtime.sendMessage({ visit: '${at}/one', task: ${JSON.stringify({ id: other.id, title: other.title, state: 'working' })} })`)
  await until('its group', () => c.worker.run('chrome.tabGroups.query({}).then(g => g.length)'))
  await p.close()
  let ended = false
  // It ends when the list has gone out and the last answer hasn't.
  d.before = async op => {
    if (op !== 'task.get' || ended) return
    ended = true
    d.task({ id: t.id, state: 'done' })
    await sleep(300)
  }
  for (const l of d.links) l.destroy()
  await until('the end', () => ended)
  await sleep(600)
  d.task({ id: other.id, state: 'done' })
  // Nobody has a reason to stay connected, and the daemon can end.
  await until('nobody is connected', () => d.links.size === 0, 9000)
})

test('the daemon goes while it is asked about a task, and the task is still there', async (d, c) => {
  const at = await site({})
  const t = d.task({ title: 'Compare hotels', state: 'working' })
  const p = await c.open('home.html')
  await p.run(`chrome.runtime.sendMessage({ visit: '${at}/one', task: ${JSON.stringify({ id: t.id, title: t.title, state: 'working' })} })`)
  const all = () => c.worker.run(`Promise.all([chrome.tabGroups.query({}), chrome.alarms.getAll()]).then(([g, a]) => [...g.map(x => x.title), ...a.map(x => x.name)])`)
  await until('its group', async () => (await all())[0] === '› Compare hotels')
  await sleep(500)
  let cut = false
  d.before = async op => { if (op === 'task.get' && !cut) { cut = true; for (const l of d.links) l.destroy() } }
  for (const l of d.links) l.destroy()
  await until('it goes again', () => cut)
  for (let i = 0; i < 40; i++, await sleep(50)) assert.deepEqual(await all(), ['› Compare hotels'])
})

test('Show what changed keeps the last pages, and not all for ever', async (d, c) => {
  const at = await site({})
  await c.worker.run(`chrome.storage.local.set(Object.fromEntries(Array.from({ length: 30 }, (_, i) => ['bl_snap:https://a.example/' + i, { url: 'https://a.example/' + i, at: 1000 + i, markdown: 'x', tables: [] }]))).then(() => 1)`)
  await c.tab(at + '/')
  await inside(c, at + '/', `() => chrome.runtime.sendMessage({ type: 'page.action', action: 'diff' })`)
  const kept = await c.worker.run(`chrome.storage.local.getKeys().then(all => all.filter(k => k.startsWith('bl_snap:')))`)
  assert.equal(kept.length, 10)
  assert.ok(kept.includes('bl_snap:' + at + '/') && kept.includes('bl_snap:https://a.example/29') && !kept.includes('bl_snap:https://a.example/0'))
})

test('the menu of a page has nothing that leads nowhere, and says what became of a press', async (d, c) => {
  const at = await site({ '/': '<title>Page</title><main><h1>Words</h1><p>Some words to read here.</p></main>' })
  await c.tab(at + '/')
  const there = id => c.worker.run(`new Promise(done => chrome.contextMenus.update('${id}', {}, () => done(!chrome.runtime.lastError)))`)
  assert.deepEqual([await there('bl-page-read'), await there('bl-page-cap-vis'), await there('bl-page-cap-reg'), await there('bl-page-cap-full')], [true, false, false, false])
  const press = id => c.worker.run(`chrome.tabs.query({ url: '${at}/' }).then(([tab]) => chrome.contextMenus.onClicked.dispatch({ menuItemId: '${id}', selectionText: 'Some words', frameId: 0 }, tab))`)
  // The toast is in a closed root, so what makes it is asked.
  await c.worker.run(`chrome.tabs.query({ url: '${at}/' }).then(async ([tab]) => { const target = { tabId: tab.id }; await chrome.scripting.executeScript({ target, files: ['page/ui.js'] }); await chrome.scripting.executeScript({ target, func: () => { const { toast } = __blUI; globalThis.said = []; __blUI.toast = (...a) => (said.push(a[0]), toast(...a)) } }) })`)
  const said = words => until(words, async () => (await inside(c, at + '/', '() => said')).at(-1)?.includes(words))
  for (const id of ['bl-page-read', 'bl-sel-sum', 'bl-sel-ask']) {
    const n = heard(d, 'task.new').length
    await press(id)
    await until('a task', () => heard(d, 'task.new').length === n + 1)
    await said('in the panel')
  }
  d.without.add('task.new')
  await press('bl-page-read')
  await said('before the update still runs')
  await press('bl-page-point')
  await until('pointing', () => inside(c, at + '/', `() => __blUI.has('point-box')`))
})

const run = async () => {
  const wanted = process.argv.slice(2)
  let bad = 0
  for (const { name, f } of tests.filter(t => !wanted.length || wanted.some(w => t.name.includes(w)))) {
    const home = mkdtempSync(join(tmpdir(), 'bl-ext-'))
    const d = new Fake(home)
    await d.open()
    let c
    try {
      c = await Chrome.start({ home })
      await Promise.race([f(d, c), sleep(40_000).then(() => { throw new Error('This took too long.') })])
      console.log('ok', name)
    } catch (e) {
      bad++
      console.log('FAILED', name, '\n', e.stack)
    } finally {
      await c?.close()
      await d.close()
      rmSync(home, { recursive: true, force: true, maxRetries: 9, retryDelay: 100 })
    }
  }
  console.log(bad ? `${bad} failed` : 'all passed')
  process.exit(bad ? 1 : 0)
}
await run()
