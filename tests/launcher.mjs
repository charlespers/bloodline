// The panel's half of the desktop's launcher, in a real Chrome against the small daemon. `node tests/launcher.mjs`
import assert from 'node:assert/strict'
import { mkdtempSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { Chrome, sleep, until } from './panel.chrome.mjs'
import { Fake } from './panel.fake.mjs'

const home = mkdtempSync(join(tmpdir(), 'bl-launcher-'))
const d = new Fake(home)
const said = new Map()
const plain = d.call.bind(d)
d.call = async (op, arg, link) => {
  if (op === 'launcher.here') return said.set(arg.id, arg), {}
  if (op === 'desk.front') return true
  return plain(op, arg, link)
}
let last = 0
const ask = async (want, arg, to) => {
  const id = 'a' + ++last
  d.tell('launcher', { live: { id, want, arg, to } })
  return until(`an answer to ${want}`, () => said.get(id))
}
const wait = () => until('it listens', () => [...d.links].some(l => l.scopes?.includes('launcher')))
const tests = {
  async 'his tabs come with the one he used last first, and a pick goes there'(c) {
    await c.tab('data:text/html,<title>Not a page of the web</title>')
    const { got, from } = await ask('tabs')
    assert.deepEqual(got.map(t => t.title), ['Second', 'First'])
    const first = got[1]
    assert.equal((await ask('tab', first.key, from)).error, undefined)
    const active = await c.worker.run(`chrome.tabs.query({ active: true }).then(t => t.map(t => t.title))`)
    assert(active.includes('First'), active)
    // For another page than this one, nothing happens here.
    d.tell('launcher', { live: { id: 'other', want: 'tab', arg: got[0].key, to: 'someone else' } })
    await ask('who')
    assert(!said.has('other'))
  },
  async 'the pages from before are there, and none of it once he has disconnected his pages'(c) {
    assert((await ask('past')).got.some(p => p.title === 'First'))
    await c.worker.run(`chrome.storage.local.set({ pages: { off: true, number: 5 } })`)
    for (const want of ['tabs', 'past']) {
      const { got, error } = await ask(want)
      assert.equal(got, undefined)
      assert.match(error, /You disconnected your pages/)
    }
    await c.worker.run(`chrome.storage.local.set({ pages: { off: false, number: 6 } })`)
  },
  async 'a new task takes only its own words, and his draft with what he attached stays'(c, p) {
    await p.run(`box.focus()`)
    await p.type('half a thought')
    await until('the draft', () => d.drafts.get('new')?.text === 'half a thought')
    // Its last word on the draft may still be on its way, there and back.
    await until('it is quiet', () => Date.now() - d.calls.at(-1).at > 700)
    await p.close()
    d.drafts.set('new', { text: 'half a thought', data: { attach: [{ kind: 'task', id: 't-secret', title: 'Secret' }] } })
    p = await c.open('task.html?last', [480, 740])
    await wait()
    await until('the draft is back', () => p.run(`box.value === 'half a thought' && document.querySelector('#chips').innerText.includes('Secret')`))
    await ask('start', 'book a table')
    const [made] = await until('the task', () => d.calls.filter(c => c.op === 'task.new').length && d.calls.filter(c => c.op === 'task.new').map(c => c.arg))
    assert.equal(made.text, 'book a table')
    assert(!JSON.stringify(made).includes('secret'), JSON.stringify(made))
    await until('his draft is still kept', () => d.drafts.get('new')?.text === 'half a thought' && JSON.stringify(d.drafts.get('new')).includes('secret'))
  },
}
let failed = 0
let c
try {
  d.engines = [{ id: 'claude', name: 'Claude Code', state: 'ready', enabled: true, models: [], login: '' }]
  await d.open()
  c = await Chrome.start({ home })
  const { createServer } = await import('node:http')
  const server = createServer((q, to) => to.setHeader('Content-Type', 'text/html').end(`<title>${q.url === '/1' ? 'First' : 'Second'}</title>`)).listen(0, '127.0.0.1')
  await new Promise(done => server.once('listening', done))
  for (const n of [1, 2]) await c.tab(`http://127.0.0.1:${server.address().port}/${n}`)
  const p = await c.open('task.html?last', [480, 740])
  await wait()
  for (const [name, f] of Object.entries(tests)) {
    try {
      await f(c, p)
      console.log(`ok   ${name}`)
    } catch (e) {
      failed++
      console.log(`FAIL ${name}\n     ${String(e.stack || e).split('\n').slice(0, 10).join('\n     ')}`)
    }
  }
  server.close()
} finally {
  await c?.close().catch(() => {})
  await d.close().catch(() => {})
  rmSync(home, { recursive: true, force: true, maxRetries: 9, retryDelay: 100 })
}
process.exit(failed ? 1 : 0)
