// What he had forgotten is gone from Chrome's own files too, whichever part kept it there, and doesn't come back from a Chrome that was
// away. A real Chrome and the real daemon. The daemon's half is in forgotten.rs.
import assert from 'node:assert/strict'
import { readFileSync, readdirSync } from 'node:fs'
import { join } from 'node:path'
import { sleep, until } from './panel.chrome.mjs'
import { run, test } from './panel.real.mjs'

const WORD = 'zanzibar'
/** Chrome's files for the panel that have the word, also in what is only marked as removed. */
const files = c => {
  const at = join(c.dir, 'Default/Local Extension Settings', c.id)
  return readdirSync(at).filter(f => { try { return readFileSync(join(at, f)).toString('latin1').toLowerCase().includes(WORD) } catch { return false } })
}
const store = (c, what) => c.worker.run(`chrome.storage.local.set(${JSON.stringify(what)})`)
const kept = c => c.worker.run('chrome.storage.local.get().then(all => JSON.stringify(all))')

test('a word is gone from what every part keeps in Chrome, and from its files', async (d, c) => {
  await d.call('margin.put', { id: 'm1', url: 'https://a.example/1', quote: `The boat to ${WORD} leaves.` })
  const b = await d.call('bend.add', { text: JSON.stringify({ kind: 'change of a site', site: 'b.example', name: 'x', css: `.${WORD}{color:red}`, steps: [] }) })
  await d.call('bend.set', { id: b.id, on: true })
  await d.call('calm.sync', { sites: { [`${WORD}.example`]: { what: 'off', at: Date.now() / 1000 } } })
  const p = await c.open('task.html?screen=site', [380, 700])
  await until('all of it is in Chrome', async () => { const all = await kept(c); return [`mark:https://a.example/1`, 'bend:b.example', `${WORD}.example`].every(k => all.includes(k)) })
  const at = Date.now() / 1000
  await store(c, {
    'home:page:https://a.example/2': { kind: 'read', part: 40, of: 100, url: 'https://a.example/2', title: WORD, at },
    'home:kept': { waits: [], done: [{ kind: 'task', id: 't', title: WORD, line: '', at }], projects: [] },
    'place:': { is: { 'https://a.example/1': { words: WORD, at } } },
    'reel:https://a.example/v': { is: { task: WORD } },
    'bend-notes:b.example': { x: { seen: { [WORD]: [true] } } },
  })
  await until('it is in the files', () => files(c).length > 0)
  // A choice that this Chrome made while bloodline couldn't be told, and a mark that waits here.
  await store(c, { margin_out: [['margin.put', { id: 'm2', url: 'https://a.example/3', quote: `Late from ${WORD}`, made: at - 60 }]] })
  await d.call('history.forget', { query: WORD })
  await until('nothing kept has it', async () => !(await kept(c)).includes(WORD), 20_000)
  await until('and none of the files', () => files(c).length === 0, 20_000)
  await sleep(1500)
  assert.equal((await kept(c)).includes(WORD), false, 'it does not come back')
  assert.deepEqual([(await d.call('margin.list')).total, (await d.call('bend.list')).length, Object.keys((await d.call('calm.sync')).sites)], [0, 0, []])
  assert.deepEqual([...p.errors, ...c.worker.errors], [])
}, { limit: 80_000 })
await run()
