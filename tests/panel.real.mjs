// What the tests of the panel against the real daemon share: a daemon in a home of its own, helpers to press and to look, and `run`.
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { connect } from 'node:net'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { DatabaseSync } from 'node:sqlite'
import { Chrome, root, sleep, until } from './panel.chrome.mjs'

export const bin = process.env.BLOODLINE || join(root, 'target/debug/bloodline')
export const now = () => Date.now() / 1000
/** The daemon of this test, asked as any front end asks it. */
export class Daemon {
  constructor(home) {
    this.home = home
  }
  env() {
    return { ...process.env, HOME: this.home, BLOODLINE_HOME: this.home }
  }
  run(...words) {
    return execFileSync(bin, words, { env: this.env(), encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] })
  }
  async start() {
    this.run('ws', 'task.list')
    this.link = connect(join(this.home, 'bloodline.front'))
    this.last = 0
    this.waiting = new Map()
    let text = ''
    this.link.setEncoding('utf8').on('error', () => {}).on('data', d => {
      text += d
      for (let i; (i = text.indexOf('\n')) >= 0; ) {
        const m = JSON.parse(text.slice(0, i))
        text = text.slice(i + 1)
        const [ok, fail] = this.waiting.get(m.id)
        this.waiting.delete(m.id)
        m.error ? fail(Object.assign(new Error(m.error.message), m.error)) : ok(m.ok)
      }
    })
  }
  call(op, arg = {}) {
    return new Promise((ok, fail) => {
      this.waiting.set(++this.last, [ok, fail])
      this.link.write(JSON.stringify({ id: this.last, op, arg }) + '\n')
    })
  }
  sql(text, ...with_) {
    const db = new DatabaseSync(join(this.home, 'workspace.db'))
    db.exec('PRAGMA busy_timeout = 5000')
    try {
      return /^select/i.test(text) ? db.prepare(text).all(...with_) : db.prepare(text).run(...with_)
    } finally {
      db.close()
    }
  }
  receipt(id, state, request, { made = now(), source = 'thread:x', status = null, answer = 'a-' + id, task = null } = {}) {
    this.sql('INSERT INTO receipt(id,answer,task,source,made,request,state,status,ended) VALUES(?,?,?,?,?,?,?,?,?)', id, answer, task, source, made, JSON.stringify(request), state, status, made + 1)
  }
  /** kill -9, as when the machine loses power. */
  kill() {
    this.link.destroy()
    process.kill(JSON.parse(this.run('status')).pid, 'SIGKILL')
  }
  stop() {
    this.link?.destroy()
    this.run('stop', '--force')
  }
}
const tests = []
export const test = (name, f, how = {}) => tests.push({ name, f, how })
const marks = []
export const measured = (what, value) => marks.push(`${what}: ${value}`)
/** Waits for words in a page. */
export const has = (p, words, where = '#talk') => until(words, async () => {
  const text = (await p.text(where)) || ''
  if (!text.includes(words)) throw new Error(`it says: ${text.slice(0, 600)}`)
  return true
})
export const lacks = (p, words, where = '#talk') => until(`no ${words}`, async () => !((await p.text(where)) || '').includes(words))
/** Presses what says `words`, inside `where`, with the mouse. */
export async function push(p, words, where = '#talk') {
  const spot = await until(`something to press: ${words}`, () => p.run(`(async () => {
    const e = [...document.querySelectorAll(${JSON.stringify(where)} + ' :is(button, summary, label, a)')].find(e => e.checkVisibility() && e.textContent.trim() === ${JSON.stringify(words)})
    if (!e) return
    // Rows get their real height only when they come into view.
    let r, y
    do {
      y = r?.y
      e.scrollIntoView({ block: 'center' })
      await new Promise(done => setTimeout(done, 30))
      if (!e.isConnected) return
      r = e.getBoundingClientRect()
    } while (y !== r.y)
    return [r.x + Math.min(r.width / 2, 40), r.y + r.height / 2]
  })()`))
  for (const type of ['mousePressed', 'mouseReleased']) await p.cdp('Input.dispatchMouseEvent', { type, x: spot[0], y: spot[1], button: 'left', clickCount: 1 })
}
export const sum = p => p.text('.sum')
export const shots = process.env.SHOTS
export async function look(c, path, name, before = async () => {}) {
  if (!shots) return
  for (const width of [360, 1200])
    for (const scheme of ['light', 'dark']) {
      const p = await c.open(path, [width, 900])
      await p.look(['prefers-color-scheme', scheme])
      await until('the page', async () => await sum(p))
      await before(p)
      await sleep(150)
      const height = await p.run(`talk.scrollHeight - talk.clientHeight + innerHeight`)
      await p.size(width, Math.min(height, 3000))
      await sleep(150)
      await p.shot(join(shots, `${name}-${width}-${scheme}.png`))
      await p.close()
    }
}
/** Nothing without a name, nothing too pale to read, nothing wider than the panel. */
export async function sound(p) {
  const { nodes } = await p.cdp('Accessibility.getFullAXTree')
  const bare = nodes.filter(n => !n.ignored && /^(button|link|textbox|searchbox|combobox|listbox|checkbox|dialog)$/.test(n.role?.value) && !n.name?.value)
  assert.deepEqual(bare.map(n => n.role.value), [])
  const weak = await p.run(`(() => {
    const c = document.createElement('canvas').getContext('2d', { willReadFrequently: true })
    const rgb = x => { c.clearRect(0, 0, 1, 1); c.fillStyle = x; c.fillRect(0, 0, 1, 1); return [...c.getImageData(0, 0, 1, 1).data] }
    const lum = ([r, g, b]) => [r, g, b].map(v => (v /= 255) <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4).reduce((s, v, i) => s + v * [0.2126, 0.7152, 0.0722][i], 0)
    const out = []
    for (const e of document.querySelectorAll('#talk *')) {
      if (!e.checkVisibility() || e.closest('[aria-disabled=true]') || ![...e.childNodes].some(n => n.nodeType === 3 && n.data.trim())) continue
      let b = e, back
      while (b && !(back = rgb(getComputedStyle(b).backgroundColor))[3]) b = b.parentElement
      const [x, y] = [lum(rgb(getComputedStyle(e).color)), lum(back || [255, 255, 255])]
      const ratio = (Math.max(x, y) + 0.05) / (Math.min(x, y) + 0.05)
      if (ratio < 4.5) out.push(e.className + ' ' + e.textContent.slice(0, 20) + ' ' + ratio.toFixed(2))
    }
    return out
  })()`)
  assert.deepEqual(weak, [])
  assert(await p.run(`talk.scrollWidth <= talk.clientWidth`), 'it is wider than the panel')
  assert.deepEqual(p.errors, [])
}

/** Runs those whose names have one of the words given, one after the other. */
export async function run() {
  const path = process.env.PATH
  const wanted = process.argv.slice(2)
  let failed = 0
  for (const { name, f, how } of tests.filter(t => !wanted.length || wanted.some(w => t.name.includes(w)))) {
    const home = mkdtempSync(join(tmpdir(), 'bl-real-'))
    const d = new Daemon(home)
    const at = Date.now()
    let c
    try {
      process.env.HOME = home // for the daemon that this Chrome starts
      delete process.env.XDG_CONFIG_HOME
      for (const [file, text] of Object.entries(how.bins || {})) {
        mkdirSync(join(home, '.local/bin'), { recursive: true })
        writeFileSync(join(home, '.local/bin', file), text, { mode: 0o700 })
      }
      process.env.PATH = `${join(home, '.local/bin')}:${path}`
      await d.start()
      c = await Chrome.start({ home, args: how.rules ? [await how.rules()].flat() : [] })
      const late = sleep(how.limit || 60_000).then(() => Promise.reject(new Error('It took too long.')))
      late.catch(() => {})
      await Promise.race([f(d, c), late])
      console.log(`ok   ${name} (${((Date.now() - at) / 1000).toFixed(1)} s)`)
    } catch (e) {
      failed++
      console.log(`FAIL ${name}\n     ${String(e.stack || e).split('\n').slice(0, 6).join('\n     ')}`)
    } finally {
      await c?.close().catch(() => {})
      try {
        d.stop()
      } catch {}
      rmSync(home, { recursive: true, force: true, maxRetries: 9, retryDelay: 100 })
    }
  }
  rmSync(join(root, 'ext/_metadata'), { recursive: true, force: true })
  for (const m of marks) console.log(`     ${m}`)
  process.exit(failed ? 1 : 0)
}
