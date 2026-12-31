// The small windows for links, and the pages of the panel over a restart of the extension, in a real Chrome without a daemon.
// tests/apart.sh node tests/little.mjs
import assert from 'node:assert/strict'
import { createServer } from 'node:http'
import { rmSync } from 'node:fs'
import { Chrome, sleep, until } from './panel.chrome.mjs'

const site = await new Promise(ok => {
  const s = createServer((q, r) => (r.setHeader('content-type', 'text/html'), r.end(`<title>${q.url}</title><p>A page`))).listen(0, '127.0.0.1', () => ok(s))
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

  // He went on in the first one, so the link opens anew.
  await w.run(`chrome.tabs.query({ windowId: ${first} }).then(([t]) => chrome.tabs.update(t.id, { url: ${JSON.stringify(at('/c'))} }))`)
  await shows(at('/c'))
  await little(at('/a'))
  await shows(at('/a'))
  assert.equal((await windows()).length, 3)
  console.log('ok one that he has left')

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
  const before = (await windows()).map(x => x[0]).sort()
  await c.send('Extensions.loadUnpacked', { path: c.ext })
  // The old worker may still be listed for a moment, and it answers nobody.
  const old = c.worker.target
  c.worker = await c.attach(t => t.type === 'service_worker' && t.url.includes(c.id) && t.targetId !== old)
  const after = await until('the page is back', async () => {
    const all = await c.worker.run(`chrome.windows.getAll({ populate: true, windowTypes: ['popup'] }).then(all => all.map(x => [x.id, x.tabs[0].url]))`)
    return all.find(x => x[0] === id)?.[1] === page && all
  })
  assert.deepEqual(after.map(x => x[0]).sort(), before)
  console.log('ok the panel after an update')
  console.log('all passed')
} finally {
  await c.close()
  site.close()
  rmSync(c.home, { recursive: true, force: true, maxRetries: 9, retryDelay: 100 })
}
