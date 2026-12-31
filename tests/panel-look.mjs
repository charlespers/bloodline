// What he sees and what his keys do, in a real Chrome against the small daemon. `node tests/panel-look.mjs [part of a name]…`
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { Chrome, sleep, until } from './panel.chrome.mjs'
import { Fake } from './panel.fake.mjs'

const tests = []
const test = (name, f) => tests.push({ name, f })
const now = () => Date.now() / 1000
const heard = (d, op) => d.calls.filter(c => c.op === op).map(c => c.arg)
const act = more => ({ kind: 'act', title: 'Refund order 1182?', words: 'Refunds $8.00.', facts: [['Site', 'admin.shop.example'], ['Button', 'Refund']], choices: [{ key: 'yes', label: 'Yes' }, { key: 'no', label: 'No' }], ...more })
/** A request that is held, with a text he may change. */
const mail = more => act({
  job: 'j1', title: 'Send on shop.example?', editable: true,
  facts: [['Method', 'POST'], ['Address', 'https://shop.example/api/send'], ['Request.to', 'ana@example.com'], ['Request.text', 'Hi Ana'], ['Body', '{"to":"ana@example.com","text":"Hi Ana"}'], ['Button', 'Send'], ['Page', 'https://shop.example/inbox'], ['To', 'ana@example.com'], ['Text', 'Hi Ana'], ['Account', 'Thread session']],
  choices: [{ key: 'yes', label: 'Send' }, { key: 'no', label: 'No' }], ...more,
})
const plan = more => ({ id: 'claude', name: 'Claude Code', state: 'ready', enabled: true, models: [], login: '', ...more })
const routine = { id: 'r1', name: 'Mail', kind: 'time', schedule: 'every day at 8:00', instructions: 'Look at the mail', enabled: true, access: 'guard', delivery: 'task', trigger: {}, budget: {}, next_three: [], next_due: now() + 900, last_run: null, consecutive_failures: 0, made: 1, changed: 1 }

// ---- keys
const SENTENCE = 'Yes, no: open the rest, type 5 lines, delete 2 and stop jk.'
/** What only looks. Anything else that is called while he types is a letter that acted. */
const LOOKS = /^(hello|watch|draft\.put|draft\.get|blob\.get|.*\.(list|get|state|status|check|pick|search|preview|probe|doctor|stats|limits|refusals|waits|alerts|budget|privacy|audit|proposals|match|jobs|idle|node|chrome|compare)|memory\.(privacy|scope\.list|vault\.list|sync\.status|tabs))$/
/** Types the sentence with nothing clicked before it, and gives what was called and where the letters are. */
async function types(d, p) {
  const from = d.calls.length
  const view = await p.run('document.body.dataset.view + location.search')
  for (const c of SENTENCE) (await p.key(c), await sleep(12))
  await sleep(400)
  assert.deepEqual(d.calls.slice(from).filter(c => !LOOKS.test(c.op)).map(c => [c.op, c.arg]), [], 'a letter did something')
  assert.equal(await p.run('document.body.dataset.view + location.search'), view, 'a letter led somewhere else')
  return p.run(`document.activeElement.value ?? ''`)
}
test('KEYS a sentence typed without a click does nothing, wherever he is, and lands where there is a field', async (d, c) => {
  d.engines = [plan({ retryAt: now() + 5400 }), plan({ id: 'codex', name: 'Codex' })]
  d.threads = [{ id: 't3:7', title: 'Fix the login', state: 'stuck', line: 'No progress', folder: '/home/x/shop', changed: now(), since: now() - 700 }, { id: 'claude:9', title: 'Rename', state: 'working', line: 'npm test', folder: '/home/x/lib', changed: now(), since: now() }]
  const real = d.call.bind(d)
  d.call = async (op, arg, link) => {
    const mine = { 'routine.list': [routine], 'routine.get': routine, 'run.list': [], 'routine.preview': { tz: 'UTC', schedule: {}, next: [] } }[op]
    if (mine) d.calls.push({ op, arg })
    // What the small daemon doesn't have is answered as by an older one.
    if (!mine && op !== 'hello' && op !== 'watch' && !d[op.replace('.', '_')]) return d.fail('unknown', op)
    return mine || real(op, arg, link)
  }
  const asks = d.task({ title: 'Reply to Ana', state: 'asking' })
  const picks = d.task({ title: 'Hotels', state: 'asking' })
  const stuck = d.task({ title: 'Prices', state: 'stuck', engine: 'claude', line: 'Plan limit reached.' })
  d.say(stuck.id, 'user', 'Which is cheapest?')
  const q = d.ask(mail({ task: asks.id }))
  d.ask({ task: picks.id, title: 'Which one?', free: true, words: '' })
  for (const [name, path, ready, field = true] of [
    ['a task that asks before it sends', `?id=${asks.id}`, '.card h3'],
    ['a task with a choice', `?id=${picks.id}`, '.choice'],
    ['a task at the limit of its plan', `?id=${stuck.id}`, '.limit .btn'],
    ['the first page', '', '.row'],
    ['a question he may answer in his own words', '?deck=' + [...d.asks.values()][1].id, '.own'],
    ['a thread of T3 Code', '?screen=agent&of=t3:7', '.nudge textarea'],
    ['an agent in a terminal', '?screen=agent&of=claude:9', '.other .btn', false],
    ['the routines', '?screen=routines', '#talk .row'],
    ['one routine', '?screen=routines&of=r1', '.acts .btn', false],
    ['the limits', '?screen=limits', '#talk', false], ['memory', '?screen=memory', '#talk', false], ['history', '?screen=history', '#talk', false], ['skills', '?screen=skills', '#talk', false], ['safety', '?screen=safety', '#talk', false],
    ['set-up', '?screen=setup', '#talk', false], ['agents at work', '?screen=wall', '#talk', false], ['another machine', '?screen=far', '#talk', false], ['projects', '?screen=project', '#talk', false],
    ['what leaves', '?screen=leaving', '#talk', false], ['branches', '?screen=branches', '#talk', false], ['lending', '?screen=lend', '#talk', false],
  ]) {
    const p = await c.open('task.html' + path, [380, 740])
    await until(`${name}: ${ready}`, () => p.run(`!!document.querySelector(${JSON.stringify(ready)})`))
    // The card has to be awake, or the test proves nothing.
    await sleep(600)
    const got = await types(d, p).catch(e => Promise.reject(new Error(`In ${name}: ${e.message}`)))
    if (field) assert.equal(got, SENTENCE, `In ${name} the letters are in the field`)
    await p.run(`{ const f = document.activeElement; if ('value' in f) (f.value = '', f.dispatchEvent(new Event('input', { bubbles: true }))) }`)
    await p.close()
  }
  assert.equal(q.state, 'open')
  assert.equal(heard(d, 'ask.answer').length, 0)
})
test('KEYS an empty Enter sends nothing to another agent, and Escape gives the letters back to the card', async (d, c) => {
  d.threads = [{ id: 't3:7', title: 'Fix the login', state: 'idle', line: 'Finished', folder: '/home/x/shop', changed: now(), since: now() }]
  const p = await c.open('task.html?screen=agent&of=t3:7', [380, 700])
  await until('the field', () => p.text('.nudge'))
  await p.key('Enter')
  await sleep(200)
  assert.deepEqual(heard(d, 'thread.act'), [])
  const t = d.task({ title: 'Reply to Ana', state: 'asking' })
  const q = d.ask(mail({ task: t.id }))
  const r = await c.open('task.html?id=' + t.id, [380, 740])
  await until('awake', () => r.run(`document.querySelector('.card [aria-keyshortcuts=Y]')?.ariaDisabled === 'false'`))
  await r.key('Escape')
  await r.key('y')
  await until('the yes', () => q.choice === 'yes')
})

// ---- what he sees
/** Background, text, accent, red and orange of Omarchy's own themes. What the panel gets is what the real daemon makes of them. */
const THEMES = {
  own: null,
  'tokyo-night': ['#1a1b26', '#a9b1d6', '#7aa2f7', '#f7768e', '#ff9e64'],
  'matte-black': ['#121212', '#bebebe', '#e68e0d', '#d35f5f', '#ffc107'],
  gruvbox: ['#282828', '#d4be98', '#7daea3', '#ea6962', '#e78a4e'],
  'rose-pine': ['#faf4ed', '#575279', '#56949f', '#b4637a', '#ea9d34'],
  'catppuccin-latte': ['#eff1f5', '#4c4f69', '#1e66f5', '#d20f39', '#fe640b'],
}
function colours(home, theme) {
  const dir = join(home, '.local/state/omarchy/current/theme')
  mkdirSync(dir, { recursive: true })
  writeFileSync(join(dir, 'colors.toml'), ['background', 'foreground', 'accent', 'red', 'orange'].map((k, i) => `${k} = "${theme[i]}"\n`).join(''))
  const env = { ...process.env, HOME: home, BLOODLINE_HOME: home }
  try {
    return JSON.parse(execFileSync(process.env.BLOODLINE, ['ws', 'desk.state'], { env })).theme.colors
  } finally {
    execFileSync(process.env.BLOODLINE, ['stop', '--force'], { env })
  }
}
const WEAK = `(() => {
  const c = document.createElement('canvas').getContext('2d', { willReadFrequently: true })
  const rgb = x => { c.clearRect(0, 0, 1, 1); c.fillStyle = x; c.fillRect(0, 0, 1, 1); return [...c.getImageData(0, 0, 1, 1).data] }
  const lum = ([r, g, b]) => [r, g, b].map(v => (v /= 255) <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4).reduce((s, v, i) => s + v * [0.2126, 0.7152, 0.0722][i], 0)
  const out = []
  for (const e of document.querySelectorAll('body *')) {
    if (!e.checkVisibility() || e.closest('[aria-disabled=true], :disabled') || ![...e.childNodes].some(n => n.nodeType === 3 && n.data.trim())) continue
    let b = e, back
    while (b && !(back = rgb(getComputedStyle(b).backgroundColor))[3]) b = b.parentElement
    const [x, y] = [lum(rgb(getComputedStyle(e).color)), lum(back || [255, 255, 255])]
    const ratio = (Math.max(x, y) + 0.05) / (Math.min(x, y) + 0.05)
    // Letters that show a key are small, so they may not be paler for being less important either.
    let shade = 1
    for (let p = e; p; p = p.parentElement) shade *= +getComputedStyle(p).opacity
    if (ratio < 4.5 || shade < 1) out.push((e.className || e.tagName) + ' ' + e.textContent.slice(0, 20) + ' ' + ratio.toFixed(2) + ' ' + shade)
  }
  return out
})()`
test('LOOK every word can be read in his themes, nothing is wider than the panel, and all of it is there at 320', async (d, c) => {
  d.engines = [plan()]
  const t = d.task({ title: 'Tell Ines version B, and thank her', state: 'asking' })
  d.task({ title: 'Compare three plans', state: 'working', line: 'Reading rechenzentrum.example' })
  d.task({ title: 'Take the invoices', state: 'failed', line: 'Couldn’t download the file', seen: now() + 9 })
  const no = d.task({ title: 'Answer Priya', state: 'failed', line: 'Not sent: you said no.' })
  d.say(t.id, 'user', 'Tell Ines version B')
  d.ask(mail({ id: 'q1', task: t.id, marks: [{ fact: 2, why: 'You haven’t written to this address before.' }] }))
  d.ask({ id: 'q2', title: 'Which time instead?', words: '13:00 is closest.', free: true })
  d.ask(act({ id: 'q3', source: 'claude:9', title: 'Allow Bash once?', facts: [['Folder', '/home/x'], ['Command', 'git push origin fix/cart-total && gh pr create --fill']], choices: [{ key: 'yes', label: 'Allow once', danger: true }, { key: 'no', label: 'Deny' }] }))
  for (const [name, theme] of Object.entries(THEMES)) {
    d.theme = theme && colours(mkdtempSync(join(d.path, '../theme-')), theme)
    for (const path of ['', `?id=${t.id}`, `?id=${no.id}`, '?deck=q1', '?deck=q2', '?deck=q3', '?screen=setup']) {
      const p = await c.open('task.html' + path, [320, 720])
      await p.look(['prefers-color-scheme', 'dark'], ['prefers-reduced-motion', 'reduce'])
      await sleep(550)
      if (theme) await until('the colours', () => p.run(`getComputedStyle(document.body).backgroundColor === 'rgb(${[1, 3, 5].map(i => parseInt(theme[0].slice(i, i + 2), 16)).join(', ')})'`))
      assert.deepEqual(await p.run(WEAK), [], `${name} ${path}`)
      assert.equal(await p.run(`Math.max(0, ...[...document.querySelectorAll('#talk, #list, #composer, header')].filter(e => e.checkVisibility()).map(e => e.scrollWidth - e.clientWidth))`), 0, `too wide: ${path}`)
      assert.equal(await p.run(`document.getAnimations().length`), 0, 'nothing moves')
      await p.close()
    }
  }
})
test('LOOK a code block after a list stands below it, once', async (d, c) => {
  const t = d.task({ title: 'How', state: 'done' })
  d.say(t.id, 'agent', '- One\n- Two\n\n```sh\nnpm test\n```\n\nThat is all.\n\n1. Run this:\n```\nls\n```\n2. Look')
  const p = await c.open(`task.html?id=${t.id}`, [360, 800])
  await until('the answer', () => p.run(`!!document.querySelector('.said ol')`))
  assert.deepEqual(await p.run(`[...document.querySelectorAll('.said figure')].map(f => [f.querySelector('code').textContent, f.closest('li') ? 'in' : 'below'])`), [['npm test', 'below'], ['ls', 'in']])
  assert.equal(await p.run(`document.querySelectorAll('.said ol > li').length`), 2)
})
test('LOOK what a choice means is read whole, and what stops everything is in sight', async (d, c) => {
  d.engines = [plan()]
  d.ask()
  const p = await c.open('task.html?panel', [360, 760])
  await until('the plan', async () => /Claude/.test(await p.text('#model')))
  await p.click('#access')
  assert.deepEqual(await p.run(`[...document.querySelectorAll('.pop small')].filter(e => e.scrollWidth > e.clientWidth).map(e => e.textContent)`), [])
  await p.key('Escape')
  await p.click('#more')
  assert(await p.run(`(() => { const e = [...document.querySelectorAll('.pop .row')].find(e => /Stop everything/.test(e.textContent)).getBoundingClientRect(); return e.bottom < document.querySelector('.pop').getBoundingClientRect().bottom })()`))
})
test('LOOK with large letters no word is broken and nothing sticks out', async (d, c) => {
  d.projects.set('p1', { id: 'p1', name: 'Shop', folder: null, archived: false })
  for (const at of ['setup', 'history', 'project&of=p1', 'far']) {
    const p = await c.open('task.html?screen=' + at, [180, 800])
    await sleep(700)
    assert.equal(await p.run(`talk.scrollWidth - talk.clientWidth`), 0, at)
    assert.deepEqual(await p.run(`[...document.querySelectorAll('summary .name, dt, .field > label, .field > .name')].filter(e => { const r = new Range(); return [...(e.firstChild?.data || '').matchAll(/\\w+/g)].some(w => (r.setStart(e.firstChild, w.index), r.setEnd(e.firstChild, w.index + w[0].length), r.getClientRects().length > 1)) }).map(e => e.textContent)`), [], at)
    await p.close()
  }
})
test('LOOK a no is no fault, and what broke does not stand under what is done', async (d, c) => {
  const no = d.task({ title: 'Answer Priya', state: 'failed', line: 'Not sent: you said no.' })
  d.say(no.id, 'user', 'Answer Priya: 24 months', { state: 'cut' })
  d.say(no.id, 'agent', 'Not sent: you said no.', { state: 'cut' })
  d.task({ title: 'Three went', state: 'failed', line: 'Earlier requests sent: 3. Not sent: you said no.' })
  d.task({ title: 'I ended it', state: 'stopped', line: 'Stopped' })
  d.task({ title: 'Broke', state: 'failed', line: 'Couldn’t download the file.', seen: now() + 9 })
  const p = await c.open('task.html', [380, 740])
  const sections = () => p.run(`Object.fromEntries([...document.querySelectorAll('#list section')].map(s => [s.querySelector('h2').firstChild.textContent, [...s.querySelectorAll('.row')].map(r => r.innerText.replace(/\\s+/g, ' '))]))`)
  await until('the list', async () => (await sections())['Not finished'])
  const all = await sections()
  assert.equal(all['Needs you'], undefined, 'nothing of this waits for him')
  assert.deepEqual(all['Not finished'].map(r => r.split(' ')[0]), ['Broke'])
  assert.match(all['Done today'].join('|'), /Three went.*You said no\. 3 went out before that/)
  assert.match(all['Done today'].join('|'), /You said no, and nothing was sent/)
  assert.equal(await p.run(`document.querySelectorAll('.mark.bad').length`), 1)
  await p.click(`[data-id="${no.id}"]`)
  await until('the task', async () => (await p.text('#talk'))?.includes('You said no, and nothing was sent.'))
  assert.equal(await p.run(`document.querySelectorAll('#talk .bad').length`), 0)
  assert.equal((await p.text('#talk')).match(/said no/g).length, 1, 'it is said once')
})
test('LOOK every control he reaches with Tab shows that it has the keyboard', async (d, c) => {
  d.engines = [plan()]
  d.task({ title: 'At work', state: 'working' })
  d.ask({ id: 'q2', title: 'Which time instead?', free: true })
  for (const path of ['', '?deck=q2']) {
    const p = await c.open('task.html' + path, [380, 740])
    await sleep(500)
    for (let i = 0; i < 9; i++) {
      await p.key('Tab')
      const bare = await p.run(`(() => { const e = document.activeElement, s = getComputedStyle(e); if (e === document.body) return null
        const own = parseFloat(s.outlineWidth) >= 1 && s.outlineStyle !== 'none' || getComputedStyle(e.closest('form') || e).boxShadow !== 'none'
        const row = e.matches('.row, .choice') && s.backgroundColor !== 'rgba(0, 0, 0, 0)'
        return own || row ? null : e.outerHTML.slice(0, 90) })()`)
      assert.equal(bare, null)
    }
    await p.close()
  }
})

const wanted = process.argv.slice(2)
let failed = 0
for (const { name, f } of tests.filter(t => !wanted.length || wanted.some(w => t.name.includes(w)))) {
  const home = mkdtempSync(join(tmpdir(), 'bl-look-'))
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
