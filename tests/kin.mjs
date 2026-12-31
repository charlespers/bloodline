// DISPLAY=:7 BLOODLINE_TEST_DESKTOP=1 tests/apart.sh node tests/kin.mjs
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { mkdirSync, mkdtempSync, readFileSync, renameSync, rmSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { tmpdir } from 'node:os'
import { DatabaseSync } from 'node:sqlite'
import { Chrome, until } from './panel.chrome.mjs'
import { has, lacks, push, run, shots, sound, test } from './panel.real.mjs'

process.env.CHROME ||= execFileSync('sh', ['-c', 'command -v google-chrome-stable || command -v google-chrome'], { encoding: 'utf8' }).trim()
const root = mkdtempSync(join(tmpdir(), 'bl-kin-'))
process.env.BLOODLINE_ROOT = root
delete process.env.XDG_DATA_HOME
process.on('exit', () => rmSync(root, { recursive: true, force: true }))

function source(d, folder, name, ...sites) {
  const dir = join(d.home, '.config', folder)
  const path = join(dir, 'Default')
  mkdirSync(path, { recursive: true })
  writeFileSync(join(dir, 'Local State'), JSON.stringify({ profile: { info_cache: { Default: { name } } } }))
  const history = new DatabaseSync(join(path, 'History'))
  const cookies = new DatabaseSync(join(path, 'Cookies'))
  history.exec('CREATE TABLE urls(url TEXT,visit_count INTEGER,hidden INTEGER)')
  cookies.exec('CREATE TABLE cookies(host_key TEXT,is_httponly INTEGER,is_secure INTEGER,last_access_utc INTEGER,top_frame_site_key DEFAULT "",has_expires DEFAULT 0,expires_utc DEFAULT 0)')
  for (const host of sites.concat('claude.ai')) {
    history.prepare('INSERT INTO urls VALUES(?,2,0)').run('https://' + host)
    cookies.prepare('INSERT INTO cookies(host_key,is_httponly,is_secure,last_access_utc) VALUES(?,1,1,1)').run(host)
  }
  history.close()
  cookies.close()
  return path
}

async function check(p, name) {
  await sound(p)
  if (shots) for (const scheme of ['light', 'dark']) {
    await p.look(['prefers-color-scheme', scheme])
    await p.shot(join(shots, 'KIN-' + name + '-' + scheme + '.png'))
  }
}

test('KIN choose a profile, clear selections when switching, move only on confirmation', async (d, c) => {
  d.run('setup', '--browser', 'brave,edge', '--yes')
  const brave = source(d, 'BraveSoftware/Brave-Browser', 'Personal', 'shop.example')
  const edge = source(d, 'microsoft-edge', 'Studio', 'mail.example', 'team.example')
  const p = await c.open('task.html?screen=setup&of=signins', [360, 850])
  await push(p, 'Use browser accounts')
  await has(p, '1 site')
  await has(p, '2 sites')
  await lacks(p, 'claude.ai')
  await p.click('.bring input[type=checkbox]')
  await has(p, 'Let agents use 1 account')
  await p.run("document.querySelector('.bring input:checked').focus()")
  await p.key('ArrowDown')
  await has(p, 'Choose the sites first')
  await lacks(p, 'Let agents use 1 account')
  await check(p, 'accounts')
  const q = await c.open('task.html?screen=setup&of=browser', [360, 850])
  await push(q, 'Move to Bloodline')
  await has(q, 'Bring it over')
  await check(q, 'browser')
  await q.run('document.querySelector("#talk select").focus()')
  await q.key('ArrowDown')
  await has(q, 'Bring it over')
  const path = await q.run("document.querySelector('#talk option:checked').innerText")
  await push(q, 'Bring it over')
  await has(q, 'What came over')
  assert.equal(readFileSync(join(d.home, '.local/share/bloodline/browser/came-from'), 'utf8'), path.includes('Studio') ? edge : brave)
  await check(q, 'imported')
}, { bins: { brave: '#!/bin/sh\nexit 1', 'microsoft-edge': '#!/bin/sh\nexit 1' } })

test('KIN empty and unreadable profiles', async (d, c) => {
  const p = await c.open('task.html?screen=setup&of=signins', [360, 850])
  await push(p, 'Use browser accounts')
  await has(p, 'No browser profiles')
  await check(p, 'empty')
  const path = source(d, 'microsoft-edge', 'An unusually long profile name that should wrap in the panel')
  writeFileSync(join(path, 'Cookies'), 'bad file')
  const q = await c.open('task.html?screen=setup&of=signins', [360, 850])
  await push(q, 'Use browser accounts')
  await has(q, 'Unavailable')
  await check(q, 'error')
})

test('KIN two accounts on the same site never renew one another', async (d, c) => {
  const dir = join(d.home, '.config/google-chrome')
  for (const name of ['Default', 'Profile 1']) {
    const seed = Object.assign(new Chrome(), { home: d.home, dir: join(d.home, name) })
    seed.run(['--headless=new'])
    try {
      await seed.send('Storage.setCookies', { cookies: [{ name: 'fixture', value: name, domain: 'shop.example',
        path: '/', httpOnly: true, secure: true, expires: Date.now() / 1000 + 3600 }] })
    } finally { await seed.close() }
    const path = join(dir, name)
    mkdirSync(path, { recursive: true })
    renameSync(join(seed.dir, 'Default/Cookies'), join(path, 'Cookies'))
    const db = new DatabaseSync(join(path, 'History'))
    db.exec("CREATE TABLE urls(url TEXT,visit_count INTEGER,hidden INTEGER); INSERT INTO urls VALUES('https://shop.example/',4,0)")
    db.close()
  }
  const p = await c.open('task.html?screen=setup&of=signins', [360, 850])
  await push(p, 'Use browser accounts')
  for (const n of [1, 2]) {
    await has(p, 'shop.example')
    await lacks(p, 'Agents have it.')
    await p.click('.bring input[type=checkbox]')
    await push(p, 'Let agents use 1 account')
    await until('separate account', async () => (await d.call('login.list')).length === n)
    await has(p, 'Agents have it.')
    await p.run("document.querySelector('.bring input:checked').focus()")
    await p.key('ArrowDown')
  }
  await has(p, 'Agents have it.')
  assert.deepEqual((await d.call('login.list')).map(l => l.name).sort(), ['shop', 'shop-2'])
  await push(p, 'Forget', '[data-login=shop]')
  await push(p, 'Forget shop')
  await until('forgot just the first', async () => (await d.call('login.list')).length === 1)
  await lacks(p, 'Agents have it.')
  await p.run("document.querySelector('.bring input:checked').focus()")
  await p.key('ArrowDown')
  await has(p, 'Agents have it.')
}, { bins: { 'secret-tool': '#!/bin/sh\ncase "$1" in store) cat > "$0.key";; lookup) cat "$0.key";; esac' } })
await run()
