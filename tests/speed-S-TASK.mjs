// tests/apart.sh env DISPLAY=:7 node tests/speed-S-TASK.mjs OLD_BINARY [NEW_BINARY]
// Actual panel, native host and front. No accounts. A plan writes one word
// after a whitespace delta and waits for us to see it before finishing.
import { Chrome, beside, until } from './panel.chrome.mjs'
import { execFileSync } from 'node:child_process'
import { closeSync, openSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { createServer } from 'node:http'
import { tmpdir } from 'node:os'
import assert from 'node:assert/strict'

const fixtures = readFileSync(new URL('engines.rs', import.meta.url), 'utf8')
// PAGES=1: attach a 5 MB tab on the first turn and one whose response
// never ends on the next. Check the prompt and emit a single complete word.
const pages = process.env.PAGES === '1' && createServer((req, res) => {
  const title = req.url.slice(1)
  res.setHeader('content-type', 'text/html')
  res.write('<title>' + title + '</title><p>Seasonal list: kumquat</p>')
  if (title !== 'unfinished') res.end('<pre>' + 'apple pear\n'.repeat(460000) + '</pre>')
})
if (pages) await new Promise(resolve => pages.listen(0, '127.0.0.1', resolve))
const rounds = +(process.env.N || 11)
async function start(binary, engine, index) {
  const home = mkdtempSync(join(tmpdir(), 'first-'))
  const bin = resolve(binary)
  const output = pages
    ? "assert 'kumquat' in q\n        q='Lime'\n        for ch in [q]:"
    : "q=' Lime'\n        for ch in [' ', 'Lime']:"
  const cli = fixtures.split('const ' + engine.toUpperCase() + ': &str = r#"')[1].split('"#;')[0]
    .replace('for ch in q:', output)
    .replace("if q.startswith('slow'): __import__('time').sleep(1.4)", "open(os.path.expanduser('~/finish')).readline()")
  writeFileSync(join(home, engine), '#!/usr/bin/python3\n' + cli, { mode: 0o700 })
  execFileSync('mkfifo', [join(home, 'finish')])
  const finish = openSync(join(home, 'finish'), 'r+')
  const env = { HOME: home, BLOODLINE_HOME: home, PATH: home + ':/usr/bin:/bin' }
  const run = (...args) => execFileSync(bin, args, { env })
  run('ws', 'engine.enable', JSON.stringify({ id: engine }))
  beside.part = index + 1
  const c = await Chrome.start({ home, bin })
  const titles = ['harvest', 'unfinished']
  if (pages) for (const title of titles) {
    const url = 'http://127.0.0.1:' + pages.address().port + '/' + title
    const { targetId } = await c.send('Target.createTarget', { url })
    const t = await c.attach(x => x.targetId === targetId)
    await until(title, () => t.run(`document.title === "${title}" && !!document.body?.innerText.includes('kumquat') && document.readyState ${title === 'harvest' ? '===' : '!=='} "complete"`))
  }
  const times = { new: [], continued: [] }
  return {
    async measure(i) {
      const p = await c.open('task.html', [380, 700])
      await until('the plan', async () => (await p.text('#model')) === (engine === 'claude' ? 'Claude Code' : 'Codex'))
      for (const [j, kind] of ['new', 'continued'].entries()) {
        await until('live tasks and composer', () => p.run("import('./panel/state.js').then(({S})=>S.live.tasks && !!document.querySelector('#foot .go:enabled'))"))
        await p.run('box.focus()')
        if (pages) {
          await p.insert('@' + titles[j])
          await until('tab', async () => (await p.text('.pop'))?.includes(titles[j]))
          await p.key('Enter')
          await until('attachment', async () => (await p.text('#chips'))?.includes(titles[j]))
        }
        await p.insert(j ? 'And the next one?' : 'Name a green fruit.')
        await p.run(`window.word = new Promise(done => addEventListener("keydown", () => {
          const start = performance.now()
          const observer = new MutationObserver(() => {
            const answer = document.querySelectorAll('.said.agent > div')[${j}]
            if (answer?.innerText.trim() !== 'Lime' || !answer.checkVisibility()) return
            observer.disconnect()
            requestAnimationFrame(() => done(performance.now()-start))
          })
          observer.observe(document.body,{subtree:true,childList:true,characterData:true})
        }, {once:true})) ; void 0`)
        await p.key('Enter')
        times[kind].push(await p.run('word').catch(async e => {
          console.error(await p.text(), await p.run('box.value'), p.errors)
          throw e
        }))
        if (!i && j && process.env.SHOTS) {
          for (const theme of ['dark', 'light']) {
            await p.look(['prefers-color-scheme', theme])
            await p.shot(join(process.env.SHOTS, `S-TASK-${engine}-${theme}.png`))
          }
        }
        writeFileSync(finish, 'finish\n')
        await until('done', async () => (await p.text('#talk .now'))?.includes('Done in'))
        assert.deepEqual(await p.run("[...document.querySelectorAll('.said.agent > div')].map(e=>e.innerText.trim())"), Array(j + 1).fill('Lime'))
        assert.deepEqual(p.errors, [])
      }
      await p.close()
    },
    async stop() {
      await c.close()
      closeSync(finish)
      run('stop', '--force')
      rmSync(home, { recursive: true, force: true })
      for (const [kind, numbers] of Object.entries(times)) {
        numbers.sort((a, b) => a - b)
        const q = f => numbers[Math.ceil(numbers.length * f) - 1]?.toFixed(1)
        console.log(engine, binary, kind, numbers.length, 'p50/p90 ms', q(.5), q(.9))
      }
    }
  }
}

for (const engine of ['claude', 'codex']) {
  const runs = []
  try {
    for (const bin of process.argv.slice(2)) runs.push(await start(bin, engine, runs.length))
    for (let i = 0; i < rounds; i++) for (const run of runs) await run.measure(i)
  } finally {
    for (const run of runs) await run.stop()
  }
}
process.exit(0)
