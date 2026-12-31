// Loads the pages of calm-pages.txt in real Chrome with the extension in `EXT`, and writes down what came: requests, bytes, times,
// the text that can be read, and pictures of the top and of further down.   node tests/calm-pages.mjs OUT [part of an address]
// PAGES is another list, MORE=16 the next 16 that aren't in OUT yet. SHARD=0/4 to 3/4 are four quarters to run side by side. Times count only from a run that is alone.
import { existsSync, mkdirSync, rmSync, readFileSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { beside, Chrome, sleep } from './panel.chrome.mjs'

const [out, part = ''] = process.argv.slice(2)
const [mine, of] = (process.env.SHARD || '0/1').split('/').map(Number)
beside.part = mine
const name = url => url.replace(/^https?:\/\/(www\.)?/, '').replace(/[^\w.]+/g, '_').replace(/_$/, '').slice(0, 60)
const more = +process.env.MORE || Infinity
const pages = readFileSync(process.env.PAGES || join(import.meta.dirname, 'calm-pages.txt'), 'utf8').split('\n').filter(u => u && u.includes(part) && !(more < Infinity && existsSync(join(out, name(u) + '.json')))).slice(0, more).filter((_, i) => i % of === mine)
mkdirSync(out, { recursive: true })

const c = await Chrome.start({ host: false, size: '1300,900', args: (process.env.CHROME_ARGS || '').split(' ').filter(Boolean) })
await sleep(1500) // the extension settles
for (const url of pages) {
  const all = new Map()
  const errors = []
  let bytes = 0
  const { targetId } = await c.send('Target.createTarget', { url: 'about:blank' })
  const p = await c.attach(t => t.targetId === targetId)
  const ours = new Set([p.session])
  const watch = async s => {
    await c.send('Network.enable', {}, s).catch(() => {})
    await c.send('Target.setAutoAttach', { autoAttach: true, waitForDebuggerOnStart: true, flatten: true }, s).catch(() => {})
    await c.send('Runtime.runIfWaitingForDebugger', {}, s).catch(() => {})
  }
  const hear = m => {
    if (!ours.has(m.sessionId)) return
    if (m.method === 'Target.attachedToTarget') ours.add(m.params.sessionId), watch(m.params.sessionId)
    const e = m.params
    if (m.method === 'Network.requestWillBeSent' && !e.request.url.startsWith('data:')) all.set(e.requestId, { url: e.request.url, type: e.type, from: e.documentURL, method: e.request.method })
    if (m.method === 'Network.loadingFinished') bytes += e.encodedDataLength
    if (m.method === 'Network.loadingFailed' && all.has(e.requestId)) all.get(e.requestId).failed = e.blockedReason || e.errorText
    if (m.method === 'Runtime.exceptionThrown') errors.push((e.exceptionDetails.exception?.description || e.exceptionDetails.text).split('\n')[0])
  }
  c.heard.add(hear)
  const got = { url }
  try {
    await c.send('Network.clearBrowserCookies', {}, p.session)
    await c.send('Network.clearBrowserCache', {}, p.session)
    await watch(p.session)
    const start = Date.now(), lap = w => process.env.LAP && console.log(w, Date.now() - start)
    await Promise.race([p.cdp('Page.navigate', { url }), sleep(20_000)])
    lap('gone')
    const ready = () => p.run('document.readyState').catch(() => '')
    while (Date.now() - start < 25_000 && (await ready()) !== 'complete') await sleep(50)
    lap('ready')
    await sleep(3500)
    const look = () => p.run(`(() => {
      const words = document.body?.innerText.replace(/\\s+/g, ' ').trim() || ''
      const t = performance.getEntriesByType('navigation')[0] || {}
      const seen = e => e.checkVisibility({ visibilityProperty: true, opacityProperty: true })
      return { title: document.title, at: location.href, load: Math.round(t.loadEventEnd || 0), dom: Math.round(t.domContentLoadedEventEnd || 0), text: words,
        links: [...document.links].filter(seen).length, images: [...document.images].filter(i => i.naturalWidth > 1 && seen(i)).length,
        height: document.documentElement.scrollHeight, locked: /hidden|clip/.test(getComputedStyle(document.documentElement).overflowY + (document.body ? getComputedStyle(document.body).overflowY : '')),
        dom_nodes: document.getElementsByTagName('*').length,
        covered: (() => { const e = document.elementFromPoint(innerWidth / 2, innerHeight / 2); for (let x = e; x; x = x.parentElement) if (getComputedStyle(x).position === 'fixed') return x.tagName + '.' + String(x.className).slice(0, 60) + '#' + x.id; return '' })(),
        fixed: Math.round([...document.querySelectorAll('body *')].filter(e => /fixed|sticky/.test(getComputedStyle(e).position) && seen(e)).reduce((n, e) => { const r = e.getBoundingClientRect(); return n + Math.max(0, Math.min(r.right, innerWidth) - Math.max(r.left, 0)) * Math.max(0, Math.min(r.bottom, innerHeight) - Math.max(r.top, 0)) }, 0) / innerWidth / innerHeight * 100),
        calm: [...document.querySelectorAll('[data-calm]')].map(e => e.getAttribute('data-calm') + ' ' + e.tagName + '.' + String(e.className).slice(0, 40) + '#' + e.id), playing: [...document.querySelectorAll('video')].filter(v => !v.paused).length }
    })()`)
    Object.assign(got, await look())
    await p.shot(join(out, name(url) + '.1.png'))
    await p.cdp('Input.dispatchMouseEvent', { type: 'mouseWheel', x: 640, y: 500, deltaX: 0, deltaY: 1400 })
    lap('shot')
    await sleep(1200)
    got.scrolled = await p.run('Math.round(scrollY)')
    got.after = await look()
    delete got.after.text
    await p.shot(join(out, name(url) + '.2.png'))
  } catch (e) {
    got.error = e.message
  }
  c.heard.delete(hear)
  Object.assign(got, { requests: all.size, sent: [...all.values()].filter(r => !r.failed).length, bytes, errors, all: [...all.values()] })
  writeFileSync(join(out, name(url) + '.json'), JSON.stringify(got))
  console.log([name(url), got.error || '', got.sent + '/' + got.requests, Math.round(bytes / 1024) + 'k', got.load + 'ms', (got.text || '').length + 'ch', got.covered || '', got.locked ? 'locked' : '', got.scrolled].join('\t'))
  await p.close()
}
await c.close()
rmSync(c.home, { recursive: true, force: true })
