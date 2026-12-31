// How long he waits for the panel: real input in a real Chrome, on a processor slowed four times, read from Chrome’s own trace.
//   DISPLAY=:7 node tests/speed-panel.mjs [--rounds 3] [--against ANOTHER_CHECKOUT] [part of a name]…
// With another checkout both are measured in turns. Times are ms. "key" is from the key to the frame that shows it, so a screen that
// is drawn 60 times a second takes 8 of them on average before we have done anything.
import { mkdtempSync, readdirSync, readFileSync, rmSync } from 'node:fs'
import { createServer } from 'node:http'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { Fake } from './panel.fake.mjs'

const args = process.argv.slice(2)
const option = name => (args.includes(name) ? args.splice(args.indexOf(name), 2)[1] : null)
const rounds = +(option('--rounds') || 3)
const other = option('--against')
const SLOW = +(option('--slow') || 4)
const profile = args.includes('--profile') && args.splice(args.indexOf('--profile'), 1) // where the time went
const here = join(import.meta.dirname, '..')
const sides = other ? [['old', other], ['new', here]] : [['', here]]
const sleep = ms => new Promise(done => setTimeout(done, ms))
const now = () => Date.now() / 1000
const mid = all => [...all].sort((a, b) => a - b)[Math.floor(all.length / 2)]
const most = all => Math.max(0, ...all)

const words = (n, seed = 0) => Array.from({ length: n }, (_, i) => ['the', 'price', 'of', 'a', 'room', 'near', 'station', 'changed', 'since', 'Monday'][(i * 7 + seed) % 10]).join(' ')
/** An answer as models write them: headings, lists, tables, code and links. */
function answer(size, seed = 0) {
  let out = ''
  for (let i = seed; out.length < size; i++) out += [`## Part ${i}\n\n`, `${words(60, i)}. See [the page](https://example.com/${i}) and \`code${i}\`.\n\n`, `- ${words(9, i)}\n- **${words(4, i)}**\n- ${words(12, i)}\n\n`, `| Hotel | Price |\n| - | -: |\n| ${words(2, i)} | ${i}.00 |\n| ${words(3, i)} | 7.50 |\n\n`, `\`\`\`js\nconst a${i} = ${i}\nrun(a${i})\n\`\`\`\n\n`][i % 5]
  return out.slice(0, size)
}
function many(d, n) {
  for (let i = 0; i < n; i++) d.task({ id: `m${i}`, title: `Task ${i} ${words(5, i)}`, line: words(9, i), state: i < 6 ? 'working' : 'done', made: now() - i * 60, changed: now() - i * 600, seen: i % 9 ? now() + 1e6 : 0 })
}
const talk = (d, id, n) => { for (let i = 0; i < n; i++) d.say(id, i % 10 === 5 ? 'tool' : i % 2 ? 'agent' : 'user', i % 2 ? answer(700, i) : words(20, i)) }

// ---- in the page
const WATCH = `window.shown = []; window.jumps = [];
addEventListener('keydown', e => requestAnimationFrame(() => { const c = new MessageChannel(); c.port1.onmessage = () => shown.push(performance.now() - e.timeStamp); c.port2.postMessage(0) }), true);
new PerformanceObserver(l => { for (const e of l.getEntries()) if (!e.hadRecentInput) jumps.push(e.value) }).observe({ type: 'layout-shift', buffered: true })`

/** What the main thread of this page did while `f` ran, from Chrome's trace. */
async function traced(c, p, f) {
  const got = []
  let end
  const over = new Promise(done => (end = done))
  const hear = m => {
    if (m.method === 'Tracing.dataCollected') got.push(...m.params.value)
    if (m.method === 'Tracing.tracingComplete') end()
  }
  c.heard.add(hear)
  await c.send('Tracing.start', { transferMode: 'ReportEvents', traceConfig: { includedCategories: ['toplevel', 'devtools.timeline', 'disabled-by-default-devtools.timeline', 'blink.user_timing'] } })
  if (profile) await p.cdp('Profiler.enable'), await p.cdp('Profiler.setSamplingInterval', { interval: 200 }), await p.cdp('Profiler.start')
  await p.run(`performance.mark('bl-from')`)
  const value = await f()
  await p.run(`performance.mark('bl-to')`)
  await c.send('Tracing.end')
  await over
  c.heard.delete(hear)
  const from = got.find(e => e.name === 'bl-from')
  const to = got.find(e => e.name === 'bl-to' && e.pid === from.pid)
  const mine = got.filter(e => e.pid === from.pid && e.tid === from.tid && e.ph === 'X' && e.ts > from.ts && e.ts < to.ts)
  const tasks = mine.filter(e => e.name === 'RunTask').map(e => e.dur / 1000)
  const of = name => mine.filter(e => e.name === name).reduce((n, e) => n + e.dur / 1000, 0)
  if (profile) {
    const { profile: { nodes, samples, timeDeltas, startTime } } = await p.cdp('Profiler.stop')
    const self = {}
    const at = []
    timeDeltas.reduce((t, d, i) => (at[i] = t + d), startTime)
    const inside = t => { const n = {}; samples.forEach((id, i) => { if (at[i] > t.ts && at[i] < t.ts + t.dur) { const f = by.get(id), k = `${f.functionName || '-'} ${f.url.split('/').pop()}:${f.lineNumber + 1}`; n[k] = (n[k] || 0) + timeDeltas[i] / 1000 } }); return Object.entries(n).sort((a, b) => b[1] - a[1]).slice(0, 7).map(([k, v]) => `${k} ${v.toFixed(1)}`).join(' | ') }
    const by = new Map(nodes.map(n => [n.id, n.callFrame]))
    samples.forEach((id, i) => { const f = by.get(id); const k = `${f.functionName || '-'} ${f.url.split('/').pop()}:${f.lineNumber + 1}`; self[k] = (self[k] || 0) + timeDeltas[i] / 1000 })
    const names = {}
    for (const e of mine) if (!/RunTask/.test(e.name)) names[e.name] = (names[e.name] || 0) + e.dur / 1000
    for (const t of mine.filter(e => e.name === 'RunTask' && e.dur > 16_000).sort((a, b) => b.dur - a.dur).slice(0, 3)) console.log(`    a task of ${(t.dur / 1000).toFixed(0)} after ${((t.ts - from.ts) / 1000).toFixed(0)}: ` + mine.filter(e => e !== t && !/RunTask/.test(e.name) && e.ts >= t.ts && e.ts < t.ts + t.dur && e.dur > 1500).slice(0, 9).map(e => `${e.name}${e.args?.data?.type ? ' ' + e.args.data.type : ''} ${(e.dur / 1000).toFixed(0)}`).join(' > ') + '\n        ' + inside(t))
    for (const [what, all] of [['functions, self', self], ['trace, whole', names]]) console.log(`    ${what}: ` + Object.entries(all).filter(([k]) => !/^\((idle|program|root)/.test(k)).sort((a, b) => b[1] - a[1]).slice(0, 14).map(([k, v]) => `${k} ${v.toFixed(0)}`).join(' | '))
  }
  return { value, busy: tasks.reduce((a, b) => a + b, 0), worst: most(tasks), over: tasks.filter(t => t > 16).length, layout: of('Layout'), style: of('UpdateLayoutTree'), script: of('FunctionCall') + of('FireAnimationFrame') }
}
const slowly = (p, rate = SLOW) => p.cdp('Emulation.setCPUThrottlingRate', { rate })
async function letters(p, text, pause = 45) {
  await p.run('shown.length = 0')
  for (const l of text) {
    await p.key(l)
    await sleep(pause)
  }
  await sleep(120)
  return p.run('shown')
}
const report = (keys, t) => ({ 'key, middle': mid(keys), 'key, worst': most(keys), 'longest task': t.worst, 'tasks over 16': t.over, 'busy in all': t.busy })
const TYPED = 'compare three rooms near it'

async function last(d, c, { until }, size) {
  const t = d.task({ title: 'Long answer', state: 'working' })
  d.say(t.id, 'user', 'Compare them all')
  const whole = answer(100_000)
  let text = whole.slice(0, whole.length - size * 40)
  const m = d.say(t.id, 'agent', text, { state: 'partial' })
  const p = await c.open(`task.html?id=${t.id}&panel`, [400, 900])
  await until('what is there', async () => (await p.all('.said.agent')).length > 40_000)
  await sleep(300)
  await p.run(WATCH)
  await slowly(p)
  // As the daemon does it: a piece every 50 ms, and all of it written down once a second.
  const got = await traced(c, p, async () => {
    const stream = (async () => {
      for (let i = 0; text.length < whole.length; i++) {
        const add = whole.slice(text.length, text.length + size)
        text += add
        d.live(t.id, m.id, add)
        if (i % 20 === 19) d.write(t.id, m, { text })
        await sleep(50)
      }
    })()
    const keys = await letters(p, TYPED)
    await stream
    return keys
  })
  return report(got.value, got)
}

// ---- what he does. Each gets a daemon, a Chrome and its helpers, and gives { what: ms }.
const cases = {
  async 'open: the panel from nothing to his 2,000 tasks'(d, c, { until }) {
    many(d, 2000)
    const p = await c.open('task.html?panel', [400, 900])
    await until('the tasks', () => p.run(`document.querySelectorAll('.row').length > 6`))
    await sleep(500)
    await p.cdp('Page.addScriptToEvaluateOnNewDocument', { source: `const look = () => (document.querySelector('#foot button') ? (window.ready = performance.now()) : setTimeout(look, 1)); look()` })
    await slowly(p)
    const all = []
    for (let i = 0; i < 5; i++) {
      await p.cdp('Page.reload')
      await sleep(150)
      await until('the first picture', () => p.run(`document.readyState === 'complete' && document.querySelectorAll('.row').length > 6 && performance.getEntriesByName('first-contentful-paint').length`))
      await sleep(900)
      all.push(await p.run(`(async () => { const jump = []; new PerformanceObserver(l => jump.push(...l.getEntries().map(e => e.value))).observe({ type: 'layout-shift', buffered: true }); const long = []; new PerformanceObserver(l => long.push(...l.getEntries().map(e => e.duration))).observe({ type: 'longtask', buffered: true }); await new Promise(r => setTimeout(r, 50)); return { ready, first: performance.getEntriesByName('first-contentful-paint')[0].startTime, long: long.reduce((a, b) => a + b, 0), jump: jump.reduce((a, b) => a + b, 0) } })()`))
    }
    return { 'first picture': mid(all.map(x => x.first)), 'takes his keys': mid(all.map(x => x.ready)), 'long tasks in all': mid(all.map(x => x.long)), 'layout jumps': mid(all.map(x => x.jump)) }
  },
  async 'list: typing beside 2,000 tasks while six work'(d, c, { until }) {
    const p = await c.open('task.html?panel', [400, 900])
    await until('on', () => p.run(`!document.querySelector('.go').disabled`))
    many(d, 2000)
    await until('the tasks', async () => (await p.text('#list')).includes('Task 5 '))
    await sleep(600)
    await p.run(WATCH)
    await slowly(p)
    let on = true
    const work = (async () => { for (let i = 0; on; i++) { d.task({ id: `m${i % 6}`, line: words(8, i), changed: now() }); await sleep(100) } })()
    const t = await traced(c, p, () => letters(p, TYPED))
    on = false
    await work
    return report(t.value, t)
  },
  async 'list: all the earlier ones shown'(d, c, { until }) {
    const p = await c.open('task.html?panel', [400, 900])
    await until('on', () => p.run(`!document.querySelector('.go').disabled`))
    many(d, 2000)
    await until('the tasks', async () => (await p.text('#list')).includes('Task 5 '))
    await sleep(600)
    await p.run(WATCH)
    await slowly(p)
    const show = await traced(c, p, async () => {
      const ms = await p.run(`new Promise(done => { const b = [...document.querySelectorAll('h2 button')].find(b => /^Show/.test(b.textContent)); const at = performance.now(); b.click(); requestAnimationFrame(() => { const c = new MessageChannel(); c.port1.onmessage = () => done(performance.now() - at); c.port2.postMessage(0) }) })`)
      await sleep(400)
      return ms
    })
    let on = true
    const work = (async () => { for (let i = 0; on; i++) { d.task({ id: `m${i % 6}`, line: words(8, i), changed: now() }); await sleep(100) } })()
    await p.run('box.focus()')
    const t = await traced(c, p, () => letters(p, TYPED))
    on = false
    await work
    return { 'press to shown': show.value, 'longest task then': show.worst, ...report(t.value, t) }
  },
  async 'task: opened from the list'(d, c, { until }) {
    many(d, 300)
    for (let i = 0; i < 6; i++) talk(d, `m${i}`, 60)
    const p = await c.open('task.html?panel', [400, 900])
    await until('the tasks', async () => (await p.text('#list')).includes('Task 5 '))
    await p.run(WATCH)
    await slowly(p)
    const [clicked, whole, worst] = [[], [], []]
    for (let i = 0; i < 6; i++) {
      const t = await traced(c, p, () => p.run(`new Promise(done => { const at = performance.now(); let first; document.querySelector('[data-id="m${i}"]').click(); const look = () => { if (!first && document.querySelector('[data-message]')) first = performance.now() - at; if (document.querySelectorAll('[data-message]').length > 30) { const c = new MessageChannel(); c.port1.onmessage = () => done([first, performance.now() - at]); c.port2.postMessage(0) } else requestAnimationFrame(look) }; requestAnimationFrame(look) })`))
      clicked.push(t.value[0])
      whole.push(t.value[1])
      worst.push(t.worst)
      await p.key('Escape')
      await until('the list', () => p.run(`document.body.dataset.view === 'home'`))
      await sleep(150)
    }
    return { 'press to its newest': mid(clicked), 'press to all 50': mid(whole), 'longest task': mid(worst) }
  },
  async 'task: opened, and its answer is 100 KB'(d, c, { until }) {
    for (let i = 0; i < 4; i++) d.task({ id: `m${i}`, title: `Task ${i}`, state: 'done' }), d.say(`m${i}`, 'agent', answer(100_000, i))
    const p = await c.open('task.html?panel', [400, 900])
    await until('the tasks', async () => (await p.text('#list')).includes('Task 3'))
    await slowly(p)
    const [shown, worst] = [[], []]
    for (let i = 0; i < 4; i++) {
      const t = await traced(c, p, () => p.run(`new Promise(done => { const at = performance.now(); document.querySelector('[data-id="m${i}"]').click(); const look = () => { if (document.querySelector('[data-message]')) { const c = new MessageChannel(); c.port1.onmessage = () => done(performance.now() - at); c.port2.postMessage(0) } else requestAnimationFrame(look) }; requestAnimationFrame(look) })`))
      shown.push(t.value)
      worst.push(t.worst)
      await p.key('Escape')
      await until('the list', () => p.run(`document.body.dataset.view === 'home'`))
      await sleep(150)
    }
    return { 'press to its end': mid(shown), 'longest task': mid(worst) }
  },
  async 'talk: typing in one of 1,000 messages while it works'(d, c, { until }) {
    const t = d.task({ title: 'Long talk', state: 'working' })
    talk(d, t.id, 1000)
    const p = await c.open(`task.html?id=${t.id}&panel`, [400, 900])
    await until('the first', () => p.run(`document.querySelectorAll('[data-message]').length > 30`))
    // He reads back to its beginning.
    await until('all', () => p.run(`(talk.scrollTop = 0, document.querySelectorAll('[data-message], .steps li').length === 1000)`), 40_000)
    await p.run('talk.scrollTop = talk.scrollHeight')
    await sleep(400)
    await p.run(WATCH)
    await slowly(p)
    let on = true
    const work = (async () => { for (let i = 0; on; i++) { d.say(t.id, 'tool', words(6, i)); await sleep(150) } })()
    const got = await traced(c, p, () => letters(p, TYPED))
    on = false
    await work
    return report(got.value, got)
  },
  // As fast as a model writes, and as fast as one never does.
  'stream: typing while the last of 100 KB come in': (d, c, h) => last(d, c, h, 40),
  'stream: the same at 10 KB a second': (d, c, h) => last(d, c, h, 500),
  async 'stream: in a wide window, 2,000 tasks beside it'(d, c, { until }) {
    const t = d.task({ title: 'Long answer', state: 'working' })
    let text = answer(20_000)
    const m = d.say(t.id, 'agent', text, { state: 'partial' })
    const p = await c.open(`task.html?id=${t.id}`, [1300, 900])
    await until('what is there', async () => (await p.all('.said.agent')).length > 10_000)
    many(d, 2000)
    await until('the tasks', async () => (await p.all('#list')).includes('Task 5 '))
    await sleep(500)
    await p.run(WATCH)
    await slowly(p)
    const got = await traced(c, p, async () => {
      const s = (async () => { for (let i = 0; i < 30; i++) { const add = words(12, i) + (i % 5 ? ' ' : '\n\n'); text += add; d.live(t.id, m.id, add); await sleep(50) } })()
      const keys = await letters(p, TYPED)
      await s
      return keys
    })
    return report(got.value, got)
  },
  async 'stream: 90 KB of code in one block'(d, c, { until }) {
    const t = d.task({ title: 'Code', state: 'working' })
    const code = i => `  const row${i} = await read(${i}, { of: 'the list' }) // ${words(5, i)}\n`
    let text = '```js\n' + Array.from({ length: 1150 }, (_, i) => code(i)).join('')
    const m = d.say(t.id, 'agent', text, { state: 'partial' })
    const p = await c.open(`task.html?id=${t.id}&panel`, [400, 900])
    await until('what is there', async () => (await p.all('.said.agent')).length > 40_000)
    await p.run(WATCH)
    await slowly(p)
    const got = await traced(c, p, async () => {
      const s = (async () => { for (let i = 0; i < 30; i++) { const add = code(i) + code(i + 1); text += add; d.live(t.id, m.id, add); await sleep(50) } })()
      const keys = await letters(p, TYPED)
      await s
      return keys
    })
    return report(got.value, got)
  },
  async 'stream: one paragraph and one table without an end'(d, c, { until }) {
    const t = d.task({ title: 'Ugly answer', state: 'working' })
    let text = words(4000) + '\n\n| a | b |\n| - | - |\n' + Array.from({ length: 700 }, (_, i) => `| ${words(4, i)} | ${i} |`).join('\n') + '\n'
    const m = d.say(t.id, 'agent', text, { state: 'partial' })
    const p = await c.open(`task.html?id=${t.id}&panel`, [400, 900])
    await until('what is there', () => p.run(`document.querySelectorAll('td').length > 1000`))
    await p.run(WATCH)
    await slowly(p)
    const got = await traced(c, p, async () => {
      const s = (async () => { for (let i = 0; i < 30; i++) { const add = `| ${words(4, i)} | ${i} |\n`; text += add; d.live(t.id, m.id, add); await sleep(50) } })()
      const keys = await letters(p, TYPED)
      await s
      return keys
    })
    return report(got.value, got)
  },
  async 'find: typing with 2,000 tasks'(d, c, { until }) {
    const p = await c.open('task.html?panel', [400, 900])
    await until('on', () => p.run(`!document.querySelector('.go').disabled`))
    many(d, 2000)
    await until('the tasks', async () => (await p.text('#list')).includes('Task 5 '))
    await sleep(400)
    await p.run(WATCH)
    await p.key('Ctrl+k')
    await until('the rows', () => p.run(`document.querySelectorAll('#found .row').length > 10`))
    await slowly(p)
    const got = await traced(c, p, () => letters(p, 'price near mon', 90))
    return report(got.value, got)
  },
  // Not slowed: what all of Chrome spends, also in the tabs.
  async 'tabs: 30 pages open while he types and six work'(d, c, { until }) {
    const all = createServer((_, to) => to.setHeader('Content-Type', 'text/html').end('<title>A page</title><p>Words'))
    await new Promise(done => all.listen(0, done))
    try {
      for (let i = 0; i < 30; i++) await c.tab(`http://127.0.0.${i + 1}:${all.address().port}/`)
      const p = await c.open('task.html?panel', [400, 900])
      await until('on', () => p.run(`!document.querySelector('.go').disabled`))
      many(d, 2000)
      await until('the tasks', async () => (await p.text('#list')).includes('Task 5 '))
      await sleep(6000)
      const still = spent(c.p.pid)
      await sleep(2000)
      const idle = (spent(c.p.pid) - still) / 2
      const before = spent(c.p.pid)
      const from = Date.now()
      for (let i = 0; i < 40; i++) { d.task({ id: `m${i % 6}`, line: words(8, i), changed: now() }); await p.key('abcdefgh '[i % 9]); await sleep(75) }
      return { 'processor, ms a second': (spent(c.p.pid) - before) / ((Date.now() - from) / 1000), 'the same, idle': idle }
    } finally {
      all.closeAllConnections()
      all.close()
    }
  },
  async 'hidden: a panel nobody sees while six work'(d, c, { until }) {
    const p = await c.open('task.html?panel', [400, 900])
    await until('on', () => p.run(`!document.querySelector('.go').disabled`))
    many(d, 2000)
    await until('the tasks', async () => (await p.text('#list')).includes('Task 5 '))
    await c.tab('data:text/html,<title>Over it</title>')
    await until('it is hidden', () => p.run(`document.visibilityState === 'hidden'`))
    await sleep(500)
    await slowly(p)
    const t = await traced(c, p, async () => { for (let i = 0; i < 40; i++) { d.task({ id: `m${i % 6}`, line: words(8, i), changed: now() }); await sleep(100) } })
    return { 'busy in 4 s': t.busy, 'longest task': t.worst }
  },
}

/** Processor time of a program and all it started, in ms. */
function spent(pid) {
  const all = readdirSync('/proc').filter(n => /^\d+$/.test(n)).flatMap(n => { try { const f = readFileSync(`/proc/${n}/stat`, 'utf8').split(') ')[1].split(' '); return [{ pid: +n, parent: +f[1], ms: (+f[11] + +f[12]) * 10 }] } catch { return [] } })
  const ours = new Set([pid])
  for (let n = 0; n !== ours.size; ) { n = ours.size; for (const p of all) if (ours.has(p.parent)) ours.add(p.pid) }
  return all.filter(p => ours.has(p.pid)).reduce((n, p) => n + p.ms, 0)
}

const wanted = Object.entries(cases).filter(([name]) => !args.length || args.some(a => name.includes(a)))
let failed = 0
for (const [name, f] of wanted) {
  const got = sides.map(() => [])
  for (let r = 0; r < rounds; r++) for (const [i, [, root]] of sides.entries()) {
    const { Chrome, until } = await import(join(root, 'tests/panel.chrome.mjs'))
    const home = mkdtempSync(join(tmpdir(), 'bl-speed-'))
    const d = new Fake(home)
    await d.open()
    const c = await Chrome.start({ home, size: '900,950', bin: process.env.BLOODLINE || join(here, 'target/debug/bloodline') })
    try {
      got[i].push(await f(d, c, { until }))
    } catch (e) {
      failed++
      console.log(`FAIL ${name}: ${e.message}`)
    } finally {
      await c.close().catch(() => {})
      await d.close()
      rmSync(home, { recursive: true, force: true })
    }
  }
  console.log(name)
  for (const what of Object.keys(got.flat()[0] || {})) console.log(`  ${what.padEnd(24)}${sides.map(([side], i) => `${side.padStart(5)} ${mid(got[i].map(x => x[what]))?.toFixed(what.includes('jumps') ? 3 : 1).padStart(8)}  (${got[i].map(x => x[what].toFixed(what.includes('jumps') ? 3 : 0)).join(' ')})`).join('   ')}`)
}
process.exit(failed ? 1 : 0)
