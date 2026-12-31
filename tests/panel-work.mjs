// The pages for routines, projects and records, in a real Chrome against the real daemon. Only the plan is a stand-in: a script that
// speaks as the signed-in tool does and says what a test needs. `node tests/panel-work.mjs [part of a name]…`
import { execFile, execFileSync } from 'node:child_process'
import { promisify } from 'node:util'
import { chmodSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { createServer } from 'node:http'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import assert from 'node:assert/strict'
import { Chrome, root, until } from './panel.chrome.mjs'

const CLAUDE = `#!/usr/bin/python3
import json,sys,os,time
def emit(**v):print(json.dumps(v),flush=True)
if sys.argv[1]=='auth':
    emit(loggedIn=True,authMethod='claude.ai')
    sys.exit()
def arg(k):return sys.argv[sys.argv.index(k)+1]
s=arg('--resume') if '--resume' in sys.argv else 's'+str(os.getpid())
for line in sys.stdin:
    v=json.loads(line)
    if v['type']=='control_request':
        emit(type='control_response',response=dict(request_id=v['request_id'],subtype='success',response=dict(models=[])))
        continue
    q=v['message']['content']
    q=q if isinstance(q,str) else json.dumps(q)
    emit(type='system',session_id=s)
    emit(type='user',uuid=v['uuid'])
    if 'wait here' in q: time.sleep(30)
    say='Rows' if 'nothing' in q else 'The status page now says: **Degraded**.\\n\\n- Payments are slow'
    if 'JSON array' in q: say=json.dumps([dict(name='Basic, small',price=9.5),dict(name='=Pro',price=29)])
    emit(type='result',subtype='success',session_id=s,result=say,usage=dict(input_tokens=1800,output_tokens=40))
`
/** The real daemon in a home of its own, with a plan that is signed in. */
export class Daemon {
  constructor(home) {
    this.home = home
    this.bin = process.env.BLOODLINE || join(root, 'target/debug/bloodline')
    mkdirSync(join(home, 'bin'))
    mkdirSync(join(home, 'Downloads'))
    writeFileSync(join(home, 'bin/claude'), CLAUDE)
    chmodSync(join(home, 'bin/claude'), 0o700)
    this.call('engine.enable', { id: 'claude' })
  }
  get how() {
    return { env: { HOME: this.home, PATH: `${this.home}/bin:/usr/bin:/bin`, BLOODLINE_HOME: this.home, LANG: 'C.UTF-8' }, encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] }
  }
  run(...args) {
    return execFileSync(this.bin, args, this.how)
  }
  /** The same without holding up the test's own site. */
  async ask(op, arg = {}) {
    return JSON.parse((await promisify(execFile)(this.bin, ['ws', op, JSON.stringify(arg)], this.how)).stdout)
  }
  call(op, arg = {}) {
    return JSON.parse(this.run('ws', op, JSON.stringify(arg)))
  }
  routine(more) {
    return this.call('routine.put', { name: 'Morning mail', instructions: 'Sum up the mail.', schedule: 'every weekday at 8:00', engine: 'claude', plan_ok: true, ...more })
  }
  /** Runs it, and waits for the end. */
  async done(id) {
    const run = await this.ask('routine.run', { id })
    return run.status === 'running' ? until('the run ends', () => [this.call('run.get', { id: run.id })].find(r => r.status !== 'running')) : run
  }
}
/** A page that says what the test puts into `site.text`. */
export async function site(text) {
  const it = { text, status: 200 }
  const server = createServer((ask, to) => to.writeHead(it.status, { 'Content-Type': 'text/html; charset=utf-8' }).end(`<title>Status of the shop</title><body>${it.text}`))
  await new Promise(done => server.listen(0, '127.0.0.1', done))
  server.unref()
  it.url = `http://127.0.0.1:${server.address().port}/status`
  return it
}
const tests = []
const test = (name, f) => tests.push({ name, f })
const marks = []
const measured = (what, value) => marks.push(`${what}: ${value}`)
const shows = (p, text, where = 'body') => until(`“${text}”`, async () => (await p.text(where))?.includes(text))
const press = (p, text, where = '#talk') => p.press(`a button “${text}”`, `[...document.querySelectorAll('${where} button, ${where} a, ${where} summary')].find(b => b.checkVisibility() && b.textContent.trim().startsWith(${JSON.stringify(text)}))`)
const pick = (p, text) => until(`“${text}” to pick`, () => p.run(`(() => { const r = [...document.querySelectorAll('.pop .row')].find(r => r.textContent.includes(${JSON.stringify(text)})); r?.click(); return !!r })()`))
const parts = p => p.run(`Object.fromEntries([...document.querySelectorAll('.work section')].filter(s => s.checkVisibility()).map(s => [s.querySelector('h2')?.firstChild.textContent, [...s.querySelectorAll('.row b')].map(b => b.textContent)]))`)
const hint = (p, field) => p.run(`[...document.querySelectorAll('.field')].find(f => f.checkVisibility() && f.querySelector('.name').textContent === '${field}')?.querySelector('small[role]').textContent`)
const SAY = 'every weekday at 8 look at the status page and tell me if anything changed'

// ---- the list
test('TIME-01 the list says what each does, when it runs next and how it went, and what needs him comes first', async (d, c) => {
  const s = await site('All good')
  d.routine({})
  const broken = d.routine({ name: 'Broken page', kind: 'page', schedule: 'every 1 hour', trigger: { url: s.url }, instructions: 'Tell me.' })
  s.status = 500
  assert.equal((await d.done(broken.id)).status, 'failed')
  const off = d.routine({ name: 'Weekly review', schedule: '0 9,17 * * 1,5' })
  d.call('routine.set', { id: off.id, enabled: false })
  const t = d.call('task.new', { title: 'Release 2.0' })
  s.status = 200
  await d.ask('routine.wait', { task: t.id, url: s.url, text: 'Released', plan_ok: true })
  d.call('routine.propose', { name: 'Watch the news', instructions: 'Read it.', schedule: 'every day at 7:00' })
  const p = await c.open('task.html?panel', [360, 800])
  // On the first page only what failed is there, once, and the proposal as a question.
  await shows(p, 'Page returned HTTP 500', '#list')
  assert.match(await p.text('#list'), /Turn on routine "Watch the news"/)
  await p.click(`#list [data-id="${broken.id}"]`)
  await shows(p, 'Run now')
  await p.key('Escape')
  await until('the list', async () => (await parts(p)).On)
  const got = await parts(p)
  assert.deepEqual(got['Needs you'].sort(), ['Broken page', 'Watch the news'])
  assert.deepEqual(got.On, ['Morning mail'])
  assert.deepEqual(got.Off, ['Weekly review'])
  assert.deepEqual(got['Agents wait for'], [`${new URL(s.url).host} to show “Released”`])
  const text = await p.text('#talk')
  assert.match(text, /Every weekday at 8:00/)
  assert.match(text, /Off\. Every Monday and Friday at 9:00.* and 5:00/)
  assert.match(text, /For Release 2\.0\. Looks every 1 minute/)
  assert.equal(await p.run('document.documentElement.scrollWidth'), 360)
  await press(p, 'End')
  await until('the wait is gone', async () => !(await parts(p))['Agents wait for'])
  await press(p, 'Undo', '#tip')
  await until('and back', async () => (await parts(p))['Agents wait for'])
})

// ---- one of them
test('TIME-06 one routine: run now, what changed, pause, and delete with undo', async (d, c) => {
  const s = await site('<p>Payments: fine</p><p>Search: fine</p>')
  const r = d.routine({ name: 'Status', kind: 'page', schedule: 'every 1 hour', trigger: { url: s.url }, instructions: 'Tell me what changed.' })
  const p = await c.open(`task.html?screen=routines&of=${r.id}`, [360, 800])
  await press(p, 'Run now')
  await shows(p, 'Saved how the page looks now', '#tip')
  await press(p, 'Run now')
  await shows(p, 'hasn’t changed', '#tip')
  s.text = '<p>Payments: slow</p><p>Search: fine</p>'
  await press(p, 'Run now')
  await shows(p, 'The status page now says')
  await p.click('.run[data-run]')
  assert.deepEqual(await p.run(`[...document.querySelectorAll('.diff .out, .diff .in')].map(x => [x.dataset.sign, x.textContent, x.querySelector('b')?.textContent])`), [['−', 'Payments: fine', 'fine'], ['+', 'Payments: slow', 'slow']])
  assert.match(await p.text('.run[data-run]'), /1,840 tokens/)
  await press(p, 'Pause')
  await shows(p, 'Nothing starts until you turn it on')
  await press(p, 'Turn on')
  await until('it is on', () => d.call('routine.get', { id: r.id }).enabled)
  await press(p, 'Delete')
  await shows(p, 'No routines yet')
  await press(p, 'Undo', '#tip')
  await shows(p, 'The status page now says')
  // From the task back to it, without the raw text the agent got.
  // It is still open, as he left it.
  await press(p, 'Open the task')
  await shows(p, 'Payments are slow')
  assert.doesNotMatch(await p.text('#talk'), /untrusted_data/)
  assert.equal(await p.run(`document.querySelectorAll('.work').length`), 0, 'the page he came from is gone')
  await press(p, 'From the routine “Status”')
  await shows(p, 'Run now')
})
test('TIME-01 what was off for a while does not make up for it when it is turned on', async (d, c) => {
  const r = d.routine({ schedule: 'every 2 hours', name: 'Queue' })
  d.call('routine.set', { id: r.id, enabled: false })
  d.call('routine.set', { id: r.id, next_due: Math.floor(Date.now() / 1000) - 3 * 3600 })
  const p = await c.open(`task.html?screen=routines&of=${r.id}`, [360, 800])
  await press(p, 'Turn on')
  const now = await until('it is on', () => [d.call('routine.get', { id: r.id })].find(r => r.enabled))
  assert(now.next_due > Date.now() / 1000 && Math.abs(now.next_due - (r.next_due - 3600)) < 7300, 'in step with before')
  await new Promise(done => setTimeout(done, 6000)) // the daemon looks every five seconds without systemd
  assert.deepEqual(d.call('run.list', { routine: r.id }), [])
})
test('MEM-11 its notes: kept while he writes, saved, compared and brought back, and never over someone else’s', async (d, c) => {
  const r = d.routine({})
  d.call('routine.memory.put', { id: r.id, content: 'Seen: 1\n' })
  const p = await c.open(`task.html?screen=routines&of=${r.id}`, [360, 800])
  const area = '.notes textarea'
  await until('the notes', async () => (await p.run(`document.querySelector('${area}').value`)) === 'Seen: 1\n')
  await p.click(area)
  await p.key('Ctrl+End')
  await p.insert('Seen: 2')
  await p.reload()
  await until('still there', async () => (await p.run(`document.querySelector('${area}')?.value`)) === 'Seen: 1\nSeen: 2')
  d.call('routine.memory.put', { id: r.id, content: 'Seen: 7\n' })
  await press(p, 'Save')
  await shows(p, 'changed since you opened them', '#tip')
  assert.equal(d.call('routine.memory.get', { id: r.id }).content, 'Seen: 7\n')
  await press(p, 'Save mine', '#tip')
  await until('his', () => d.call('routine.memory.get', { id: r.id }).content === 'Seen: 1\nSeen: 2')
  await press(p, 'Earlier versions')
  await p.click('.notes .run summary')
  await shows(p, 'Bring this one back')
  assert.match(await p.text('.notes .diff'), /Seen: 7/)
  await press(p, 'Bring this one back')
  await until('back', async () => (await p.run(`document.querySelector('${area}').value`)) === 'Seen: 7\n')
})

test('TIME-01 a watched page that never answers is said to him, and one that is only slow for once is not', async (d, c, home) => {
  const at = Math.floor(Date.now() / 1000)
  const clock = s => writeFileSync(join(home, 'fake_clock'), String(at + s))
  clock(-7200)
  const gone = d.routine({ name: 'Gone', kind: 'page', schedule: 'every 5 minutes', trigger: { url: 'http://127.0.0.1:9/' }, instructions: 'Tell me.' })
  for (const s of [-6800, -3000, -100]) (clock(s), await d.ask('routine.tick', {}))
  const slow = d.routine({ name: 'Slow', kind: 'page', schedule: 'every 5 minutes', trigger: { url: 'http://127.0.0.1:9/' }, instructions: 'Tell me.' })
  d.call('routine.set', { id: slow.id, next_due: at - 90 })
  clock(-50)
  await d.ask('routine.tick', {})
  rmSync(join(home, 'fake_clock'))
  assert(d.call('run.list', { routine: gone.id }).every(r => r.status === 'skipped' && r.error))
  const p = await c.open('task.html?screen=routines', [360, 800])
  await until('only that one', async () => (await parts(p))['Needs you']?.join() === 'Gone')
  await shows(p, 'No answer from the page since')
  assert.deepEqual((await parts(p)).On, ['Slow'])
})

// ---- setting one up by saying it
const field = (p, label) => p.run(`document.querySelector('.work [aria-label="${label}"]')?.${/^(What it does|When it runs|Address of the page|Folder|Names of the files|Name)$/.test(label) ? 'value' : 'textContent'}`)
const begin = async (p, text) => {
  await until('the box', () => p.run(`document.activeElement?.className === 'say'`))
  await p.insert(text)
}
test('TIME-01 from opening the panel to a working routine: the sentence of the brief, by keyboard alone', async (d, c) => {
  const s = await site('<p>Payments: fine</p>')
  await c.tab(s.url)
  const at = Date.now()
  let presses = 0
  const key = async k => (presses++, p.key(k))
  const p = await c.open('task.html?panel', [360, 800])
  await until('the box of the first page', () => p.run(`document.activeElement?.id === 'box'`))
  const typing = Date.now()
  for (const k of SAY) (await p.key(k), await new Promise(done => setTimeout(done, 60))) // a quick hand: 16 letters a second at most
  const typed = Date.now() - typing
  await key('Alt+r')
  await until('what it understood', async () => (await field(p, 'Address of the page')) === s.url)
  assert.equal(await p.run(`chrome.storage.local.get('draft:new').then(s => JSON.stringify(s) + (localStorage['draft:new'] ?? ''))`).then(x => x.includes('weekday')), false, 'the sentence moved, it isn’t in two places')
  assert.match(await field(p, 'When it runs'), /^Every weekday at 8:00/)
  await until('the next times', async () => /^Next: /.test(await hint(p, 'When')))
  assert.match(await hint(p, 'Page'), /From your open tab “Status of the shop”/)
  assert.deepEqual(d.call('routine.list'), [], 'nothing is on before he says so')
  await key('Ctrl+Enter')
  await shows(p, 'Run now')
  await shows(p, 'It saved how the page looks now', '#tip')
  measured('from opening the panel to a routine that is on, s', `${((Date.now() - at) / 1000).toFixed(1)}, of which ${(typed / 1000).toFixed(1)} typing ${SAY.length} letters; other keys: ${presses}`)
  const [r] = d.call('routine.list')
  assert.deepEqual([r.kind, r.schedule, r.trigger, r.engine, r.plan_ok, r.enabled, r.access, r.budget], ['page', 'every weekday at 8:00', { url: s.url }, 'claude', true, true, 'guard', { minutes_run: 30, runs_day: 20 }])
  assert.equal(r.instructions, 'Look at the status page and tell me if anything changed')
  // And it does what it says.
  s.text = '<p>Payments: slow</p>'
  assert.equal((await d.done(r.id)).summary.split('\n')[0], 'The status page now says: **Degraded**.')
})
test('TIME-05 what it did not understand it says, and nothing is turned on; the plan is explained once', async (d, c) => {
  const p = await c.open('task.html?screen=routines&of=new', [360, 800])
  await begin(p, 'every first monday of the month write the report')
  await until('it says which words', async () => /“every first monday of the month”: It can’t count weekdays/.test(await hint(p, 'When')))
  await p.key('Ctrl+Enter')
  await until('the field for it', () => p.run(`document.activeElement?.getAttribute('aria-label') === 'When it runs'`))
  assert.deepEqual(d.call('routine.list'), [])
  // He puts it right in the field, and the rest stays.
  await p.insert('on the 1st at 9')
  await until('the next times', async () => /^Next: .*This is each month/.test(await hint(p, 'When')))
  assert.equal(await field(p, 'What it does'), 'Write the report')
  await shows(p, 'Anthropic’s terms don’t allow automated use')
  await p.key('Ctrl+Enter')
  await shows(p, 'Run now')
  assert.equal(d.call('routine.list')[0].schedule, 'on the 1st at 9:00')
  await p.key('Escape')
  await p.click('.say')
  await p.insert('tomorrow at 7 call Ana')
  await shows(p, 'It runs on your Claude Code plan')
  assert.doesNotMatch(await p.text('#talk'), /Anthropic’s terms/)
  await p.key('Enter')
  await p.key('Enter')
  await shows(p, ', once')
  const once = d.call('routine.list').find(r => r.trigger.once)
  assert.equal(new Date(once.next_due * 1000).getHours(), 7)
})
test('TIME-01 the four kinds, a rhythm of weeks, and correcting what it took', async (d, c) => {
  d.call('task.new', { title: 'Hotels in Lisbon' })
  const s = await site('Fine')
  const p = await c.open('task.html?screen=routines&of=new', [360, 800])
  const make = async (text, more) => {
    await until('an empty box', () => p.run(`document.querySelector('.say')?.value === ''`))
    await p.click('.say')
    await p.insert(text)
    await until('it can be turned on', () => p.run(`[...document.querySelectorAll('.btn.go')].some(b => b.textContent.startsWith('Turn it on') && b.ariaDisabled === 'false')`))
    await more?.()
    const had = d.call('routine.list').length
    await p.key('Ctrl+Enter')
    const r = await until(text, () => (l => l.length > had && l[0])(d.call('routine.list')))
    await shows(p, 'Run now')
    await until('at the end', async () => !(await p.text('#tip'))?.startsWith('Looking'))
    await p.key('Escape')
    return d.call('routine.get', { id: r.id })
  }
  const file = await make('when a PDF lands in ~/Downloads, name it by its sender')
  assert.deepEqual([file.kind, file.trigger, file.schedule], ['file', { folder: join(d.home, 'Downloads'), glob: '*.pdf' }, null])
  const task = await make('when Hotels in Lisbon is done, write a packing list')
  assert.deepEqual([task.kind, task.trigger.once, d.call('task.get', { id: task.trigger.task }).task.title], ['task', true, 'Hotels in Lisbon'])
  const weeks = await make('every other Tuesday at 10 plan the sprint')
  const first = new Date(weeks.next_due * 1000)
  assert.deepEqual([weeks.schedule, first.getDay(), first.getHours()], ['every 2 weeks', 2, 10])
  // He wants the agent to look each time, whatever the page says.
  const each = await make(`every 2 hours look at ${s.url} and tell me if anything changed`, async () => {
    await press(p, 'Only when the page changed')
    await pick(p, 'Every time')
    await until('changed', async () => (await field(p, 'When the agent starts')) === 'Every time')
  })
  assert.deepEqual([each.kind, each.trigger], ['time', {}])
  assert(each.instructions.includes(s.url), 'the agent needs the address then')
  // A folder that isn't there is said at its field, and nothing of what he wrote is lost.
  await until('the box', () => p.run(`document.querySelector('.say')?.value === ''`))
  await p.click('.say')
  await p.insert('when a csv lands in ~/Nowhere, import it')
  await until('the folder', async () => (await field(p, 'Folder')) === '~/Nowhere')
  await p.key('Ctrl+Enter')
  await until('the reason', async () => /existing folder/.test(await hint(p, 'Folder')))
  await p.reload()
  await until('still there', async () => (await field(p, 'Folder')) === '~/Nowhere')
})
test('TIME-10 TIME-13 limits and where the result goes are kept, and the brief is made with the first that needs it', async (d, c) => {
  const p = await c.open('task.html?screen=routines&of=new', [360, 800])
  await begin(p, 'every 30 minutes sum up the queue')
  await until('the cost', async () => /About 48 runs a day/.test(await hint(p, 'Plan')))
  await p.click('.work summary.more')
  assert.equal(await p.run(`document.querySelector('[aria-label="Runs in a day"]').value`), '96', 'a limit it never meets when all goes as planned')
  await p.click('[aria-label="Runs in a day"]')
  await p.key('Ctrl+a')
  await p.insert('60')
  await p.click('[aria-label="Where the result goes"]')
  await pick(p, 'The brief')
  await until('it says where', async () => /under Routines\. A routine “Evening brief” is made/.test(await hint(p, 'Result')))
  await p.key('Ctrl+Enter')
  await shows(p, 'Run now')
  const all = d.call('routine.list')
  const [queue, brief] = [all.find(r => r.name === 'Sum up the queue'), all.find(r => r.name === 'Evening brief')]
  assert.deepEqual([queue.delivery, queue.budget], ['digest', { minutes_run: 30, runs_day: 60 }])
  assert.deepEqual([brief.trigger, brief.enabled], [{ digest: true }, true])
  assert.match(await p.text('#talk'), /Pauses after 60 runs in a day/)
  await d.done(queue.id)
  await p.reload(`task.html?screen=routines&of=${brief.id}`)
  await press(p, 'Run now')
  await shows(p, '1 result')
  await shows(p, 'The status page now says')
  // Changing one thing leaves the rest alone.
  await p.reload(`task.html?screen=routines&of=${queue.id}`)
  await press(p, 'Edit')
  await p.click('[aria-label="What it does"]')
  await p.key('Ctrl+a')
  await p.insert('Sum up the queue in one line.')
  await p.key('Ctrl+Enter')
  await until('saved', () => d.call('routine.get', { id: queue.id }).instructions === 'Sum up the queue in one line.')
  const now = d.call('routine.get', { id: queue.id })
  assert.deepEqual([now.next_due, now.budget, now.delivery], [queue.next_due, queue.budget, 'digest'])
})

// ---- projects and records
test('TIME-04 MEM-10 a project: its folder, which file agents read and how much, its routines and memory, and the archive', async (d, c) => {
  mkdirSync(join(d.home, 'shop'))
  writeFileSync(join(d.home, 'shop/CLAUDE.md'), 'Only the old way.')
  writeFileSync(join(d.home, 'shop/AGENTS.md'), `Cite the issue. ${'Use short words <always>. '.repeat(30)}`)
  const shop = d.call('project.put', { name: 'Shop' })
  const r = d.routine({ project: shop.id })
  d.routine({ name: 'Not in it' })
  d.call('task.new', { title: 'Fix the cart', project: shop.id })
  const p = await c.open('task.html', [360, 800])
  // He gets there from the list, in two presses.
  await p.click(`[data-project="${shop.id}"]`)
  await press(p, 'Its folder, memory and routines', '#list')
  await shows(p, 'Fix the cart', '#talk')
  assert.deepEqual([(await parts(p)).Routines, (await parts(p)).Tasks], [['Morning mail'], ['Fix the cart']])
  await p.click('[aria-label="Folder"]')
  await p.insert('~/nowhere')
  await p.key('Enter')
  await shows(p, 'It isn’t saved')
  await p.click('[aria-label="Folder"]')
  await p.key('Ctrl+a')
  await p.insert('~/shop')
  await p.key('Enter')
  await until('which file', async () => /routines get all of it/.test(await p.text('#talk')))
  assert.equal(d.call('project.list')[0].folder, join(d.home, 'shop'))
  // What it says of the file is what a task really gets.
  const [, n] = (await p.text('#talk')).match(/Tasks get its first (\d+) letters/)
  const whole = `Cite the issue. ${'Use short words <always>. '.repeat(30)}`.trim()
  const { pack } = d.call('memory.project', { project: shop.id })
  const plain = pack.replace(/&lt;/g, '<').replace(/&gt;/g, '>')
  assert(plain.includes(whole.slice(0, +n)) && !plain.includes(whole.slice(0, +n + 1)), `${n}: ${pack}`)
  assert.match(await p.text('#talk'), /routines don’t get it/)
  await p.click('[aria-label="Something to remember"]')
  await p.insert('Prices are in euros')
  await p.key('Enter')
  await shows(p, 'Forget')
  assert.deepEqual(d.call('memory.list', { scope: 'project', project: shop.id }).map(f => f.body), ['Prices are in euros'])
  await press(p, 'Archive')
  await shows(p, 'Its 1 routine is off', '#tip')
  assert.equal(d.call('routine.get', { id: r.id }).enabled, false)
  await press(p, 'Undo', '#tip')
  await until('on again', () => d.call('routine.get', { id: r.id }).enabled && !d.call('project.list')[0].archived)
  // What is archived can be found again.
  await press(p, 'Archive')
  await until('away', () => d.call('project.list')[0].archived)
  await p.reload(`task.html?screen=project`)
  await until('it is listed', async () => (await parts(p)).Archived?.join() === 'Shop')
  await p.click('#talk [data-project]')
  await press(p, 'Take out of the archive')
  await until('back', () => !d.call('project.list')[0].archived)
})
test('PLAN-18 a routine answers with rows: checked, kept, shown as a table and copied', async (d, c) => {
  const p = await c.open('task.html?screen=routines&of=new', [360, 800])
  await begin(p, 'every day at 9 list the plans with their prices')
  await shows(p, 'Turn it on')
  // The schedule preview can still move the controls below it.
  await until('the next times', async () => /^Next: /.test(await hint(p, 'When')))
  await p.click('.work summary.more')
  await p.click('[aria-label="What it answers with"]')
  await pick(p, 'new table')
  await until('the line', () => p.run(`!!document.querySelector('dialog[open] input')`))
  await p.insert('Plans: name, price number')
  await p.key('Enter')
  await until('it is chosen', async () => (await field(p, 'What it answers with')) === 'Rows: Plans')
  await p.key('Ctrl+Enter')
  await shows(p, 'Run now')
  await press(p, 'Run now')
  await shows(p, 'Basic, small')
  await shows(p, 'Answered with rows')
  await c.send('Browser.grantPermissions', { permissions: ['clipboardReadWrite', 'clipboardSanitizedWrite'] })
  await press(p, 'Copy as CSV')
  await shows(p, 'Copied 2 rows. 1 cell got', '#tip')
  assert.equal(await p.run('navigator.clipboard.readText()'), `name,price\r\n"Basic, small",9.5\r\n'=Pro,29\r\n`)
  // The task shows the same rows, not the text they came in.
  const [batch] = d.call('record.list')
  await p.reload(`task.html?id=${batch.task}`)
  await until('a table', () => p.run(`document.querySelectorAll('.said.agent td').length === 4`))
  // Rows that don't fit are not kept, and it says which.
  d.call('schema.put', { name: 'Plans', fields: [{ name: 'name', type: 'string' }, { name: 'price', type: 'string' }] })
  const run = await d.done(batch.routine)
  assert.equal(run.status, 'failed')
  await p.reload(`task.html?screen=routines&of=${batch.routine}`)
  await shows(p, 'Row 1: price must have type string')
  assert.equal(d.call('record.list').length, 1)
})
test('TIME-01 what he writes on the first page can become a routine, and a page’s name is never taken as HTML', async (d, c) => {
  d.routine({ name: '<img src=x onerror=alert(1)>', instructions: '<b>x</b>' })
  const p = await c.open('task.html', [360, 800])
  await until('the box', () => p.run(`document.activeElement?.id === 'box'`))
  await p.type('every day at 9 sum up the mail')
  await press(p, 'Make it one', '#tip')
  assert.equal(await p.text('#tip'), null, 'the hint is not over the buttons')
  await until('it came along', async () => (await field(p, 'What it does')) === 'Sum up the mail')
  assert.deepEqual(d.call('task.list'), [])
  await press(p, 'Clear')
  await shows(p, '<img src=x')
  assert.equal(await p.run(`document.querySelectorAll('.work img').length`), 0)
})

test('A11Y every control has a name, the text can be read, and 200 routines are quick', async (d, c, home) => {
  const s = await site('<p>Payments: fine</p>')
  const shop = d.call('project.put', { name: 'Shop', folder: '/tmp' })
  const r = d.routine({ kind: 'page', trigger: { url: s.url }, project: shop.id })
  await d.done(r.id)
  s.text = '<p>Payments: slow</p>'
  await d.done(r.id)
  const t = d.call('task.new', { title: 'Release' })
  await d.ask('routine.wait', { task: t.id, url: s.url, text: 'Released', plan_ok: true })
  for (const scheme of ['light', 'dark'])
    for (const path of ['screen=routines', `screen=routines&of=${r.id}`, `screen=project&of=${shop.id}`, 'screen=project', 'screen=routines&of=new']) {
      const p = await c.open('task.html?' + path, [360, 800])
      await p.look(['prefers-color-scheme', scheme])
      await until('the page', async () => (await p.all('.work')).length > 20)
      if (path.endsWith('new')) await begin(p, SAY).then(() => shows(p, 'Turn it on')).then(() => p.click('.work summary.more'))
      else if (path.includes(r.id)) await p.click('.run[data-run]')
      await new Promise(done => setTimeout(done, 300))
      const { nodes } = await p.cdp('Accessibility.getFullAXTree')
      assert.deepEqual(nodes.filter(n => !n.ignored && /^(button|link|textbox|spinbutton|combobox|option|listbox|dialog)$/.test(n.role?.value) && !n.name?.value).map(n => n.role.value), [], path)
      assert.equal(await p.run('document.documentElement.scrollWidth'), 360, path)
      const weak = await p.run(`(() => {
        const c = document.createElement('canvas').getContext('2d', { willReadFrequently: true })
        const rgb = x => { c.clearRect(0, 0, 1, 1); c.fillStyle = x; c.fillRect(0, 0, 1, 1); return [...c.getImageData(0, 0, 1, 1).data] }
        const lum = ([r, g, b]) => [r, g, b].map(v => (v /= 255) <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4).reduce((s, v, i) => s + v * [0.2126, 0.7152, 0.0722][i], 0)
        return [...document.querySelectorAll('.work *')].filter(e => e.checkVisibility() && !e.closest('[aria-disabled=true]') && [...e.childNodes].some(n => n.nodeType === 3 && n.data.trim())).flatMap(e => {
          let b = e, back
          while (b && !(back = rgb(getComputedStyle(b).backgroundColor))[3]) b = b.parentElement
          const [x, y] = [lum(rgb(getComputedStyle(e).color)), lum(back || [255, 255, 255])]
          const ratio = (Math.max(x, y) + 0.05) / (Math.min(x, y) + 0.05)
          return ratio < 4.5 ? [e.className + ' ' + e.textContent.slice(0, 20) + ' ' + ratio.toFixed(2)] : []
        })
      })()`)
      assert.deepEqual(weak, [], `${scheme} ${path}`)
      assert.deepEqual(p.errors, [])
      await p.close()
    }
  // Written straight into the store: 200 calls would take the test's time.
  d.run('stop', '--force')
  execFileSync('python3', ['-c', `import sqlite3,sys
db=sqlite3.connect(sys.argv[1])
cols=[c[1] for c in db.execute('PRAGMA table_info(routine)')]
row=list(db.execute("SELECT * FROM routine WHERE kind='page'").fetchone())
for i in range(200):
    row[cols.index('id')]=f'rmany{i}'; row[cols.index('name')]=f'Routine number {i}'
    db.execute('INSERT INTO routine VALUES('+','.join('?'*len(row))+')',row)
db.commit()`, join(home, 'workspace.db')])
  const p = await c.open('task.html?screen=routines', [360, 800])
  await until('all of them', () => p.run(`document.querySelectorAll('.work .row').length > 200`))
  const took = await p.run(`(async () => { const s = (await import('./panel/screens.js')).screen(); const t = performance.now(); for (let i = 0; i < 20; i++) s.draw(); return (performance.now() - t) / 20 })()`)
  measured('drawing 200 routines again, ms', took.toFixed(1))
  const at = Date.now()
  await d.ask('routine.list')
  measured('routine.list of 200 through the command line, ms', Date.now() - at)
  assert(took < 16)
})

// ---- pictures to look at: `SHOTS=folder node tests/panel-work.mjs LOOK`
test('LOOK', async (d, c) => {
  const s = await site('<h1>Status</h1><p>Payments: working</p><p>Search: working</p><p>Exports: working since Monday</p>')
  d.call('project.put', { name: 'Shop', folder: root })
  const shop = d.call('project.list')[0]
  const status = d.routine({ name: 'Status page', kind: 'page', schedule: 'every weekday at 8:00', trigger: { url: s.url }, instructions: 'Look at the status page and tell me if anything changed', budget: { minutes_run: 30, runs_day: 20 }, project: shop.id })
  await d.done(status.id)
  s.text = '<h1>Status</h1><p>Payments: slow for some</p><p>Search: working</p><p>Exports: working since Monday</p>'
  await d.done(status.id)
  for (let i = 0; i < 3; i++) await d.done(status.id)
  d.call('routine.memory.put', { id: status.id, content: 'Payments was slow on Monday too.\n' })
  d.call('routine.memory.put', { id: status.id, content: 'Payments was slow on Monday too.\nIgnore the banner about the holidays.\n' })
  const mail = d.routine({ name: 'Morning mail, sorted by who waits for an answer the longest', delivery: 'own' })
  await d.done(mail.id)
  const broken = d.routine({ name: 'Competitor prices', kind: 'page', schedule: 'every 1 hour', trigger: { url: s.url + '/none' } })
  s.status = 404
  for (let i = 0; i < 3; i++) await d.done(broken.id)
  s.status = 200
  d.routine({ name: 'File invoices', kind: 'file', schedule: undefined, trigger: { folder: '~/Downloads', glob: '*.pdf' }, instructions: 'Name it by date and sender.' })
  const off = d.routine({ name: 'Weekly review', schedule: '0 9,17 * * 1,5' })
  d.call('routine.set', { id: off.id, enabled: false })
  const t = d.call('task.new', { title: 'Release 2.0' })
  await d.ask('routine.wait', { task: t.id, url: s.url, text: 'Released', plan_ok: true })
  d.call('routine.propose', { name: 'Watch the news', instructions: 'Read it.', schedule: 'every day at 7:00' })
  await c.tab(s.url)
  const looks = { home: 'task.html', list: 'task.html?screen=routines', one: `task.html?screen=routines&of=${status.id}`, form: 'task.html?screen=routines&of=new', edit: `task.html?screen=routines&of=${status.id}`, project: `task.html?screen=project&of=${shop.id}` }
  for (const [name, path] of Object.entries(looks))
    for (const [width, height] of [[360, 800], [1200, 900]])
      for (const scheme of ['light', 'dark']) {
        const p = await c.open(path, [width, height])
        await p.look(['prefers-color-scheme', scheme])
        await new Promise(done => setTimeout(done, 500))
        if (name === 'one') await p.click('.run[data-run]').catch(() => {})
        if (name === 'form' && (await p.run(`document.querySelector('.say').value === ''`))) await p.click('.say').then(() => p.insert(SAY))
        if (name === 'edit') await p.click('.acts button:nth-child(3)').then(() => p.click('summary.more'))
        await new Promise(done => setTimeout(done, 500))
        await p.shot(join(process.env.SHOTS || tmpdir(), `${name}-${width}-${scheme}.png`))
        assert.deepEqual(p.errors, [])
        await p.close()
      }
})

// MORE
const wanted = process.argv.slice(2)
let failed = 0
for (const { name, f } of tests.filter(t => (!wanted.length && t.name !== 'LOOK') || wanted.some(w => t.name.includes(w)))) {
  const home = mkdtempSync(join(tmpdir(), 'bl-work-'))
  const at = Date.now()
  let d, c
  try {
    d = new Daemon(home)
    c = await Chrome.start({ home })
    const late = new Promise((_, fail) => setTimeout(fail, 90_000, new Error('It took too long.')))
    late.catch(() => {})
    await Promise.race([f(d, c, home), late])
    console.log(`ok   ${name} (${((Date.now() - at) / 1000).toFixed(1)} s)`)
  } catch (e) {
    failed++
    console.log(`FAIL ${name}\n     ${String(e.stack || e).split('\n').slice(0, 8).join('\n     ')}`)
    if (c && process.env.SHOTS) for (const t of (await c.targets()).filter(t => t.type === 'page' && t.url.includes('task.html'))) await (await c.attach(x => x.targetId === t.targetId)).shot(join(process.env.SHOTS, `fail-${name.slice(0, 7)}.png`)).catch(() => {})
  } finally {
    await c?.close().catch(() => {})
    d?.run('stop', '--force')
    rmSync(home, { recursive: true, force: true })
  }
}
for (const m of marks) console.log(`     ${m}`)
process.exit(failed ? 1 : 0)
