// The third day of real use, what he sees and presses: a real Chrome against the small daemon. `node tests/panel-front.mjs [part of a name]…`
import assert from 'node:assert/strict'
import { mkdtempSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { Chrome, press, sleep, until } from './panel.chrome.mjs'
import { Fake } from './panel.fake.mjs'

const tests = []
const test = (name, f) => tests.push({ name, f })
const now = () => Date.now() / 1000
const heard = (d, op) => d.calls.filter(c => c.op === op).map(c => c.arg)
const YES = [{ key: 'yes', label: 'Yes' }, { key: 'no', label: 'No' }]
const FILED = [['Method', 'POST'], ['Address', 'https://claims.example/file'], ['Request.total', '276.00'], ['Request.invoice', 'hotel.pdf'], ['Button', 'File expense'], ['Page', 'https://claims.example/']]

// ---- what became of his yes
test('FRONT-1 what he reads after a yes is true for every kind of question, and for every end a request can have', async (d, c) => {
  const p = await c.open('task.html', [380, 740])
  // What he was asked, what the daemon knows of it at the end, what he has to read, and what would be untrue.
  const table = [
    ['a file for the page', { kind: 'act', job: 'j1', title: 'Let the page read this file now?', facts: [['Page', 'https://claims.example'], ['Destination', 'https://claims.example/file'], ['File', 'hotel.pdf'], ['Bytes', '812']], choices: YES }, null, null, /sent|went out/i],
    ['a link that does something', { kind: 'act', job: 'j1', title: 'Unsubscribe?', facts: [['Page', 'https://a.example'], ['Address', 'https://a.example/off']], choices: YES }, null, null, /sent|went out/i],
    ['a sign-in', { kind: 'sign-in', job: 'j1', title: 'Sign in for this task?', choices: YES }, null, null, /sent|went out/i],
    ['taking a page over', { kind: 'takeover', job: 'j1', title: 'Take over this page?', facts: [['Site', 'https://a.example']], choices: YES }, null, null, /sent|went out/i],
    ['a command', { kind: 'act', title: 'Allow Bash once?', facts: [['Folder', '/work'], ['Command', 'npm test']], choices: YES }, null, null, /sent|went out/i],
    ['reading a site', { kind: 'question', title: 'Let this task read pages on this site?', choices: YES }, null, null, /sent|went out/i],
    ['a request the site took', { facts: FILED }, { state: 'sent', status: 200 }, /Sent to https:\/\/claims\.example\/file\s*\d\d:\d\d.*the site took it/, /not sent|nothing/i],
    ['one it answered by going on', { facts: FILED }, { state: 'sent', status: 302 }, /Sent to .*the site took it/s, /302|not sent|nothing/i],
    ['one it refused', { facts: FILED }, { state: 'failed', status: 422 }, /Not accepted: .*the site answered 422/s, /Sent to|may have arrived/],
    ['one that broke it', { facts: FILED }, { state: 'failed', status: 500 }, /The site had an error: .*It may have arrived all the same\. Look on the site/s, /Sent to|Not accepted|nothing/i],
    ['no reply', { facts: FILED }, { state: 'unknown', status: null }, /No answer came back: .*Look on the site whether it is there/s, /Sent to|Nothing went/],
    ['one that never left', { facts: FILED }, { id: 'same', state: 'unsent', status: null }, /Not sent: .*You said yes, but .*Nothing went out\. Ask for it again/s, /Sent to|may have arrived/],
  ]
  for (const [name, ask, end, reads, untrue] of table) {
    const t = d.task({ title: 'My claim', state: 'asking' })
    d.say(t.id, 'user', 'File my hotel bill')
    const a = d.ask({ kind: 'act', job: 'j1', title: 'Send on claims.example?', choices: YES, ...ask, task: t.id })
    const q = await c.open(`task.html?id=${t.id}`, [380, 740])
    await until(name + ': ready to answer', () => q.run(`!!document.querySelector('.card :is(.acts, .choices) button:first-child[aria-disabled=false]')`))
    const key = ask.kind === 'question' ? '1' : 'y'
    await q.key('Escape')
    await q.key(key)
    await until(name + ': his yes', () => heard(d, 'ask.answer').at(-1)?.id === a.id)
    d.task({ id: t.id, state: 'working', line: 'Going on with your answer' })
    await sleep(80)
    if (end) d.receipts.set(end.id ? a.id : 'r' + a.id, { source: 'task:' + t.id, made: now(), request: a.facts, ended: now(), check: null, resolved: null, undo: null, ...end, id: end.id ? a.id : 'r' + a.id, answer: a.id, task: t.id })
    d.say(t.id, 'agent', 'The end.')
    d.task({ id: t.id, state: 'done', line: 'The end.' })
    // Whoever takes a page over goes to it.
    if (ask.kind === 'takeover') await until(name + ': the page', async () => (await q.run('location.search')).includes('screen=wall'))
    else await until(name + ': the end', async () => /Done in/.test(await q.text('#talk')))
    if (reads) await until(name + ': what became of it', async () => reads.test(await q.text('#talk')))
    else await sleep(250)
    const said = (await q.text('#talk')).replace('File my hotel bill', '')
    assert.doesNotMatch(said, untrue, name)
    // The same when he comes back to it, and from another window than the one he answered in.
    const later = await c.open(`task.html?id=${t.id}`, [380, 740])
    await until(name + ': the finished task reopened', async () => /Done in/.test(await later.text('#talk')))
    if (reads) await until(name + ': still', async () => reads.test(await later.text('#talk')))
    assert.doesNotMatch((await later.text('#talk')).replace('File my hotel bill', ''), untrue, name)
    if (name === 'one that never left') await later.shot('/tmp/front/unsent.png')
    await q.close()
    await later.close()
  }
  await p.close()
})

// ---- keys and the cursor
const READ = { kind: 'question', title: 'Let this task read pages on this site?', words: 'It wants to read localhost:8203.', choices: [{ key: 'task', label: 'Allow for this task', danger: true }, { key: 'no', label: 'No' }] }
const focused = p => p.run(`(document.activeElement.className || document.activeElement.tagName) + ' ' + document.activeElement.textContent.slice(0, 40)`)

test('FRONT-3a a red choice says that it wants one more key, and takes the same key again or Enter', async (d, c) => {
  for (const second of ['1', 'Enter']) {
    const t = d.task({ title: 'Tickets', state: 'asking' })
    const a = d.ask({ ...READ, task: t.id })
    const p = await c.open(`task.html?id=${t.id}`, [380, 740])
    await until('the card', () => p.run(`!!document.querySelector('.choice')`))
    await sleep(500)
    await p.key('Escape')
    await p.key('1', { repeat: false })
    await sleep(60)
    assert(!heard(d, 'ask.answer').some(x => x.id === a.id), 'one key is not enough for a red one')
    assert.match(await p.text('.card'), /Enter/, 'and it says so')
    if (second === '1') await p.shot('/tmp/front/red.png')
    await p.key(second)
    await until(`the answer after ${second}`, () => heard(d, 'ask.answer').some(x => x.id === a.id && x.choice === 'task'))
    await p.close()
  }
  // Another key in between takes it back.
  const a = d.ask({ ...READ, source: 'claude:9' })
  const p = await c.open(`task.html?deck=${a.id}`, [380, 740])
  await until('the card', () => p.run(`!!document.querySelector('.choice')`))
  await sleep(500)
  await p.key('1')
  await p.key('ArrowDown')
  await sleep(60)
  assert.doesNotMatch(await p.text('.choice'), /Enter/)
  await p.key('1')
  await sleep(60)
  assert(!heard(d, 'ask.answer').some(x => x.id === a.id))
})
test('FRONT-3b a yes on another machine says so too', async (d, c) => {
  const a = d.ask({ kind: 'act', source: 'far:workbox:1', title: 'Let it read wikipedia.org?', choices: [{ key: 'yes', label: 'Allow on workbox', danger: true }, { key: 'no', label: 'No' }] })
  const p = await c.open(`task.html?deck=${a.id}`, [380, 740])
  await until('the card', () => p.run(`!!document.querySelector('.card .btn')`))
  await sleep(500)
  await p.key('y')
  await until('it says so', async () => /Allow on workbox\s*Enter/.test(await p.text('.card .acts')))
  assert.equal(heard(d, 'ask.answer').length, 0)
  await p.key('y')
  await until('the answer', () => heard(d, 'ask.answer').length === 1)
})
test('FRONT-3c the Questions window, opened by key: what he types is in the only field, at once, for each question', async (d, c) => {
  d.ask({ id: 'q1', title: 'Which link should I check?', free: true, choices: [], source: 'claude:1' })
  d.ask({ id: 'q2', title: 'And how many?', free: true, choices: [], source: 'claude:1' })
  await c.shortcut('deck', 'Alt+A')
  await c.tab('about:blank')
  press('alt+a')
  const p = await c.attach(t => t.url.includes('task.html?deck'))
  await until('the field', () => p.run(`!!document.querySelector('.own')`))
  press('l', 'o', 'c', 'a', 'l', 't')
  await until('all he typed', () => p.run(`document.querySelector('.own')?.value === 'localt'`))
  await sleep(500)
  press('Return')
  await until('the first answer', () => heard(d, 'ask.answer').some(x => x.id === 'q1' && x.text === 'localt'))
  await until('the next', async () => (await p.text('.card h3')) === 'And how many?')
  press('t', 'w', 'o')
  await until('all he typed there', () => p.run(`document.querySelector('.own')?.value === 'two'`))
})
const used = { id: 'claude', name: 'Claude Code', state: 'ready', enabled: true, models: [], login: '' }
test('FRONT-3d at the limit of a plan every way on has its key', async (d, c) => {
  for (const [key, op] of [['g', 'engine.later'], ['o', 'engine.handoff']]) {
    d.engines = [{ ...used, retryAt: now() + 5400 }, { ...used, id: 'codex', name: 'Codex' }]
    const t = d.task({ title: 'Letter', state: 'stuck', engine: 'claude', line: 'Plan limit reached.' })
    d.say(t.id, 'user', 'What is this letter about?')
    const p = await c.open(`task.html?id=${t.id}`, [380, 740])
    await until('the card', () => p.run(`!!document.querySelector('.limit .btn')`))
    await sleep(300)
    await p.key('Escape')
    assert.equal(await p.run('document.body.dataset.view'), 'talk', 'Escape leaves the box, not the task')
    if (key === 'g') await p.shot('/tmp/front/limit.png')
    await p.key('v')
    await until('what it gets', async () => /What is this letter about\?/.test(await p.text('.limit pre') || ''))
    await p.key(key)
    await until(`${key} did it`, () => heard(d, op).some(a => a.id === t.id && !a.cancel && (key === 'g' || a.review)))
    if (key === 'g') {
      await until('it waits', async () => /Goes on by itself/.test(await p.text('.limit')))
      await p.key('x')
      await until('taken back', () => heard(d, op).some(a => a.id === t.id && a.cancel))
    }
    await p.close()
  }
})
/** A card far longer than the panel, in a task with a long talk before it. */
const LONG = { kind: 'act', job: 'j1', title: 'Send on shop.example?', words: 'Answers Priya.', choices: [{ key: 'yes', label: 'Send' }, { key: 'no', label: 'No' }], facts: [['Method', 'POST'], ['Address', 'https://shop.example/api/send'], ['Request.to', 'priya@example.com'], ['Request.text', Array.from({ length: 60 }, (_, i) => `Line ${i} of the letter`).join('\n')], ['Request.extra', Array.from({ length: 40 }, (_, i) => `Extra ${i}`).join('\n')], ['Button', 'Send'], ['Page', 'https://shop.example/inbox']] }
test('FRONT-3e a second long card: V, PageDown, End, Home, Space and the key itself lead through it, from wherever he is', async (d, c) => {
  const t = d.task({ title: 'Two replies', state: 'asking' })
  for (let i = 0; i < 12; i++) d.say(t.id, i % 2 ? 'agent' : 'user', `Paragraph ${i}. `.repeat(30))
  const first = d.ask({ ...READ, choices: [{ key: 'a', label: 'Yes' }, { key: 'b', label: 'No' }], task: t.id })
  const p = await c.open(`task.html?id=${t.id}`, [380, 740])
  await until('the first card', () => p.run(`!!document.querySelector('.choice')`))
  await sleep(500)
  await p.key('Escape')
  await p.key('1')
  await until('it is answered', () => heard(d, 'ask.answer').length === 1)
  const ask = d.ask({ ...LONG, task: t.id })
  await until('the second', () => p.run(`!!document.querySelector('.card .acts .btn')`))
  await sleep(600)
  const at = () => p.run('talk.scrollTop')
  const top = await at()
  await p.key('v')
  await sleep(200)
  assert(Math.abs(await at() - top) < 4, 'opening the rest leaves him where he is')
  await p.key('PageDown')
  await sleep(150)
  assert(await at() > top + 300, 'PageDown goes on')
  await p.key('PageUp')
  await sleep(150)
  assert(Math.abs(await at() - top) < 4, 'PageUp goes back')
  await p.key('End')
  await sleep(150)
  assert(await p.run('talk.scrollHeight - talk.scrollTop - talk.clientHeight < 4'), 'End goes to the end')
  await p.key('y')
  await sleep(150)
  assert.equal(heard(d, 'ask.answer').length, 1, 'he skipped the middle, so it is no yes yet')
  assert.match(await p.text('.card [role=status]'), /haven’t seen/, 'and it says why')
  // The key itself leads to what he hasn't seen, piece by piece, and then it counts. He needn't go back to the first line.
  let n = 1
  for (; n < 12 && heard(d, 'ask.answer').length === 1; n++) (await p.key('y'), await sleep(120))
  assert(heard(d, 'ask.answer').some(x => x.id === ask.id && x.choice === 'yes'), `not after ${n} presses`)
  assert(n > 2, 'the pieces were shown first')
})

// ---- the first page in the morning
const section = p => p.run(`Object.fromEntries([...document.querySelectorAll('#list section')].filter(s => s.checkVisibility()).map(s => [s.querySelector('h2').firstChild?.data || '', [...s.querySelectorAll('.row')].map(r => r.innerText.replace(/\\n+/g, ' | '))]))`)
const watch = more => ({ id: 'w1', name: 'Office chair Lumo', kind: 'page', schedule: 'every 15 minutes', instructions: '', enabled: true, access: 'read', delivery: 'task', trigger: { url: 'https://prices.example/chair', notify_only: true }, budget: {}, next_three: [], next_due: now() + 700, last_run: now() - 60, consecutive_failures: 0, made: 1, changed: 1, ...more })
function routines(d, list, alerts) {
  const real = d.call.bind(d)
  d.call = async (op, arg, link) => {
    const mine = { 'routine.list': list, 'routine.alerts': alerts, 'run.list': [{ id: 'u1', status: 'failed', error: 'It asked you something, and no answer came in time.', started: now() }], 'routine.get': list.find(r => r.id === arg?.id) }[op]
    if (!mine) return real(op, arg, link)
    d.calls.push({ op, arg })
    return mine
  }
}
test('FRONT-5a in the morning: what a watch found is at the top, a failure stands once, and what nobody answered isn’t done', async (d, c) => {
  const night = watch({ id: 'r1', name: 'Tickets', kind: 'time', schedule: 'every day at 8:00', trigger: {}, consecutive_failures: 1, last_run: now() - 3000 })
  const asked = watch({ id: 'r2', name: 'Invoices', kind: 'time', schedule: 'every day at 7:00', trigger: {}, consecutive_failures: 1, last_run: now() - 5000 })
  routines(d, [watch(), night, asked], [
    { id: 'a1', routine: 'w1', kind: 'change', message: 'Office chair Lumo: Price: 349.00 EUR → 289.00 EUR', at: now() - 1200 },
    { id: 'a0', routine: 'w1', kind: 'change', message: 'Office chair Lumo: Price: 420.00 EUR → 349.00 EUR', at: now() - 90_000 },
    { id: 'a2', routine: 'r1', kind: 'failure', message: 'Tickets: Couldn’t read the page.', at: now() - 3000 },
  ])
  d.task({ title: 'Tickets', state: 'failed', line: 'Couldn’t read the page.', source: 'routine:r1' })
  d.task({ title: 'Invoices', state: 'stopped', line: 'It asked you something, and no answer came in time.', source: 'routine:r2' })
  d.task({ title: 'Letter', state: 'done', line: 'It is about the lease.' })
  const p = await c.open('task.html', [380, 740])
  await until('the news', async () => (await section(p)).News)
  await until('why', async () => /no answer came in time/.test(JSON.stringify(await section(p))))
  const got = await section(p)
  assert.deepEqual(Object.keys(got).slice(0, 2), ['News', 'Needs you'])
  assert.equal(got.News.length, 1, 'only the newest of one watch')
  assert.match(got.News[0], /Office chair Lumo \| 20 min \| Price: 349\.00 EUR → 289\.00 EUR/)
  const all = Object.values(got).flat().join('\n')
  for (const name of ['Tickets', 'Invoices']) assert.equal(all.split('\n').filter(r => r.startsWith(name)).length, 1, `${name} stands once: ${all}`)
  assert.deepEqual(got['Needs you'].map(r => r.split(' | ')[0]).sort(), ['Invoices', 'Tickets'])
  assert.deepEqual(got['Done today'].map(r => r.split(' | ')[0]), ['Letter'])
  await p.shot('/tmp/front/morning.png')
  // Once he has looked at it, it is no news. The next one is.
  await p.click('[data-id="news:w1"]')
  await until('its page', () => p.run(`document.body.dataset.view === 'screen'`))
  await p.key('Escape')
  await p.key('Escape')
  await until('the first page', async () => (await section(p))['Needs you'])
  assert(!(await section(p)).News)
  d.changed('routines', 'alert', 'a3', { id: 'a3', routine: 'w1', kind: 'change', message: 'Office chair Lumo: Price: 289.00 EUR → 249.00 EUR', at: now() })
  await until('the next', async () => /249/.test((await section(p)).News?.[0]))
})
test('FRONT-5b each agent in a terminal says which one it is, one without a message has a name, an interrupted one doesn’t work', async (d, c) => {
  const at = { folder: '/home/charles/pricing', changed: now(), since: now(), asks: [], delivery: null }
  d.threads = [
    { ...at, id: 'claude:1111', source: 'claude', title: 'add a gross() function', state: 'working', line: 'Bash npm test' },
    { ...at, id: 'codex:2222', source: 'codex', title: 'look at price.js', state: 'done', line: 'The rate is 19 percent.' },
    { ...at, id: 'claude:9584806d-7efe-4c1f', source: 'claude', title: 'claude:9584806d-7efe-4c1f', state: 'idle', line: 'Ready' },
    { ...at, id: 'codex:3333', source: 'codex', title: 'count to 400', state: 'idle', line: 'You interrupted it' },
    { ...at, id: 't3:7', source: 't3', title: 'Fix the login', state: 'working', line: 'Reading', folder: '/home/charles/shop' },
  ]
  const p = await c.open('task.html', [380, 740])
  await until('the list', async () => (await section(p)).Working)
  const got = await section(p)
  assert.deepEqual(got.Working.map(r => r.replace(/ \| now/, '')).sort(), ['Fix the login | T3 Code, shop: Reading', 'add a gross() function | Claude Code, pricing: Bash npm test'])
  assert.deepEqual(got['Done today'].map(r => r.replace(/ \| now/, '')), ['look at price.js | Codex, pricing: The rate is 19 percent.'])
  assert.deepEqual(got['In a terminal'].map(r => r.replace(/ \| now/, '')).sort(), ['Claude Code in pricing | Ready', 'count to 400 | Codex, pricing: You interrupted it'])
  assert.doesNotMatch(await p.text('#list'), /9584806d/)
  await p.shot('/tmp/front/agents.png')
})
test('FRONT-5c after connecting a plan he hears that it is, and which one his next task uses', async (d, c) => {
  d.engines = [{ ...used, id: 'codex', name: 'Codex', enabled: false }, { ...used, enabled: false }]
  const p = await c.open('task.html', [380, 740])
  await p.click('[data-plan=codex]')
  await until('it is connected', async () => /Codex is connected\. New tasks use it\./.test(await p.text('#tip')))
  await until('below the box', async () => /^Codex/.test(await p.text('#model')))
  const q = await c.open('task.html?screen=setup&of=plans', [380, 740])
  await until('the other', () => q.run(`!!document.querySelector('[data-row=plans] .plan')`))
  await q.press('Connect Claude Code', `[...document.querySelectorAll('[data-row=plans] .plan')].find(b => /Claude Code/.test(b.textContent))`)
  await until('both are named', async () => /Claude Code is connected\. New tasks still use Codex\./.test(await q.text('#tip')))
  assert.match(await q.text('[data-row=plans]'), /Codex\s+Disconnect\s+New tasks use it/)
  await q.shot('/tmp/front/plans.png')
  await q.click('#tip button')
  await until('his choice', async () => /Claude Code\s+Disconnect\s+New tasks use it/.test(await q.text('[data-row=plans]')))
  await q.key('Escape')
  await until('the first page', async () => /^Claude Code/.test(await q.text('#model') || ''))
})

// ---- the Questions page, and the box
test('FRONT-6a a question that comes while another is before him is counted at once, and nothing under his hand moves', async (d, c) => {
  d.ask({ id: 'q1', title: 'Which country?', free: true, source: 'claude:1' })
  const p = await c.open('task.html?deck', [380, 740])
  await until('the first', () => p.run(`!!document.querySelector('.own')`))
  assert.doesNotMatch(await p.text('.card'), /1 of|Later/)
  await p.type('Germ')
  await p.run(`window.same = document.querySelector('.card')`)
  d.ask({ id: 'q2', title: 'Allow Bash once?', source: 'codex:2' })
  await until('the count', async () => /1 of 2/.test(await p.text('.card .from')))
  assert.match(await p.text('.card .foot'), /Later/)
  assert(await p.run(`window.same === document.querySelector('.card') && document.activeElement.value === 'Germ'`))
  await p.type('any')
  await sleep(450)
  await p.key('Enter')
  await until('the next', async () => (await p.text('.card h3')) === 'Allow Bash once?')
  assert.equal(heard(d, 'ask.answer')[0].text, 'Germany')
  assert.doesNotMatch(await p.text('.card'), /1 of|Later/)
  d.withdraw('q2')
  await until('none', async () => /That was the last one/.test(await p.text('#talk')))
  d.ask({ id: 'q3', title: 'And now?', source: 'codex:2' })
  await until('one that comes later', async () => (await p.text('.card h3')) === 'And now?')
})

// MORE
const wanted = process.argv.slice(2)
let failed = 0
for (const { name, f } of tests.filter(t => !wanted.length || wanted.some(w => t.name.includes(w)))) {
  const home = mkdtempSync(join(tmpdir(), 'bl-front-'))
  const d = new Fake(home)
  let c
  const at = Date.now()
  try {
    await d.open()
    c = await Chrome.start({ home })
    const late = sleep(90_000).then(() => Promise.reject(new Error('It took too long.')))
    late.catch(() => {})
    await Promise.race([f(d, c), late])
    console.log(`ok   ${name} (${((Date.now() - at) / 1000).toFixed(1)} s)`)
  } catch (e) {
    failed++
    console.log(`FAIL ${name}\n     ${String(e.stack || e).split('\n').slice(0, 14).join('\n     ')}`)
  } finally {
    await c?.close().catch(() => {})
    await d.close().catch(() => {})
    rmSync(home, { recursive: true, force: true })
  }
}
process.exit(failed ? 1 : 0)
