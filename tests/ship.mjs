// DISPLAY on a private X server. BLOODLINE points to the built binary.
// node tests/ship.mjs dist/*-store.zip
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { copyFileSync, mkdtempSync, readFileSync, renameSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import { Chrome, until } from './panel.chrome.mjs'

const home = mkdtempSync(join(tmpdir(), 'ship-'))
const bin = join(home, 'bloodline')
copyFileSync(process.env.BLOODLINE, bin)
writeFileSync(join(home, 'config.json'), '{"idleMinutes":0.04}')
const zip = process.argv[2]
process.env.HOME = home
process.env.BLOODLINE_HOME = home
delete process.env.XDG_CONFIG_HOME
process.env.PATH = dirname(bin) + ':' + process.env.PATH
if (!process.env.CHROME) process.env.CHROME = execFileSync('sh', ['-c', 'command -v google-chrome-stable || command -v google-chrome']).toString().trim()
const cli = (...args) => execFileSync(bin, args, { encoding: 'utf8' })
const c = new Chrome()
c.home = home
c.dir = join(home, 'google-chrome')
const ext = join(home, 'store')
try {
  execFileSync('unzip', ['-q', zip, '-d', ext])
  const manifest = JSON.parse(readFileSync(join(ext, 'manifest.json')))
  assert(!manifest.key && !manifest.update_url)
  c.run([])
  c.id = (await c.send('Extensions.loadUnpacked', { path: ext })).id
  // Simulate pinning the dashboard ID. Unpacked builds without a key get a path-dependent ID.
  const host = readFileSync(join(dirname(zip), 'store-host.py'), 'utf8')
  execFileSync('python3', ['-c', host.replace(/^item = .*$/m, 'item = "' + c.id + '"')], { env: { ...process.env, XDG_CONFIG_HOME: home } })
  const task = JSON.parse(cli('ws', 'task.new', '{"title":"Read the release notes"}'))
  const page = await c.open('task.html?panel', [380, 700])
  await until('the task from the daemon', () => page.run(`!!document.querySelector('[data-id="${task.id}"]')`))
  await page.click(`[data-id="${task.id}"]`)
  await until('the cursor', () => page.run('document.activeElement === box'))
  await page.type('Check both packages')
  await until('draft saved', () => JSON.parse(cli('ws', 'draft.get', JSON.stringify({ place: task.id }))).text === 'Check both packages')
  const pid = JSON.parse(cli('status')).pid
  copyFileSync(bin, bin + '.new')
  renameSync(bin + '.new', bin)
  await until('panel restarted the daemon', () => JSON.parse(cli('status')).pid !== pid)
  cli('ws', 'task.set', JSON.stringify({ id: task.id, title: 'Review the packages' }))
  await until('live title', async () => await page.text('#title') === 'Review the packages')
  assert.equal(await page.run('box.value'), 'Check both packages')
  if (process.env.SHOTS) for (const scheme of ['light', 'dark']) {
    await page.look(['prefers-color-scheme', scheme])
    await page.shot(join(process.env.SHOTS, 'SHIP-' + scheme + '.png'))
  }
  assert.deepEqual(page.errors, [])
  console.log('Store ZIP reconnected through the native host and kept the draft.')
} finally {
  if (c.p) await c.close()
  try { cli('stop') } finally { rmSync(home, { recursive: true, force: true }) }
}
