// A real Chrome with the extension in it, over a private pipe. Chrome 159 ignores --load-extension.
import { execFileSync, spawn } from 'node:child_process'
import { cpSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'

export const root = join(import.meta.dirname, '..')
export const sleep = ms => new Promise(done => setTimeout(done, ms))
/** Waits until `f` gives something, and gives that. */
export async function until(what, f, ms = 8000) {
  const end = Date.now() + ms
  for (let last; ; await sleep(15)) {
    try {
      const got = await f()
      if (got) return got
      last = got
    } catch (e) {
      last = e.message
    }
    if (Date.now() > end) throw new Error(`Never came: ${what} (${last})`)
  }
}
export const display = process.env.DISPLAY || ':0'
/** Real keys, through the X server, so that Chrome's own shortcuts see them. */
export const press = (...keys) => execFileSync('xdotool', ['key', '--clearmodifiers', ...keys], { env: { ...process.env, DISPLAY: display } })

/** Which of several runs at the same time this is. Their windows cover each other and take each other's focus, so each page is told it has it. */
export const beside = { part: 0 }
let last = 0 // of all requests, because a test may put one Chrome in the place of another
export class Chrome {
  static async start({ home = mkdtempSync(join(tmpdir(), 'bl-panel-')), host = true, args = [], size = '1300,900', bin = process.env.BLOODLINE || join(root, 'target/debug/bloodline') } = {}) {
    const c = new Chrome()
    c.home = home
    c.bin = bin
    c.dir = join(home, 'chrome')
    mkdirSync(join(c.dir, 'NativeMessagingHosts'), { recursive: true })
    // Chrome writes into the folder it loads, and two of them at once refuse each other's files.
    c.ext = join(home, 'ext')
    cpSync(join(root, 'ext'), c.ext, { recursive: true, filter: f => !f.endsWith('_metadata') })
    c.host(host ? bin : null)
    c.run([`--window-size=${size}`, ...args])
    const load = () => c.send('Extensions.loadUnpacked', { path: c.ext })
    // Several Chromes that start at once now and then fail on the list of rules, for no fault of ours.
    const { id } = await load().catch(e => (/Internal error/.test(e.message) ? sleep(500).then(load) : Promise.reject(e)))
    c.id = id
    c.worker = await c.attach(t => t.type === 'service_worker' && t.url.includes(id))
    await until('the worker', () => c.worker.run('!!globalThis.chrome?.tabGroups'))
    return c
  }
  /** Where Chrome looks for the program behind "io.bloodline". Null takes it away. */
  host(bin) {
    const file = join(this.dir, 'NativeMessagingHosts/io.bloodline.json')
    if (!bin) return rmSync(file, { force: true })
    writeFileSync(file, JSON.stringify({ name: 'io.bloodline', description: 'bloodline', path: bin, type: 'stdio', allowed_origins: ['chrome-extension://opocjdfdcklncfmgjejejadimdfigcac/'] }))
  }
  run(args) {
    const p = (this.p = spawn(process.env.CHROME || 'google-chrome', ['--remote-debugging-pipe', '--enable-unsafe-extension-debugging', `--user-data-dir=${this.dir}`, '--no-first-run', '--no-default-browser-check', `--window-position=${10 + (beside.part || 0) * 90},10`, ...(beside.part ? ['--disable-backgrounding-occluded-windows', '--disable-renderer-backgrounding'] : []), '--force-device-scale-factor=1', '--password-store=basic', ...args, 'about:blank'], {
      env: { ...process.env, DISPLAY: display, BLOODLINE_HOME: this.home }, stdio: ['ignore', 'ignore', 'ignore', 'pipe', 'pipe'],
    }))
    this.waiting = new Map()
    this.heard = new Set()
    let text = ''
    p.stdio[3].on('error', () => {})
    p.stdio[4].setEncoding('utf8').on('data', d => {
      text += d
      for (let i; (i = text.indexOf('\0')) >= 0; ) {
        const m = JSON.parse(text.slice(0, i))
        text = text.slice(i + 1)
        if (!m.id) this.heard.forEach(f => f(m))
        else {
          const [ok, fail] = this.waiting.get(m.id)
          this.waiting.delete(m.id)
          m.error ? fail(new Error(m.error.message)) : ok(m.result)
        }
      }
    })
    this.gone = new Promise(done => p.on('exit', done))
    const waiting = this.waiting
    this.gone.then(code => waiting.forEach(([, fail]) => fail(new Error(`Chrome ended with ${code ?? p.signalCode}`))))
  }
  send(method, params = {}, sessionId) {
    return new Promise((ok, fail) => {
      const id = ++last
      this.waiting.set(id, [ok, fail])
      this.p.stdio[3].write(JSON.stringify({ id, method, params, sessionId }) + '\0')
    })
  }
  async targets() {
    return (await this.send('Target.getTargets', { filter: [{}] })).targetInfos
  }
  async attach(test) {
    const t = await until(`a target like ${test}`, async () => (await this.targets()).find(test))
    const { sessionId } = await this.send('Target.attachToTarget', { targetId: t.targetId, flatten: true })
    const p = new Page(this, sessionId, t.targetId)
    this.heard.add(m => m.sessionId === sessionId && m.method === 'Runtime.exceptionThrown' && p.errors.push(m.params.exceptionDetails.exception?.description || m.params.exceptionDetails.text))
    this.heard.add(m => m.sessionId === sessionId && m.method === 'Log.entryAdded' && m.params.entry.level === 'error' && p.errors.push(m.params.entry.text))
    await p.cdp('Runtime.enable')
    if (t.type === 'service_worker') return p
    await p.cdp('Page.enable')
    if (beside.part) await p.cdp('Emulation.setFocusEmulationEnabled', { enabled: true }).catch(() => {})
    await p.cdp('Log.enable')
    return p
  }
  url(path) {
    return `chrome-extension://${this.id}/${path}`
  }
  /** One of our pages in a tab of its own. With a size it is shown at that size. */
  async open(path, size) {
    const { targetId } = await this.send('Target.createTarget', { url: this.url(path) })
    const p = await this.attach(t => t.targetId === targetId)
    if (size) await p.size(...size)
    await until('the page', () => p.run('document.readyState === "complete"'))
    return p
  }
  async tab(url) {
    const { targetId } = await this.send('Target.createTarget', { url })
    const p = await this.attach(t => t.targetId === targetId)
    // A new tab is a finished blank page first.
    await until(url, () => p.run(`document.readyState === "complete" && (location.href !== 'about:blank' || ${url === 'about:blank'})`))
    // Chrome drops clicks that come before a page has drawn anything.
    await p.run('Promise.race([new Promise(done => requestAnimationFrame(() => requestAnimationFrame(done))), new Promise(done => setTimeout(done, 1000))])')
    return p
  }
  /** Gives a command a shortcut, as he would on chrome://extensions/shortcuts. */
  async shortcut(name, keys) {
    const p = await this.tab('chrome://extensions/shortcuts')
    await p.run(`chrome.developerPrivate.updateExtensionCommand({ extensionId: '${this.id}', commandName: '${name}', keybinding: '${keys}' })`)
    await p.close()
  }
  kill() {
    this.p.kill('SIGKILL')
    return this.gone
  }
  async close() {
    const { p, gone } = this // a test may have put another Chrome in the place of this one when the time is up
    const late = setTimeout(() => p.kill('SIGKILL'), 5000)
    this.send('Browser.close').catch(() => {})
    await gone
    clearTimeout(late)
  }
}

const KEYS = { Enter: [13, '\r'], Escape: [27], Backspace: [8], Tab: [9], ArrowUp: [38], ArrowDown: [40], ArrowLeft: [37], ArrowRight: [39], Home: [36], End: [35], PageUp: [33], PageDown: [34], ' ': [32, ' '], '.': [190, '.'] }
export class Page {
  errors = []
  constructor(chrome, session, target) {
    Object.assign(this, { chrome, session, target })
  }
  cdp(method, params) {
    return this.chrome.send(method, params, this.session)
  }
  async run(expression) {
    const asked = this.cdp('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true, userGesture: true })
    const r = await Promise.race([asked, sleep(15_000)])
    if (!r) throw new Error(`No answer from the ${this.target === this.chrome.worker?.target ? 'worker' : 'page'} to: ${expression.slice(0, 200)}`)
    if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description || r.exceptionDetails.text)
    return r.result.value
  }
  size(width, height) {
    return this.cdp('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile: false })
  }
  look(...features) {
    return this.cdp('Emulation.setEmulatedMedia', { features: features.map(f => ({ name: f[0], value: f[1] })) })
  }
  /** "Ctrl+Shift+Enter", "y", … as the page gets it from Chrome. */
  async key(name, { repeat = false, hold = false } = {}) {
    const parts = name.split('+')
    const key = parts.pop()
    const modifiers = parts.reduce((n, m) => n | { Alt: 1, Ctrl: 2, Meta: 4, Shift: 8 }[m], 0)
    const [code, text] = KEYS[key] || [/^\w$/.test(key) ? key.toUpperCase().charCodeAt(0) : 0, key]
    const event = { key, windowsVirtualKeyCode: code, modifiers, code: KEYS[key] ? key : `Key${key.toUpperCase()}` }
    await this.cdp('Input.dispatchKeyEvent', { type: text && !(modifiers & 7) ? 'keyDown' : 'rawKeyDown', ...event, ...(text && !(modifiers & 7) ? { text } : {}), autoRepeat: repeat })
    if (!hold) await this.cdp('Input.dispatchKeyEvent', { type: 'keyUp', ...event })
  }
  async type(text) {
    for (const c of text) await this.key(c)
  }
  insert(text) {
    return this.cdp('Input.insertText', { text })
  }
  click(selector, how) {
    return this.press(selector, `document.querySelector(${JSON.stringify(selector)})`, how)
  }
  /** Clicks what `find` gives in the page, looked for anew each time: a row may be drawn again while he aims. */
  async press(what, find, { button = 'left', modifiers = 0 } = {}) {
    const where = () => until(what, () => this.run(`(() => { const e = ${find}; if (!e) return; e.scrollIntoView({ block: 'nearest' }); const r = e.getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2] })()`))
    // A person aims at what stands still.
    let at = await where()
    for (let last; String(last) !== String(at); ) {
      last = at
      await this.run('new Promise(r => setTimeout(r, 32))')
      at = await where()
    }
    for (const type of ['mousePressed', 'mouseReleased']) await this.cdp('Input.dispatchMouseEvent', { type, x: at[0], y: at[1], button, modifiers, clickCount: 1 })
  }
  /** Loads the page again, or `address` in its place, and waits until the old one is gone. */
  async reload(address = '') {
    await this.run(`window.old = true; history.pushState(null, '', ${JSON.stringify(address)}); location.reload()`)
    await until('the new page', () => this.run('!window.old && document.readyState === "complete"'))
  }
  text(selector = 'body') {
    return this.run(`(() => { const e = document.querySelector(${JSON.stringify(selector)}); return e?.checkVisibility() ? e.innerText : null })()`)
  }
  /** With what is scrolled out of sight, which Chrome leaves out of innerText. */
  all(selector) {
    return this.run(`document.querySelector(${JSON.stringify(selector)})?.textContent ?? ''`)
  }
  async shot(file) {
    const { data } = await this.cdp('Page.captureScreenshot', { format: 'png' })
    mkdirSync(join(file, '..'), { recursive: true })
    writeFileSync(file, Buffer.from(data, 'base64'))
  }
  close() {
    return this.chrome.send('Target.closeTarget', { targetId: this.target }).catch(() => {})
  }
}
