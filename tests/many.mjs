// DISPLAY on your test screen, SHOTS optional. Real daemon, extension and Chrome.
import assert from 'node:assert/strict'
import { writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { test, run, shots, has, lacks, sound } from './panel.real.mjs'
import { until } from './panel.chrome.mjs'

test('S-MANY a queued first run is visible without a page and starts on release', async (d, c) => {
  writeFileSync(join(d.home, 'config.json'), '{"memoryMb":256}')
  const start = (thread, code) => d.run('run', code, '--thread', thread, '--wait', '0').match(/j[0-9a-f]{8}/)[0]
  const first = start('accounts', 'await sleep(60000)')
  await until('first started', async () => (await d.call('look.job', { id: first })).state === 'running')
  const id = start('prices', 'return 42')
  const p = await c.open('task.html', [360, 720])
  await until('connected', () => p.run("import('./panel/state.js').then(m=>m.S.on)"))
  async function find(text) {
    await p.key('Ctrl+k')
    await until('find', () => p.run('!!document.querySelector("dialog[open]")'))
    await p.insert(text)
    await has(p, text, '.found .row')
    await p.key('Enter')
    await has(p, 'Queued for a browser turn')
    await has(p, 'An agent, prices')
    await sound(p)
  }
  async function capture(name) {
    if (shots) for (const scheme of ['light', 'dark']) {
      await p.look(['prefers-color-scheme', scheme])
      await p.shot(join(shots, `S-MANY-${name}-${scheme}.png`))
    }
  }
  await find(id)
  await has(p, 'The time limit hasn’t started.')
  await capture('job')
  const details = await c.open(`task.html?screen=where&of=${id}`, [360, 720])
  await has(details, 'Queued for a browser turn')
  await p.cdp('Page.bringToFront')
  d.run('job', 'cancel', first)
  await lacks(p, 'Queued for a browser turn')
  await has(details, '42', '.where pre')
  assert.match(d.run('job', 'wait', id), /42/)
})
await run()
