// What the panel leaves out to be fast must not be missed: `node tests/panel-speed.mjs [part of a name]…`. The times are in speed-panel.mjs.
import assert from 'node:assert/strict'
import { mkdtempSync, readFileSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { Chrome, root, sleep, until } from './panel.chrome.mjs'
import { Fake } from './panel.fake.mjs'

const tests = []
const test = (name, f) => tests.push({ name, f })
const now = () => Date.now() / 1000
const numbers = p => p.run(`[...document.querySelectorAll('[data-message], .steps li')].map(n => +n.textContent.match(/\\d+/)[0])`)
const row = n => Array.from({ length: n }, (_, i) => i)

test('an answer that grows looks like one drawn at once, whatever is in it', async (d, c) => {
  const p = await c.open('task.html?panel', [400, 900])
  const wrong = await p.run(`(async () => {
    const [{ grow }, { markdown }] = await Promise.all([import('./panel/grow.js'), import('./panel/markdown.js')])
    const bits = ['# Head\\n', 'text one\\n', '\\n', '- item\\n', '  more\\n', '1. one\\n', '\`\`\`js\\n', '\`\`\`\\n', 'code();\\n', '> q\\n', '| a | b |\\n', '| - | - |\\n', '| 1 | 2 |\\n', '---\\n', '| a |\\n---\\n', '    - deep\\n', '\\r\\n', '~~~\\n', 'word ', '**b', '**', '\`', '\\n\\n', '\\n\\nA paragraph of its own.\\n\\n', '\\n\\nAnd one more.\\n\\n', '  \\n']
    document.body.dataset.view = 'talk'
    const made = () => { const a = document.createElement('article'), b = document.createElement('div'); a.className = 'said agent'; a.append(b); talk.append(a); return b }
    const plain = b => [...b.children].flatMap(n => (n.className.startsWith('part') ? [...n.children] : [n])).map(n => n.outerHTML).join('\\n')
    const frame = () => new Promise(done => requestAnimationFrame(done))
    let seed = 7, parts = 0
    const any = n => (seed = (seed * 1103515245 + 12345) & 0x7fffffff, (seed >> 8) % n)
    for (let round = 0; round < 60; round++) {
      const calm = round % 2 // without what swallows all that follows
      talk.replaceChildren()
      const [a, b] = [made(), made()]
      let text = ''
      for (let i = 0; i < 70 + any(160); i++) {
        for (let n = any(4); n >= 0; n--) { const bit = bits[any(bits.length)]; text += calm && ['\\x60', '~'].includes(bit[0]) ? '\\n\\nInstead of code.\\n\\n' : bit }
        if (any(40) === 0) text = text.slice(0, text.length - any(Math.min(text.length, 300)))
        grow(a, text)
      }
      markdown(b, text)
      parts += a.querySelectorAll('.part').length
      if (plain(a) !== plain(b)) return 'other content for ' + JSON.stringify(text)
      for (let i = 0; i < 4; i++) await frame()
      const [one, two] = [a, b].map(n => n.getBoundingClientRect().height)
      if (Math.abs(one - two) > 0.1) return one + ' high and not ' + two + ' for ' + JSON.stringify(text)
    }
    return parts > 60 ? '' : 'only ' + parts + ' parts, so this proved nothing'
  })()`)
  assert.equal(wrong, '')
})
test('a talk of 400 messages: read back to its beginning, each is there once and in order, and nothing moves under him', async (d, c) => {
  const t = d.task({ title: 'Long', state: 'done', seen: now() + 9 })
  for (const i of row(400)) d.say(t.id, i % 7 === 3 || i % 7 === 4 ? 'tool' : i % 2 ? 'agent' : 'user', `${i % 5 ? '' : '## '}Number ${i}. ${'Some words. '.repeat(i % 11)}`)
  const p = await c.open(`task.html?id=${t.id}&panel`, [400, 700])
  await until('the last 50', async () => (await numbers(p)).length === 50)
  assert(await p.run('talk.scrollHeight - talk.scrollTop - talk.clientHeight < 2'), 'it begins at its end')
  while ((await numbers(p)).length < 400) {
    const had = (await numbers(p)).length
    // What he sees at the top stays where it is while what came before it is put above.
    await p.run(`talk.scrollTop = 150`)
    await p.run(`(() => { const top = talk.getBoundingClientRect().top; window.at = [...talk.querySelectorAll('[data-message]')].find(n => n.getBoundingClientRect().top >= top); window.y = at.getBoundingClientRect().top })()`)
    await until('more', async () => (await numbers(p)).length >= Math.min(400, had + 50))
    await sleep(60)
    const moved = await p.run('at.isConnected ? at.getBoundingClientRect().top - y : 0')
    assert(Math.abs(moved) < 2, `it moved by ${moved} with ${had} there`)
  }
  assert.deepEqual(await numbers(p), row(400))
  // Steps in a row are one line, also where one part ends and the next begins.
  assert.equal(await p.run(`document.querySelectorAll('.steps').length`), row(400).filter(i => i % 7 === 3).length)
  d.say(t.id, 'user', 'Number 400.')
  await until('a new one', async () => (await numbers(p)).at(-1) === 400)
  await p.key('End')
  await until('the end', () => p.run('talk.scrollHeight - talk.scrollTop - talk.clientHeight < 2'))
  // The daemon goes and comes back.
  for (const l of d.links) l.destroy()
  await until('it is live again', async () => d.links.size && (await numbers(p)).join() === row(401).slice(-50).join())
  d.say(t.id, 'agent', 'Number 401.')
  await until('and goes on', async () => (await numbers(p)).join() === row(402).slice(-51).join())
  assert.deepEqual(p.errors, [])
})
test('a long answer is there from its end, and whole a moment later, also when it goes on or changes meanwhile', async (d, c) => {
  const text = Array.from({ length: 300 }, (_, i) => `Paragraph ${i}.`).join('\n\n')
  const all = n => row(n).map(i => `Paragraph ${i}.`).join()
  const said = p => p.run(`[...document.querySelectorAll('.said.agent p')].map(n => n.textContent).join()`)
  const t = d.task({ title: 'Long', state: 'working' })
  const m = d.say(t.id, 'agent', text, { state: 'partial' })
  const p = await c.open('task.html?panel', [400, 700])
  await until('the task', async () => (await p.text('#list')).includes('Long'))
  // In the first frame that shows any of it.
  const first = await p.run(`new Promise(done => { document.querySelector('[data-id="${t.id}"]').click(); const look = () => { const n = document.querySelectorAll('.said.agent p'); n.length ? done([n.length, n[n.length - 1].textContent, talk.scrollHeight - talk.scrollTop - talk.clientHeight < 2]) : requestAnimationFrame(look) }; look() })`)
  assert(first[0] < 80, `${first[0]} at once`)
  assert.deepEqual(first.slice(1), ['Paragraph 299.', true])
  d.write(t.id, m, { text: text + '\n\nParagraph' })
  d.live(t.id, m.id, ' 300.')
  await until('all of it', async () => (await said(p)) === all(301))
  await sleep(200)
  assert(await p.run('talk.scrollHeight - talk.scrollTop - talk.clientHeight < 2'), 'he is still at its end')
  // As high as it is when all of it is in sight.
  assert.equal(await p.run(`(() => { const had = talk.scrollHeight; for (const n of document.querySelectorAll('.part')) n.classList.remove('past'); return talk.scrollHeight - had })()`), 0)
  // Written anew from near its beginning while the rest isn't there yet.
  await p.key('Escape')
  await until('the list', () => p.run(`document.body.dataset.view === 'home'`))
  await p.run(`document.querySelector('[data-id="${t.id}"]').click()`)
  d.write(t.id, m, { text: text.replace('Paragraph 3.', 'Another.') })
  await until('the new one', async () => (await said(p)) === all(300).replace('Paragraph 3.', 'Another.'))
  assert.deepEqual(p.errors, [])
})
test('Find has what comes in after he began to type', async (d, c) => {
  const shop = d.project_put({ name: 'Shop' })
  d.drafts.set('tabs:' + shop.id, { text: '', data: { tabs: [{ url: 'https://a.example/' }] } })
  const p = await c.open('task.html?panel', [400, 700])
  await until('the project', async () => (await p.text('#list'))?.includes('Shop'))
  let free
  const later = new Promise(done => (free = done))
  d.before = op => (op === 'draft.get' ? later : undefined)
  await p.key('Ctrl+k')
  await until('find', () => p.run(`document.querySelectorAll('#found .row').length > 2`))
  await p.type('open the tabs')
  await sleep(100)
  assert.doesNotMatch(await p.text('#found'), /Open the tabs of Shop/)
  free()
  await until('it is found', async () => /Open the tabs of Shop/.test(await p.text('#found')))
})
test('the first picture is the last one: nothing jumps when the panel opens', async (d, c) => {
  for (const i of row(60)) d.task({ title: `Task ${i}`, line: 'A line below it', state: i < 3 ? 'working' : 'done', changed: now() - i * 600, seen: i % 4 ? now() + 9 : 0 })
  const p = await c.open('task.html?panel', [400, 900])
  await until('the tasks', async () => (await p.text('#list')).includes('Task 2'))
  await sleep(600)
  await p.reload()
  await until('the tasks', async () => (await p.text('#list')).includes('Task 2'))
  await sleep(600)
  const jumps = await p.run(`new Promise(done => { let n = 0; new PerformanceObserver(l => { for (const e of l.getEntries()) n += e.value }).observe({ type: 'layout-shift', buffered: true }); setTimeout(() => done(n), 100) })`)
  assert(jumps < 0.001, `jumps of ${jumps}`)
})
test('all of 1,000 earlier tasks can be reached by key, and come within a second', async (d, c) => {
  const p = await c.open('task.html?panel', [400, 900])
  await until('on', () => p.run(`!document.querySelector('.go').disabled`))
  for (const i of row(1000)) d.task({ id: `m${i}`, title: `Task ${i}`, state: 'done', changed: now() - 2 * 86400 - i, seen: now() })
  await until('the button', () => p.run(`[...document.querySelectorAll('h2 button')].some(b => b.textContent === 'Show 1000')`))
  await p.press('Show', `[...document.querySelectorAll('h2 button')].find(b => /^Show/.test(b.textContent))`)
  await until('the first', async () => (await p.text('#list')).includes('Task 0'))
  await until('all', () => p.run(`document.querySelectorAll('#list .row').length === 1000`), 3000)
  await p.run(`document.querySelector('[data-id="m0"]').focus()`)
  await p.key('End')
  await until('the last', () => p.run(`(() => { const e = document.activeElement; const r = e.getBoundingClientRect(); return e.dataset.id === 'm999' && r.height > 20 && r.bottom <= innerHeight })()`))
  // One of them changes while all are shown.
  d.task({ id: 'm500', title: 'Another name' })
  await until('its new name', async () => (await p.all('[data-id="m500"]')).includes('Another name'))
  await p.press('Hide', `[...document.querySelectorAll('h2 button')].find(b => b.textContent === 'Hide')`)
  await until('they are away', () => p.run(`document.querySelectorAll('#list .row').length < 5`))
})
test('a panel nobody sees writes nothing, and is right as soon as he looks', async (d, c) => {
  const t = d.task({ title: 'At work', state: 'working', line: 'Step 0' })
  const p = await c.open('task.html?panel', [400, 700])
  await until('the task', async () => (await p.text('#list')).includes('Step 0'))
  await sleep(400)
  const over = await c.tab('data:text/html,<title>Over it</title>')
  await until('it is hidden', () => p.run(`document.visibilityState === 'hidden'`))
  await p.run(`window.wrote = 0; chrome.storage.local.onChanged.addListener(c => c.kept && wrote++)`)
  for (const i of row(20)) d.task({ id: t.id, line: `Step ${i + 1}` }), await sleep(40)
  await sleep(500)
  assert.equal(await p.run('wrote'), 0)
  await over.close()
  await c.send('Target.activateTarget', { targetId: p.target })
  await until('what is so now', async () => (await p.text('#list'))?.includes('Step 20'))
})
test('no script in his pages hears what he writes in the panel', () => {
  const files = JSON.parse(readFileSync(join(root, 'ext/manifest.json'))).content_scripts.flatMap(s => s.js)
  for (const f of files) assert.doesNotMatch(readFileSync(join(root, 'ext', f), 'utf8'), /storage[\w.]*\.onChanged/, f)
})
const wanted = process.argv.slice(2)
let failed = 0
for (const { name, f } of tests.filter(t => !wanted.length || wanted.some(w => t.name.includes(w)))) {
  const home = mkdtempSync(join(tmpdir(), 'bl-panel-'))
  const d = new Fake(home)
  const at = Date.now()
  let c
  try {
    if (f.length) {
      await d.open()
      c = await Chrome.start({ home })
    }
    await f(d, c)
    console.log(`ok   ${name} (${((Date.now() - at) / 1000).toFixed(1)} s)`)
  } catch (e) {
    failed++
    console.log(`FAIL ${name}\n     ${String(e.stack || e).split('\n').slice(0, 6).join('\n     ')}`)
  } finally {
    await c?.close().catch(() => {})
    if (c) await d.close().catch(() => {})
    rmSync(home, { recursive: true, force: true })
  }
}
process.exit(failed ? 1 : 0)
