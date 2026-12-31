// tests/apart.sh node tests/ship-upgrade.mjs /path/to/main/bloodline dist
import assert from 'node:assert/strict'
import { execFile } from 'node:child_process'
import { once } from 'node:events'
import { copyFileSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { createServer } from 'node:http'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { promisify } from 'node:util'

const [old, dist] = process.argv.slice(2)
const home = mkdtempSync(join(tmpdir(), 'ship-main-'))
const bin = join(home, '.local/bin/bloodline')
const env = { PATH: process.env.PATH, HOME: home, BLOODLINE_HOME: home, BLOODLINE_THREAD: 'upgrade' }
const call = async (...args) => (await promisify(execFile)(bin, args, { env, timeout: 30000 })).stdout
const ws = async (op, arg = {}) => JSON.parse(await call('ws', op, JSON.stringify(arg)))
const install = () => promisify(execFile)('sh', ['install.sh', dist], { env })
const site = createServer().listen(0, '127.0.0.1')
try {
  await once(site, 'listening')
  mkdirSync(join(home, '.local/bin'), { recursive: true })
  copyFileSync(old, bin)
  const request = once(site, 'request', { signal: AbortSignal.timeout(15000) })
  const job = (await call('run', `await open('http://127.0.0.1:${site.address().port}'); return 'complete'`, '--background')).match(/j\w{8}/)[0]
  const [, reply] = await request
  await install()
  assert.equal(JSON.parse(await call('status')).version, '0.2.0')
  await assert.rejects(ws('task.list'), /let running jobs finish/)
  reply.end('<title>Ready</title>')
  assert.match(await call('job', 'wait', job), /complete/)
  const task = await ws('task.new', { title: 'Keep' })
  await ws('draft.put', { place: task.id, text: 'unfinished' })
  const ask = await ws('desk.test')
  await install() // identical reinstall must not replace the rollback copy
  const marker = join(home, 'logins/.key-id')
  writeFileSync(marker, '')
  await assert.rejects(call('rollback'), /protected sessions/)
  rmSync(marker)
  await call('rollback')
  assert.match(await call('job', 'wait', job), /complete/)
  assert.equal(JSON.parse(await call('status')).version, '0.2.0')
  await install()
  assert.equal((await ws('task.get', { id: task.id })).task.title, 'Keep')
  assert.equal((await ws('draft.get', { place: task.id })).text, 'unfinished')
  assert.equal((await ws('ask.list'))[0].id, ask.id)
  console.log('main → workspace → main → workspace: job, task, draft and question kept')
} finally {
  site.close()
  try { await call('stop', '--force') } finally { rmSync(home, { recursive: true, force: true }) }
}
