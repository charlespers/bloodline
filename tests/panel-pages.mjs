// What was only reachable from a terminal: sign-ins, apps, phone, what agents read, open tabs, forgetting, set up, branches.
// In a real Chrome against the real daemon. `node tests/panel-pages.mjs [part of a name]…`, with SHOTS=folder also pictures.
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { createServer, request } from 'node:http'
import { join } from 'node:path'
import { DatabaseSync } from 'node:sqlite'
import { beside, sleep, until } from './panel.chrome.mjs'
import { bin, Daemon, has, lacks, look, measured, now, push, run, shots, sound, sum, test } from './panel.real.mjs'

beside.part = +(process.env.PART || 0) // for several runs at the same time

// ---- stand-ins
/** A keyring as secret-tool shows it. Not a real Secret Service. */
const KEYRING = `#!/bin/sh
cd "$HOME"
umask 077
case "$1" in
store) cat > "key.$4" ;;
lookup) test ! -f locked || exit 1; cat "key.$3" ;;
*) exit 1 ;;
esac`
/** Claude Code that does what the message says, a line each: "read URL", "read URL as NAME", "press BUTTON", "wait SECONDS". The rest is its answer. */
const PLAN = `#!/usr/bin/python3
import json,sys,os,subprocess,time
def emit(**v): print(json.dumps(v),flush=True)
if sys.argv[1]=='auth':
    emit(loggedIn=True,authMethod='claude.ai'); sys.exit()
m=json.loads(sys.argv[sys.argv.index('--mcp-config')+1])['mcpServers'].get('bloodline')
for line in sys.stdin:
    v=json.loads(line)
    if v['type']=='control_request':
        emit(type='control_response',response=dict(request_id=v['request_id'],subtype='success',response=dict(models=[])))
        continue
    emit(type='system',session_id='s'); emit(type='user',uuid=v['uuid'])
    p=subprocess.Popen([m['command']]+m['args'],env=m['env'],text=True,stdin=-1,stdout=-1)
    def ask(method,**params):
        print(json.dumps(dict(id=1,method=method,params=params)),file=p.stdin,flush=True)
        return json.loads(p.stdout.readline())['result']
    out=[]
    for call in v['message']['content'].splitlines():
        w=call.split()
        if w[:1]==['tools']: out.append(' '.join(t['name'] for t in ask('tools/list')['tools']))
        elif w[:1]==['read'] and w[1].startswith('http'):
            r=ask('tools/call',name='read',arguments=dict(url=w[1],**(dict(login=w[3]) if len(w)>3 else {})))
            out.append(('refused ' if r['isError'] else '')+r['content'][0]['text'].replace('\\n',' '))
        elif w[:1]==['press']:
            r=ask('tools/call',name='press',arguments=dict(button=w[1],reason='You asked for it'))
            out.append(('refused ' if r['isError'] else '')+r['content'][0]['text'].replace('\\n',' '))
        elif w[:1]==['wait']: time.sleep(float(w[1]))
        else: out.append(call)
    p.terminate()
    emit(type='result',subtype='success',session_id='s',result='\\n'.join(out) or 'Nothing',usage=dict(input_tokens=1,output_tokens=1))
`
const bins = { claude: PLAN, 'secret-tool': KEYRING }
/** A shop that ends a sign-in when the test says so. Its page /enter signs in by itself, as he would by typing. */
async function shop() {
  const s = { good: 'first', entered: 0, asked: [] }
  const server = createServer((q, r) => {
    const { pathname } = new URL(q.url, 'http://x')
    s.asked.push(pathname)
    const html = (text, more = {}) => r.writeHead(more.status || 200, { 'Content-Type': 'text/html; charset=utf-8', ...more.head }).end(text)
    const known = (q.headers.cookie || '').includes(`sid=${s.good}`)
    if (pathname === '/enter') return s.entered++, html('<title>Shop</title><p>Welcome back', { head: { 'Set-Cookie': `sid=${s.good}; Path=/; Max-Age=9999` } })
    if (pathname === '/login') return html('<title>Sign in</title><form><input name=user><input type=password name=p><button>Sign in</button></form>')
    if (pathname === '/orders' && !known) return html('', { status: 302, head: { Location: '/login' } })
    if (pathname === '/note') return html('<title>Note</title><input name=to value=ana@example.com><textarea name=text>Hi Ana</textarea><button onclick="fetch(\'/send\',{method:\'POST\',body:JSON.stringify({to:document.querySelector(\'input\').value,text:document.querySelector(\'textarea\').value})})">Send</button>')
    html(`<title>${pathname}</title><p>Order 7 is on its way`)
  })
  await new Promise(done => server.listen(0, '127.0.0.1', done))
  server.unref()
  return Object.assign(s, { url: `http://127.0.0.1:${server.address().port}` })
}
/** A sign-in as an earlier version left it: not encrypted. */
const seed = (d, name, url, more = {}) => {
  mkdirSync(join(d.home, 'logins'), { recursive: true })
  writeFileSync(join(d.home, `logins/${name}.json`), JSON.stringify({ url: `${url}/enter`, signed: 's1', cookies: [{ name: 'sid', value: 'first', domain: '127.0.0.1', path: '/' }], storage: {}, ...more }))
}
/** His Chrome with an account on a shop and on an AI plan, and what an advertiser left. */
function hisChrome(home) {
  const dir = join(home, '.config/google-chrome')
  mkdirSync(join(dir, 'Default'), { recursive: true })
  writeFileSync(join(dir, 'Local State'), JSON.stringify({ profile: { info_cache: { Default: { name: 'Ana' } } } }))
  let db = new DatabaseSync(join(dir, 'Default/Cookies'))
  const columns = 'creation_utc INTEGER,host_key TEXT,top_frame_site_key TEXT,name TEXT,value TEXT,encrypted_value BLOB,path TEXT,expires_utc INTEGER,is_secure INTEGER,is_httponly INTEGER,last_access_utc INTEGER,has_expires INTEGER,is_persistent INTEGER,priority INTEGER,samesite INTEGER,source_scheme INTEGER,source_port INTEGER,last_update_utc INTEGER,source_type INTEGER,has_cross_site_ancestor INTEGER'
  db.exec(`CREATE TABLE meta(key LONGVARCHAR NOT NULL UNIQUE PRIMARY KEY, value LONGVARCHAR); INSERT INTO meta VALUES('version','24'),('last_compatible_version','24');
    CREATE TABLE cookies(${columns.replaceAll(/(INTEGER|TEXT|BLOB)/g, '$1 NOT NULL')});
    CREATE UNIQUE INDEX cookies_unique_index ON cookies(host_key, top_frame_site_key, has_cross_site_ancestor, name, path, source_scheme, source_port)`)
  const at = (Math.floor(Date.now() / 1000) + 11644473600) * 1e6
  for (const [i, host] of ['.shop.example', '.claude.ai', '.ads.example'].entries()) db.exec(`INSERT INTO cookies VALUES(${at + i},'${host}','','sid','one',x'','/',${at + 864e11},1,1,${at},1,1,1,-1,2,443,${at},0,0)`)
  db.close()
  db = new DatabaseSync(join(dir, 'Default/History'))
  db.exec(`CREATE TABLE urls(id INTEGER PRIMARY KEY, url TEXT, visit_count INTEGER, hidden INTEGER); INSERT INTO urls(url,visit_count,hidden) VALUES('https://www.shop.example/cart',7,0),('https://claude.ai/new',9,0)`)
  db.close()
}
const connected = p => until('connected', () => p.run(`import('./panel/state.js').then(m => m.S.live.tasks)`))
const asks = d => d.call('ask.list')
const answer = async (d, q, choice) => d.call('ask.answer', { id: q.id, hash: (await d.call('ask.get', { id: q.id })).hash, choice })

/** A card takes a key once he can have read it. Another window that came in front starts that anew. */
const awake = async p => {
  await p.cdp('Page.bringToFront')
  await until('the card is awake', () => p.run(`document.hasFocus() && document.querySelector('.card .btn')?.getAttribute('aria-disabled') === 'false'`))
}

test('a page hears of changes also when it asked for them while the panel was connecting', async (d, c) => {
  const p = await c.open('task.html', [360, 800])
  await connected(p)
  await d.call('history.forget', { query: 'nothing' }) // so that the panel has something to do between the first answer and being on
  await p.run(`import('./link.js').then(m => {
    window.heard = []
    m.onChange(x => x.scope === 'memory' && heard.push(x.kind))
    m.onForgot(() => void m.watch('memory'))
    m.disconnect()
    m.onState(({ on }) => on && (window.anew = true))
    m.connect()
  })`)
  await until('it is connected anew', () => p.run('window.anew'))
  await d.call('memory.put', { body: 'Shoe size is 43' })
  await until('it is heard', () => p.run('heard.length > 0'))
})

// ---- sign-ins
test('SAFE-15 one lost sign-in is one question, whoever comes later joins it, and after it all go on', async (d, c) => {
  const s = await shop()
  seed(d, 'shop', s.url)
  await d.call('login.protect')
  await d.call('engine.check')
  await d.call('engine.enable', { id: 'claude' })
  s.good = 'second' // the site has ended it
  const p = await c.open('task.html', [380, 800])
  await connected(p)
  const work = name => d.call('task.new', { engine: 'claude', title: name, text: `read ${s.url}/orders as shop` })
  const tasks = [await work('Check the order'), await work('Write the invoice')]
  // Each says once whether it may use the account at all. That is another question, and stays.
  const allow = n => until(`${n} may use it`, async () => {
    for (const q of await asks(d)) if (/^Use this/.test(q.title)) await answer(d, q, 'yes'), n--
    return n <= 0
  })
  await allow(2)
  const lost = () => asks(d).then(all => all.filter(q => /again/.test(q.title)))
  await until('one question with both', async () => (await lost()).length === 1 && (await lost())[0].facts.length === 3)
  tasks.push(await work('Return the shoes'))
  await allow(1)
  await until('the third joined', async () => (await lost()).length === 1 && (await lost())[0].facts.length === 4)
  assert.equal((await asks(d)).length, 1)
  // He sees it once, with the names, and answers with one key each.
  await until('one waiting', async () => (await p.text('#waiting')) === '1 waiting')
  await has(p, 'Waits until you have signed in to shop again', '#list')
  await p.key('Alt+a')
  await has(p, 'Sign in to shop again?')
  await has(p, 'A saved sign-in', '.card .from')
  for (const name of ['Check the order', 'Write the invoice', 'Return the shoes']) await has(p, name)
  await sound(p)
  if (shots) await p.shot(join(shots, 'lost-360.png'))
  await awake(p)
  await p.key('y')
  await until('the window is at the site', () => s.entered === 1)
  await has(p, 'Signed in to shop?')
  await awake(p)
  await p.key('y')
  const at = Date.now()
  for (const t of tasks) {
    const got = await until(`${t.title} is done`, async () => {
      const got = await d.call('task.get', { id: t.id })
      if (got.task.state === 'done') return got
      throw new Error(JSON.stringify([got.task.state, got.task.line, await asks(d), s.asked]))
    }, 30_000)
    assert.match(got.messages.at(-1).text, /Order 7 is on its way/)
  }
  measured('SAFE-15 three tasks after the last key, until all have their answer, ms', Date.now() - at)
  assert.equal(s.entered, 1)
}, { bins })
test('SAFE-15 not now is not asked again by itself, and a task that stops waits no longer', async (d, c) => {
  const s = await shop()
  seed(d, 'shop', s.url)
  await d.call('login.protect')
  await d.call('engine.check')
  await d.call('engine.enable', { id: 'claude' })
  s.good = 'second'
  const work = async name => {
    const t = await d.call('task.new', { engine: 'claude', title: name, text: `read ${s.url}/orders as shop` })
    const q = await until('may it', async () => (await asks(d)).find(q => /^Use this/.test(q.title)))
    await answer(d, q, 'yes')
    return t
  }
  const over = t => until(`${t.title} is over`, async () => {
    const { task } = await d.call('task.get', { id: t.id })
    return task.state === 'failed' && /^You did not sign in to shop again/.test(task.line)
  }, 20_000)
  const lost = () => until('it asks', async () => (await asks(d)).find(q => /again/.test(q.title)))
  const [a, b] = [await work('First'), await work('Second')]
  await until('both wait', async () => (await lost()).facts.length === 3)
  await d.call('task.stop', { id: a.id })
  await until('one waits', async () => (await lost()).facts.length === 2)
  await d.call('task.stop', { id: b.id })
  await until('nobody waits', async () => !(await asks(d)).length)
  const e = await work('Third')
  await answer(d, await lost(), 'no')
  await over(e)
  await over(await work('Fourth'))
  assert.deepEqual(await asks(d), [])
}, { bins })

test('SAFE-05 SAFE-08 SAFE-19 the first account: typed once, kept encrypted, locked and unlocked, by keyboard alone', async (d, c) => {
  const s = await shop()
  const p = await c.open('task.html?screen=setup&of=signins', [360, 800])
  await has(p, 'Not protected yet', '[data-row=signins] summary')
  await p.run(`document.querySelector('[aria-label^="Site, such"]').focus()`)
  await p.type(s.url + '/enter')
  await p.key('Tab')
  await p.type('Buyer')
  await p.key('Enter')
  await until('the window is at the site', () => s.entered === 1)
  await has(p, 'Save this sign-in as local?')
  await awake(p)
  await p.key('y')
  await until('it is saved', async () => (await d.call('login.list'))[0]?.account === 'Buyer')
  await p.close()
  const q = await c.open('task.html?screen=setup&of=signins', [360, 800])
  await has(q, 'local, Buyer')
  await has(q, 'Encrypted by your keyring, and locked with your screen.')
  await sound(q)
  await push(q, 'Lock now')
  await has(q, 'Locked. No agent can use them')
  await push(q, 'Unlock')
  await has(q, 'Encrypted by your keyring')
  // One from before is encrypted with one press.
  await push(q, 'Forget')
  await push(q, 'Forget local')
  await has(q, 'None yet', '[data-row=signins] summary')
  assert.deepEqual(await d.call('login.list'), [])
  assert.equal(await q.run(`document.activeElement !== document.body`), true, 'the keyboard is somewhere')
}, { bins })
test('a saved password is a sign-in too, even without cookies', async (d, c) => {
  await d.call('login.protect')
  await d.call('password.add', { site: 'shop.example', user: 'Alice', password: 'stand-in-word' })
  const p = await c.open('task.html?screen=setup&of=signins', [360, 800])
  await has(p, '1 account', '[data-row=signins] summary')
  await has(p, 'Alice')
  await has(p, 'shop.example')
  await lacks(p, 'stand-in-word')
  await push(p, 'Lock now')
  await has(p, 'Locked. No agent can use them')
  await lacks(p, 'Alice')
  await push(p, 'Unlock')
  await has(p, 'Alice')
  await push(p, 'Forget')
  await push(p, 'Forget shop.example')
  await has(p, 'None yet', '[data-row=signins] summary')
  assert.deepEqual(await d.call('password.list'), [])
}, { bins })
test('accounts from his Chrome: he picks the sites, and agents have them without a window', async (d, c) => {
  hisChrome(d.home)
  const p = await c.open('task.html?screen=setup&of=signins', [360, 800])
  await push(p, 'Use browser accounts')
  await has(p, 'Your AI plans are left out.')
  await has(p, 'shop.example')
  await lacks(p, 'ads.example')
  await has(p, 'Choose the sites first')
  await p.run(`document.querySelector('.bring input[type=checkbox]').click()`)
  await has(p, 'Let agents use 1 account')
  await sound(p)
  if (shots) await p.shot(join(shots, 'bring-360.png'))
  await push(p, 'Let agents use 1 account')
  await until('it is saved', async () => (await d.call('login.list'))[0]?.name === 'shop')
  await has(p, 'Agents have it. Choose it to renew it.')
  await has(p, 'Encrypted by your keyring')
}, { bins })
test('SAFE-19 files from before are encrypted with one press', async (d, c) => {
  const s = await shop()
  seed(d, 'shop', s.url)
  const p = await c.open('task.html?screen=setup&of=signins', [360, 800])
  await has(p, 'Not encrypted: 1 file that any program of yours can read.')
  await push(p, 'Encrypt them')
  await has(p, 'Encrypted by your keyring')
  assert.equal((await d.call('login.status')).logins.plain, 0)
}, { bins })
test('SAFE-12 forgetting a sign-in stops the task that uses it and takes back its next five', async (d, c) => {
  const s = await shop()
  seed(d, 'shop', s.url)
  await d.call('login.protect')
  await d.call('engine.check')
  await d.call('engine.enable', { id: 'claude' })
  const t = await d.call('task.new', { engine: 'claude', title: 'Write to Ana', text: `Send Hi Ana to ana@example.com\nread ${s.url}/note as shop\npress Send\nwait 50` })
  await answer(d, await until('may it', async () => (await asks(d)).find(q => /^Use this/.test(q.title))), 'yes')
  const q = await until('it asks to send', async () => (await asks(d)).find(q => q.kind === 'act' && q.grant), 20_000)
  assert.deepEqual(q.marks, [], 'the cookie of an account he let it use is no surprise')
  await d.call('ask.answer', { id: q.id, hash: q.hash, choice: 'yes', grant: 5 })
  await until('it was sent', async () => s.asked.includes('/send'))
  await until('five more', async () => (await d.call('grant.list', { task: t.id })).some(g => g.remaining === 5 && !g.revoked))
  const p = await c.open('task.html?screen=setup&of=signins', [360, 900])
  await has(p, 'Used by Write to Ana.')
  await push(p, 'Forget')
  await has(p, 'This stops Write to Ana.')
  assert.equal((await d.call('task.get', { id: t.id })).task.state, 'working', 'nothing happens before the second press')
  await push(p, 'Forget shop')
  await until('it stopped', async () => (await d.call('task.get', { id: t.id })).task.state === 'stopped')
  assert((await d.call('grant.list', { task: t.id })).every(g => g.revoked), 'nothing goes out without asking any more')
  await has(p, 'None yet', '[data-row=signins] summary')
}, { bins })
test('ARC-14 the job of a task names the task', async (d, c) => {
  const s = await shop()
  await d.call('engine.check')
  await d.call('engine.enable', { id: 'claude' })
  const t = await d.call('task.new', { engine: 'claude', title: 'Look at the note', text: `Send Hi Ana to ana@example.com\nread ${s.url}/note\npress Send` })
  // It waits for his answer, and the number of the job stands in the question.
  const { job } = await until('it asks to send', async () => (await asks(d)).find(q => q.job), 20_000)
  assert.equal((await d.call('look.job', { id: job })).thread, `task-${t.id}`)
  const p = await c.open(`task.html?screen=where&of=${job}`, [360, 800])
  await has(p, 'Look at the note')
  await d.call('task.stop', { id: t.id })
}, { bins })

test('SAFE-08 locked sign-ins say so wherever he is, and open with one press', async (d, c) => {
  seed(d, 'shop', (await shop()).url)
  await d.call('login.protect')
  const p = await c.open('task.html', [360, 800])
  await connected(p)
  assert.equal(await p.text('#off'), null)
  await d.call('login.lock')
  await has(p, 'Your sign-ins are locked', '#off')
  await p.click('#off button')
  await until('it is gone', async () => (await p.text('#off')) === null)
  assert.equal((await d.call('login.status')).locked, false)
}, { bins })

// ---- the phone
const TAILSCALE = `#!/bin/sh
case "$1 $2" in
"status --json") test -f "$HOME/net" || { echo '{"Self":{"DNSName":""}}'; exit 1; }; echo '{"Self":{"DNSName":"desk.example.ts.net."}}' ;;
"serve status") cat "$HOME/served" 2>/dev/null || echo '{}' ;;
esac`
test('ASK-22 the phone: what is missing, the code and the picture, paired, and off again', async (d, c) => {
  const p = await c.open('task.html?screen=setup&of=phone', [360, 900])
  await has(p, 'Tailscale is here and not connected.')
  writeFileSync(join(d.home, 'net'), '')
  await p.run(`dispatchEvent(new Event('focus'))`)
  await has(p, 'First, once: let your phone reach this computer.')
  await push(p, 'Pair a phone')
  const code = await until('the code', async () => (await p.text('.code-to-type'))?.replace(' ', ''))
  assert.match(code, /^\d{8}$/)
  assert.equal(await p.run(`document.querySelector('canvas').getAttribute('aria-label')`), 'QR code for https://desk.example.ts.net:8443/')
  await sound(p)
  if (shots) await p.shot(join(shots, 'phone-code.png'))
  // The phone, as Tailscale hands it over: tests/reach.rs has the whole of it.
  const reply = await new Promise((done, fail) => {
    const body = JSON.stringify({ code })
    const q = request({ socketPath: join(d.home, 'bloodline.reach'), path: '/pair', method: 'POST', headers: { Host: 'localhost', 'Content-Type': 'application/json', Origin: 'https://desk.example.ts.net:8443', 'X-Phone': 'pair', 'X-Forwarded-Host': 'desk.example.ts.net:8443', 'X-Forwarded-Proto': 'https', 'Tailscale-User-Login': 'owner', 'X-Forwarded-For': '100.64.1.2', 'Content-Length': body.length } }, r => {
      let text = ''
      r.on('data', x => (text += x)).on('end', () => done(`${r.statusCode} ${text}`))
    }).on('error', fail)
    q.end(body)
  })
  assert.match(reply, /^200 /, reply)
  await has(p, 'One phone, ')
  await has(p, 'It doesn’t ring yet')
  await push(p, 'Turn off')
  await has(p, 'Not paired', '[data-row=phone] summary')
  assert.equal((await d.call('reach.phone')).until, 0)
}, { bins: { tailscale: TAILSCALE } })
test('ASK-22 back at a screen that was locked with a question open, the phone is offered once', async (d, c) => {
  const p = await c.open('task.html', [360, 800])
  await connected(p)
  await d.call('ask.question', { title: 'Which blue?', words: '', choices: [{ key: 'a', label: 'Light' }, { key: 'b', label: 'Dark' }] })
  await until('one waiting', async () => (await p.text('#waiting')) === '1 waiting')
  const leave = async () => {
    await d.call('desk.locked', { locked: true })
    await d.call('desk.look')
    await sleep(300)
    await d.call('desk.locked', { locked: false })
  }
  await leave()
  await has(p, 'A question waited while the screen was locked.', '#tip')
  await p.click('#tip button')
  await has(p, 'Tailscale isn’t on this computer.')
  await push(p, 'Copy the command')
  await leave()
  await sleep(600)
  assert(!((await p.text('#tip')) || '').includes('waited'), 'once is enough')
})

// ---- apps
/** Codex with connected apps, as tests/apps.rs has it: it answers as the real one is documented to, and is not the real one. */
const rust = readFileSync(join(import.meta.dirname, 'apps.rs'), 'utf8')
const CODEX = `#!/usr/bin/python3\n${rust.match(/const CODEX: &str = r#"([^]*?)"#;/)[1]}`
const withCodex = async d => {
  writeFileSync(join(d.home, 'server'), rust.match(/const MCP: &str = r#"([^]*?)"#;/)[1])
  await d.call('engine.check')
  await d.call('engine.enable', { id: 'codex' })
}
const calls = d => { try { return readFileSync(join(d.home, 'calls'), 'utf8').trim().split('\n').map(l => JSON.parse(l)) } catch { return [] } }
const search = JSON.stringify({ service: 'gmail', tool: 'gmail.search_emails', arguments: { query: 'invoice' } })
test('KIT-03 KIT-20 @gmail in a task without access gives it, there and by keyboard alone, and it is taken back', async (d, c) => {
  await withCodex(d)
  const p = await c.open('task.html', [360, 760])
  await connected(p)
  await until('the plan', async () => (await p.text('#model')) === 'Codex')
  // A new task has it from its first word.
  const pick = async words => {
    await p.type('@gmail')
    await until('the row', async () => (await p.text('.pop'))?.includes(words))
    for (let i = 0; i < 12 && !(await p.run(`document.querySelector('.pop [aria-selected=true]').textContent`)).includes(words); i++) await p.key('ArrowDown')
    await p.key('Enter')
    await until('the choice', async () => (await p.text('.pop'))?.includes('May read, asks to change'))
  }
  await pick('Let the new task use Gmail')
  if (shots) await p.shot(join(shots, 'apps-choice.png'))
  await p.key('ArrowUp')
  await p.key('ArrowUp')
  await p.key('Enter')
  await has(p, 'Gmail: may read', '#chips')
  await p.insert(search)
  await p.key('Enter')
  await until('it looked', () => calls(d).some(x => x.name === 'gmail.search_emails'))
  assert.deepEqual((await d.call('app.access')).map(a => [a.service, a.mode]), [['gmail', 'read']])
  const [t] = await d.call('task.list')
  assert(t.title.startsWith('{"service"'))
  // In the task that is there now: the same, with a tick at what holds.
  await until('it is done', async () => (await d.call('task.get', { id: t.id })).task.state === 'done')
  await pick('Let this task use Gmail')
  assert.match(await p.run(`document.querySelector('.pop [aria-selected=true]').textContent`), /^✓May readLooks/)
  await p.key('ArrowDown')
  await p.key('Enter')
  await has(p, 'This task may read Gmail, from your next message on.', '#tip')
  assert.equal((await d.call('app.access'))[0].mode, 'ask')
  // It stands among what may happen without asking, and goes with one press.
  const q = await c.open('task.html?screen=safety', [360, 760])
  await has(q, 'Read Gmail, and propose changes that you review')
  await sound(q)
  await push(q, 'Take back')
  await lacks(q, 'Read Gmail')
  assert.deepEqual(await d.call('app.access'), [])
}, { bins: { codex: CODEX } })
test('KIT-03 what a project allows its tasks have, until one of them says no', async (d, c) => {
  await withCodex(d)
  const { id } = await d.call('project.put', { name: 'Shop' })
  const p = await c.open(`task.html?screen=project&of=${id}`, [360, 900])
  await lacks(p, 'Looking')
  await push(p, 'Mail, chats and calendar')
  await until('the apps', () => p.run(`!!document.querySelector('[data-app=gmail] select')`))
  if (shots) await p.shot(join(shots, 'apps-project.png'))
  await sound(p)
  await p.run(`document.querySelector('[data-app=gmail] select').focus()`)
  await p.type('May read')
  await until('it is kept', async () => (await d.call('app.access'))[0]?.mode === 'read')
  const a = await d.call('task.new', { engine: 'codex', project: id, text: search })
  await until('it looked', () => calls(d).length === 1)
  const b = await d.call('task.new', { engine: 'codex', project: id })
  await d.call('app.allow', { task: b.id, service: 'gmail', mode: 'none' })
  await d.call('task.send', { id: b.id, text: search })
  await until('it is over', async () => /^(done|failed|stuck)$/.test((await d.call('task.get', { id: b.id })).task.state))
  assert.equal(calls(d).length, 1, 'that one got nothing')
}, { bins: { codex: CODEX } })

test('GATE project access can be refused before the first turn', async (d, c) => {
  await withCodex(d)
  const { id } = await d.call('project.put', { name: 'Shop' })
  const { binding } = (await d.call('app.list'))[0]
  await d.call('app.allow', { project: id, service: 'gmail', mode: 'read', binding })
  const p = await c.open('task.html?project=' + id, [380, 800])
  await connected(p)
  await until('the plan', async () => (await p.text('#model')) === 'Codex')
  await p.type('@gmail')
  for (const label of ['Let the new task use Gmail', 'No access']) {
    await has(p, label, '.pop')
    for (let i = 0; i < 12 && !(await p.text('.pop [aria-selected=true]')).includes(label); i++) await p.key('ArrowDown')
    assert((await p.text('.pop [aria-selected=true]')).includes(label))
    await p.key('Enter')
  }
  await p.insert(search)
  await p.key('Enter')
  const task = await until('the first turn ended', async () => (await d.call('task.list')).find(t => /^(done|failed|stuck)$/.test(t.state)))
  assert.equal(task.project, id)
  assert.equal(calls(d).length, 0)
  assert.equal((await d.call('app.list', { task: task.id }))[0].mode, 'none')
}, { bins: { codex: CODEX } })

// ---- memory
test('MEM-13 what an agent in a terminal may read, and what it asked for', async (d, c) => {
  await d.call('memory.put', { body: 'Shoe size is 43' })
  mkdirSync(join(d.home, 'notes'))
  writeFileSync(join(d.home, 'notes/shoes.md'), '# Shoes\nThe blue shoes are at the cobbler.')
  const p = await c.open('task.html?screen=memory', [360, 900])
  // Notes, by keyboard alone (MEM-09).
  await until('the page', () => sum(p))
  await p.run(`document.querySelector('[aria-label="A folder with notes"]').focus()`)
  await p.type('~/notes')
  await p.key('Enter')
  await has(p, '1 note, looked at')
  await d.call('thread.hook', { vendor: 'claude', event: { hook_event_name: 'SessionStart', session_id: 'one', cwd: d.home } })
  const ask = () => d.run('memory', 'search', 'shoes', '--thread', 'one')
  assert(!ask().includes('cobbler'), 'notes are not for agents until he says so')
  await push(p, 'What other agents may readFacts')
  await until('it was heard', async () => { await p.run(`import('./panel/state.js').then(m => m.touch())`); return (await d.call('memory.audit')).length > 0 })
  await p.run(`document.querySelector('[data-agent=claude] .may label:nth-child(2) input').focus()`)
  await p.key(' ')
  await until('it may', async () => (await d.call('memory.scope.list')).rules[0]?.notes === true)
  assert(ask().includes('cobbler'))
  await has(p, 'Differs from every other agent.')
  await sound(p)
  if (shots) {
    await p.run(`document.querySelectorAll('.setup details').forEach(x => (x.open = true))`)
    await p.size(360, 2000)
    await p.shot(join(shots, 'memory-more.png'))
  }
  await push(p, 'Same as the others')
  await until('as before', async () => !(await d.call('memory.scope.list')).rules.length)
  assert(!ask().includes('cobbler'))
  const q = await c.open('task.html?screen=memory', [360, 900])
  await until('the page', () => sum(q))
  await q.run(`document.querySelectorAll('.setup details').forEach(x => (x.open = true))`)
  await until('three questions', () => q.run(`document.querySelectorAll('.asked .it').length === 3`))
  await has(q, 'Claude Code, just now')
  await push(q, 'Build the index anew')
  await has(q, 'can be found again', '#tip')
})
test('MEM-21 the same memory on another computer, a fact changed on both, and off again', async (d, c) => {
  mkdirSync(join(d.home, 'shared'))
  const there = new Daemon(join(d.home, 'other'))
  mkdirSync(there.home)
  await there.start()
  try {
    await d.call('memory.put', { id: 'size', body: 'Shoe size is 43' })
    const p = await c.open('task.html?screen=memory', [360, 900])
    await until('the page', () => sum(p))
    await push(p, 'The same memory on another computerOff')
    await p.run(`document.querySelector('[aria-label="Folder that is on both computers"]').focus()`)
    await p.type('~/shared')
    await p.key('Enter')
    await has(p, 'Compared just now')
    // The other one was asleep, and has it as soon as it starts.
    await there.call('memory.sync.set', { path: join(d.home, 'shared') })
    there.stop()
    await there.start()
    await until('it came over', async () => (await there.call('memory.list')).some(f => f.body === 'Shoe size is 43'))
    await d.call('memory.put', { id: 'size', body: 'Shoe size is 44' })
    await there.call('memory.put', { id: 'size', body: 'Shoe size is 42' })
    await there.call('memory.sync')
    await has(p, 'Shoe size is 44')
    await push(p, 'Compare now')
    await has(p, 'A fact was changed on both')
    await has(p, 'Shoe size is 42')
    await sound(p)
    await push(p, 'Stop')
    await has(p, 'Off', '.setup')
    assert.equal((await d.call('memory.sync.status')).enabled, false)
  } finally {
    there.stop()
  }
})

// ---- his open tabs
test('MEM-15 a tab is found by a word in it, and its group, and Enter goes there; nothing of it leaves Chrome', async (d, c) => {
  const server = createServer((q, r) => r.setHeader('Content-Type', 'text/html').end(`<title>Page ${q.url}</title><p>${'some words '.repeat(3000)}<p>The ${q.url === '/7' ? 'wombat' : 'fox'} sleeps in the ${q.url === '/7' ? 'garden' : 'shed'}`))
  await new Promise(done => server.listen(0, '127.0.0.1', done))
  server.unref()
  const at = `http://127.0.0.1:${server.address().port}`
  const p = await c.open('task.html', [380, 800])
  await connected(p)
  await p.run(`(async () => { const ids = []; for (let i = 0; i < 40; i++) ids.push((await chrome.tabs.create({ url: '${at}/' + i, active: false })).id); const g = await chrome.tabs.group({ tabIds: ids.slice(20, 22) }); await chrome.tabGroups.update(g, { title: 'Holiday' }) })()`)
  await until('all are there', () => p.run(`chrome.tabs.query({ url: 'http://127.0.0.1/*', status: 'complete' }).then(t => t.length === 40)`), 30_000)
  const begun = Date.now()
  await p.key('Ctrl+k')
  await until('Find', () => p.run(`!!document.querySelector('dialog[open] input')`))
  await p.type('wombat gard')
  await until('the tab', async () => (await p.text('#f0'))?.includes('The wombat sleeps in the garden'))
  measured('MEM-15 from the key, with eleven letters typed, until a word in one of 40 tabs is found, ms', Date.now() - begun)
  if (shots) await p.shot(join(shots, 'find-text.png'))
  await p.key('Enter')
  await until('he is there', async () => (await c.worker.run(`chrome.tabs.query({ active: true }).then(t => t.map(x => x.url).join())`)).includes(at + '/7'))
  assert.equal((await d.call('memory.doctor')).live_tabs, 0)
  assert(!existsSync(join(d.home, 'workspace.db-wal')) || !readFileSync(join(d.home, 'workspace.db-wal')).includes('wombat'))
  await p.cdp('Page.bringToFront')
  await p.key('Ctrl+k')
  await until('Find', () => p.run(`!!document.querySelector('dialog[open] input')`))
  await p.type('holiday')
  await until('both of the group', () => p.run(`[...document.querySelectorAll('.found .row')].filter(r => /Page \\/2[01]/.test(r.textContent)).length === 2`))
}, { limit: 90_000 })
test('MEM-15 a tab that sleeps is found by what was kept when he read it', async (d, c) => {
  const url = 'https://ferry.example/lisbon'
  await d.call('history.put', { url, title: 'Timetable', text: 'The night boat leaves at eleven from Alfama. '.repeat(9) })
  const p = await c.open('task.html', [380, 800])
  await connected(p)
  await p.run(`(async () => { const t = await chrome.tabs.create({ url: '${url}', active: false }); for (let n = 0; n < 100 && (await chrome.tabs.get(t.id)).url !== '${url}'; n++) await new Promise(r => setTimeout(r, 50)); await chrome.tabs.discard(t.id).catch(() => {}) })()`)
  await p.key('Ctrl+k')
  await until('Find', () => p.run(`!!document.querySelector('dialog[open] input')`))
  await p.type('alfama')
  await until('the tab itself', () => p.run(`[...document.querySelectorAll('.found .row')].some(r => r.textContent.includes('ferry.example') && !r.textContent.includes('before,'))`))
})

// ---- forgetting
test('MEM-03 what he had forgotten is in no file of his Chrome any more, and what only he has stays', async (d, c) => {
  const where = word => {
    try {
      return execFileSync('grep', ['-rlaE', `${word}|${[...word].join('.')}`, join(d.home, 'chrome')], { encoding: 'utf8' }).trim().split('\n').map(f => f.replace(join(d.home, 'chrome/'), ''))
    } catch {
      return [] // none
    }
  }
  const t = await d.call('task.new', { title: 'A zebrafish aquarium' })
  const p = await c.open(`task.html?id=${t.id}`, [380, 800])
  await connected(p)
  await until('its name', async () => (await p.text('#title')) === 'A zebrafish aquarium')
  await p.click('#box')
  await p.insert('Where does the zebrafish live')
  await until('it is written', () => where('zebrafish').some(f => f.includes('Extension Settings')))
  await d.call('draft.put', { place: 'new:x', text: 'zebrafish food' })
  await sleep(1500) // Chrome writes its own files when it likes: titles into its history
  assert.deepEqual((await d.call('draft.get', { place: t.id })).text, 'Where does the zebrafish live')
  // What the daemon doesn't have yet is his alone, and stays.
  await p.run(`chrome.storage.local.set({ 'draft:t-mine': { by: 'another page', is: { text: 'Only here: wombat', data: {}, own: true, at: Date.now() } } })`)
  await p.run(`document.activeElement.blur()`)
  await d.call('history.forget', { query: 'zebrafish' })
  await until('the page has let go', async () => !(await p.text('body')).includes('zebrafish'))
  const left = () => where('zebrafish').filter(f => !f.includes('/Sessions/'))
  await until('no file has it', () => !left().length, 12_000)
  await until('his own draft is there', () => where('wombat').length > 0)
  measured('MEM-03 files of Chrome that still have the word, without its list of open tabs', left().length)
  await c.close()
  assert.deepEqual(left(), [])
  measured('MEM-03 the same in the list of open tabs, which Chrome writes itself', where('zebrafish').length)
})

// ---- what is set up, and quiet
const TERMINAL = `#!/bin/sh
echo "$@" >> "$HOME/terminal"`
test('SAFE-16 set up: each part with how it stands, what is missing first, and one press to mend it', async (d, c) => {
  const p = await c.open('task.html?screen=setup&of=computer', [360, 900])
  await has(p, 'This panel')
  const shown = await p.run(`[...document.querySelectorAll('[data-check]')].map(e => e.querySelector('.from').lastChild.textContent)`)
  assert(shown.length >= 6 && shown.lastIndexOf('Not set up') < shown.indexOf('Works'), shown.join())
  assert(!/bloodline ws/.test(await p.text('[data-row=computer]')), 'no operations to type')
  await sound(p)
  await push(p, 'Mend it, with your password', '[data-check=panel]')
  await until('a terminal', () => existsSync(join(d.home, 'terminal')))
  assert.match(readFileSync(join(d.home, 'terminal'), 'utf8'), /bloodline setup\n/)
  // Every row opens and closes by keys alone.
  await p.run(`document.querySelector('[data-row=plans] summary').focus()`)
  await p.key('Enter')
  await until('it is open', () => p.run(`document.querySelector('[data-row=plans]').open`))
}, { bins: { 'xdg-terminal-exec': TERMINAL } })
test('SAFE-17 what he keeps saying no to is one line, and can be kept from him without allowing anything', async (d, c) => {
  await d.call('thread.hook', { vendor: 'claude', event: { hook_event_name: 'UserPromptSubmit', session_id: 'one', cwd: d.home, prompt: 'Post it' } })
  for (const id of ['a', 'b', 'c']) d.sql(`INSERT INTO ask(id,source,made,hash,body,state,choice,closed) VALUES(?,'thread:one',?,'x','{"kind":"act","title":"Post it?"}','answered','no',?)`, id, now(), now())
  const p = await c.open('task.html?screen=safety', [360, 900])
  await has(p, 'You said no 3 times.')
  await push(p, 'Stop asking me')
  await has(p, 'Not asked now: each is a no.')
  assert.equal((await d.call('login.refusals'))[0].muted, true)
  await sound(p)
  await push(p, 'Ask me again')
  await until('as before', async () => (await d.call('login.refusals'))[0].muted === false)
})

await run()
