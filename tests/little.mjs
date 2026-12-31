// The small windows for links, and the pages of the panel over a restart of the extension, in a real Chrome without a daemon.
// tests/apart.sh node tests/little.mjs
import assert from 'node:assert/strict'
import { createServer } from 'node:http'
import { rmSync } from 'node:fs'
import { Chrome, sleep, until } from './panel.chrome.mjs'

const site = await new Promise(ok => {
  const s = createServer((q, r) => (r.setHeader('content-type', 'text/html'), r.end(`<title>${q.url}</title><p>A page <a href=/link>on</a><script>keys=[];onkeydown=e=>keys.push(e.key)</script>`))).listen(0, '127.0.0.1', () => ok(s))
})
const at = path => `http://127.0.0.1:${site.address().port}${path}`
const c = await Chrome.start({ host: false })
try {
  const w = c.worker
  const windows = () => w.run(`chrome.windows.getAll({ populate: true, windowTypes: ['popup'] }).then(all => all.map(x => [x.id, x.focused, x.tabs[0].pendingUrl || x.tabs[0].url]))`)
  const little = url => w.run(`chrome.windows.create({ type: 'popup', url: ${JSON.stringify(c.url('little.html?u=' + encodeURIComponent(url)))} }).then(x => x.id)`)
  const shows = url => until(url, async () => (await windows()).find(x => x[2] === url))

  // The same link again: the window that has it, and no second one.
  await little(at('/a'))
  const [first] = await shows(at('/a'))
  await little(at('/b'))
  await shows(at('/b'))
  const third = await little(at('/a'))
  await until('the third is gone', async () => !(await windows()).some(x => x[0] === third))
  assert.deepEqual((await windows()).map(x => x[2]).sort(), [at('/a'), at('/b')])
  await until('the first comes forward', async () => (await w.run('chrome.windows.getLastFocused().then(x => x.id)')) === first)
  console.log('ok a link that is open already')

  // Several at once, as from a list of mails: the keys have to work in each.
  const few = ['/k1', '/k2', '/k3', '/k4']
  await Promise.all(few.map(path => little(at(path))))
  for (const path of few) await shows(at(path))
  await until('all of them are known', async () => (await w.run(`chrome.storage.session.get('little').then(x => x.little.length)`)) === 6)
  await w.run(`chrome.tabs.query({ url: ${JSON.stringify(at('/k*'))} }).then(all => chrome.tabs.remove(all.map(t => t.id)))`)
  await until('none that is gone', async () => (await w.run(`chrome.storage.session.get('little').then(x => x.little.length)`)) === 2)
  console.log('ok several at once')

  // He went on in the first one, so the link opens anew.
  await w.run(`chrome.tabs.query({ windowId: ${first} }).then(([t]) => chrome.tabs.update(t.id, { url: ${JSON.stringify(at('/c'))} }))`)
  await shows(at('/c'))
  await little(at('/a'))
  await shows(at('/a'))
  assert.equal((await windows()).length, 3)
  console.log('ok one that he has left')

  // Kept as a tab, it is a page like any other: Ctrl+Enter sends there again.
  await little(at('/kept'))
  await shows(at('/kept'))
  const kept = await c.attach(t => t.url === at('/kept'))
  await until('its keys', () => kept.run('document.readyState === "complete"'))
  await until('it is a tab', async () => (await kept.key('Ctrl+Enter'), await sleep(200), w.run(`chrome.tabs.query({ url: ${JSON.stringify(at('/kept'))}, windowType: 'normal' }).then(t => t.length)`)))
  await kept.run('keys = []')
  await kept.key('Ctrl+Enter')
  assert.deepEqual(await kept.run('keys'), ['Enter'])
  console.log('ok a page he kept has its keys')

  // Escape closes what the page has open, or leaves a field of it, before it closes the window.
  const own = await little(at('/own'))
  await shows(at('/own'))
  const theirs = await c.attach(t => t.url === at('/own'))
  await until('its keys', () => theirs.run('document.readyState === "complete"'))
  await sleep(300)
  await theirs.run(`document.body.append(Object.assign(document.createElement('dialog'), { textContent: 'Theirs' })); document.querySelector('dialog').showModal()`)
  await theirs.key('Escape')
  await until('theirs is closed', () => theirs.run(`!document.querySelector('dialog').open`))
  await theirs.run(`{ const box = document.body.appendChild(document.createElement('my-box')).attachShadow({ mode: 'open' }); box.innerHTML = '<input>'; box.firstChild.focus() }`)
  await theirs.key('Escape')
  await sleep(400)
  assert((await windows()).some(x => x[0] === own), 'the window stays')
  await theirs.run('document.activeElement.blur()')
  await theirs.key('Escape').catch(() => {})
  await until('the window is closed', async () => !(await windows()).some(x => x[0] === own))
  console.log('ok Escape')

  // Only our own page may say that it is a small window.
  const other = await c.open('task.html')
  await other.run(`chrome.runtime.sendMessage({ little: 'opened', url: ${JSON.stringify(at('/b'))} })`)
  assert.equal(await other.run('1'), 1)
  await other.close()
  console.log('ok other pages')

  // Another extension's page in a new browser comes up behind ours.
  const { targetId } = await c.send('Target.createTarget', { url: 'about:blank' })
  const file = 'file:///tmp/welcome/bloodline-move.html#welcome:'
  await w.run(`chrome.tabs.query({ url: 'about:blank', active: true }).then(([t]) => chrome.tabs.update(t.id, { url: ${JSON.stringify(file)} }))`)
  await until('our page', async () => (await c.targets()).find(t => t.targetId === targetId)?.url.includes('screen=move'))
  await w.run(`chrome.tabs.create({ url: ${JSON.stringify(at('/theirs'))} }).then(() => 1)`)
  const front = () => w.run(`chrome.tabs.query({ active: true, windowType: 'normal' }).then(([t]) => t.pendingUrl || t.url)`)
  await until('ours is in front', async () => /screen=move/.test(await front()))
  assert.equal(await w.run(`chrome.tabs.query({ url: ${JSON.stringify(at('/theirs'))} }).then(t => t.length)`), 1)
  // What he opens himself stays.
  await w.run(`chrome.tabs.create({}).then(() => 1)`)
  await sleep(300)
  assert.match(await front(), /^chrome:\/\/new/)
  console.log('ok our page stays in front')

  // An update closes our pages. The panel's window gets its page again, in the same place, and no new window comes up.
  const page = c.url('task.html?last')
  const id = await w.run(`chrome.windows.create({ type: 'popup', url: ${JSON.stringify(page)} }).then(x => x.id)`)
  await shows(page)
  await w.run(`chrome.storage.local.set({ reopen: [{ url: ${JSON.stringify(page)}, windowId: ${id}, type: 'popup' }] })`)
  const old = await c.tab(at('/old'))
  const before = (await windows()).map(x => x[0]).sort()
  const { target } = c.worker // it is still there for a moment, and never answers
  await c.send('Extensions.loadUnpacked', { path: c.ext })
  c.worker = await c.attach(t => t.type === 'service_worker' && t.url.includes(c.id) && t.targetId !== target)
  const after = await until('the page is back', async () => {
    const all = await c.worker.run(`chrome.windows.getAll({ populate: true, windowTypes: ['popup'] }).then(all => all.map(x => [x.id, x.tabs[0].url]))`)
    return all.find(x => x[0] === id)?.[1] === page && all
  })
  assert.deepEqual(after.map(x => x[0]).sort(), before)
  console.log('ok the panel after an update')

  // A page from before the update can't reach the worker any more. Its links are Chrome's again.
  await old.cdp('Page.bringToFront')
  await old.click('a', { modifiers: 8 })
  await until('Shift+click opens a window', async () => (await c.targets()).some(t => t.url === at('/link')))
  console.log('ok a page from before the update')
  console.log('all passed')
} finally {
  await c.close()
  site.close()
  rmSync(c.home, { recursive: true, force: true, maxRetries: 9, retryDelay: 100 })
}
