// Pages without clutter, in a real Chrome with the real daemon. Every name leads to one server here, which notes what arrives.
// `node tests/calm.mjs [part of a name]…`
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { createServer } from 'node:http'
import { sleep, until } from './panel.chrome.mjs'
import { has, push, run, shots, sound, test } from './panel.real.mjs'

const fixed = (at, more = '') => `style="position:fixed;${at};background:#fff;border:1px solid;padding:20px;${more}"`
const post = to => `onclick="fetch('/${to}',{method:'POST'})"`
const text = '<main><h1>The news</h1>' + '<p>Something happened today, and here is what we know about it so far.</p>'.repeat(60) + '</main>'
const COOKIE = (buttons, id = 'x7') => `<div id="${id}" ${fixed('left:0;right:0;bottom:0')}><p>We and our partners use cookies to follow you.</p>${buttons}</div>`
const ACCEPT = `<button ${post('accept')}>Accept all</button>`
const PAGES = {
  '/unknown': `<body style="overflow:hidden">${COOKIE(`${ACCEPT}<button ${post('reject')}>Reject all</button>`)}${text}`,
  '/known': `<body>${COOKIE(ACCEPT, 'onetrust-consent-sdk')}${text}<footer><a href="#" id="set">Cookie settings</a></footer>`,
  '/late': `<body>${text}<script>setTimeout(()=>{document.body.insertAdjacentHTML('beforeend',${JSON.stringify(COOKIE(ACCEPT))});document.querySelector('main').inert=true;document.body.style.overflow='hidden'},900)</script>`,
  '/letter': `<body>${text}<div id="letter" ${fixed('left:30%;top:30%;width:40%')}><h2>Join our newsletter</h2><input type="email"><button>Subscribe</button></div>`,
  '/app': `<body><div id="app" ${fixed('left:0;right:0;top:0')}>Read this in our app <a href="#">Open in app</a></div>${text}`,
  '/header': `<body style="margin:0"><div id="head" style="position:sticky;top:0;height:300px;background:#eee"><nav><a href="#">Home</a></nav></div>${text}`,
  '/beside': `<body style="margin:0 25%"><div id="nav" ${fixed('left:0;top:0;bottom:0;width:20%')}><nav><a href="#">Sessions</a><br><a href="#">Cookies</a><br><a href="#">Settings</a></nav></div><div id="side" style="position:sticky;top:0;float:right;width:200px;height:500px;margin-right:-220px"><h2>Hot questions</h2><a href="#">Which cookies does a login need?</a><br><a href="#">Options for a small server</a></div>${text}`,
  '/his': `<body>${text}<div id="login" ${fixed('left:5%;top:20%;width:25%')}><p>Sign in to go on. We use cookies.</p><input type="email"><input type="password"><button>Sign in</button></div>
    <div id="pay" ${fixed('right:5%;top:20%;width:25%')}><p>Subscribe to continue reading. Already a subscriber?</p><button>Subscribe</button></div>`,
  '/terms': `<body>${text}<div id="terms" ${fixed('left:5%;top:20%;width:25%')}><p>By continuing you agree to our Privacy Policy. Log in to go on.</p><button>Continue</button></div>${COOKIE(ACCEPT)}<a href="#" id="recipe" style="position:absolute;top:0;left:0">Best chocolate chip cookies</a>`,
  '/opened': `<body>${text}<button id="ask" style="position:absolute;top:0;left:0" onclick="document.body.insertAdjacentHTML('beforeend',document.querySelector('template').innerHTML)">Newsletter</button><template><div id="mine" ${fixed('left:30%;top:30%;width:40%')}><h2>Our newsletter</h2><input type="email"><button>Subscribe</button></div></template>`,
  '/veil': `<body style="position:fixed!important;width:100%;overflow:hidden!important"><div id="veil" style="position:fixed;inset:0;background:#0008"></div>${COOKIE(ACCEPT)}${text}`,
  '/sealed': `<body>${text}<my-cookie-consent id="sealed" ${fixed('left:0;top:30%;width:30%;height:300px')}></my-cookie-consent><script>document.querySelector('#sealed').attachShadow({mode:'closed'}).innerHTML='We use cookies <button>Accept</button>'</script>`,
  '/pay': `<body>${COOKIE(`${ACCEPT}<button ${post('reject-and-pay')}>Reject and pay</button>`)}${text}`,
  '/framed': `<body><div id="sp_message_container_1" ${fixed('left:20%;top:20%;width:60%;height:50%')}><iframe src="http://cmp.example/question"></iframe></div>${text}`,
  '/question': `<body><p>We use cookies.</p>${ACCEPT}<button ${post('reject')}>Reject all</button>`,
  '/ads': `<body>${text}<script>window.broken=[];document.addEventListener('securitypolicyviolation',e=>broken.push(e.violatedDirective))</script><div class="ad-banner" id="banner">BUY NOW</div><div class="ad-slot" id="gap" style="height:250px"></div><script src="http://securepubads.g.doubleclick.net/tag/js/gpt.js"></script><script src="http://js.hcaptcha.com/1/api.js"></script><img src="http://ib.adnxs.com/seen.gif">`,
  '/wall': `<body>${text}<template><div id="wall" ${fixed('left:0;top:0;width:100%;height:100%')}>Please turn off your ad blocker <button>I have</button></div></template><script src="http://securepubads.g.doubleclick.net/tag/js/gpt.js" onerror="document.body.insertAdjacentHTML('beforeend',document.querySelector('template').innerHTML)"></script>`,
  '/films': `<body>${text}<div style="position:absolute;top:0;left:0"><video id="film" src="/film.webm" muted autoplay></video><video id="loop" src="/film.webm" muted autoplay loop></video><video id="mute" src="/mute.webm" muted autoplay></video></div><video id="peek" src="/film.webm" muted style="position:absolute;top:400px;left:0;width:200px;height:120px;background:#888" onmouseenter="this.play()"></video>`,
  '/form': `<body>${COOKIE(ACCEPT)}${text}<input id="name" style="position:absolute;top:0;left:0">`,
}
let site
/** What reached the server since the last time this was asked. */
let log = []
const arrived = () => log.splice(0)
const rules = async () => {
  site ??= await new Promise(ok => {
    const s = createServer((q, r) => {
      log.push(`${q.method} ${q.headers.host.split(':')[0]}${q.url}`)
      if (/webm$/.test(q.url)) return r.writeHead(200, { 'Content-Type': 'video/webm' }).end(readFileSync(new URL('./calm' + q.url, import.meta.url)))
      r.writeHead(200, { 'Content-Type': /\.js$/.test(q.url) ? 'text/javascript' : 'text/html', ...(q.url === '/unknown' && { 'Content-Security-Policy': "style-src 'unsafe-inline'; default-src 'self'; script-src 'unsafe-inline'" }), ...(q.url === '/ads' && { 'Content-Security-Policy': "style-src 'none'; script-src 'unsafe-inline' http:; style-src-attr 'unsafe-inline'" }) }).end(PAGES[q.url] ? '<!doctype html><title>News</title>' + PAGES[q.url] : '')
    }).listen(0, '127.0.0.1', () => ok(s))
  })
  site.unref()
  return `--host-resolver-rules=MAP *.example:80 127.0.0.1:${site.address().port},MAP *.net:80 127.0.0.1:${site.address().port},MAP *.com:80 127.0.0.1:${site.address().port}`
}
const how = { rules, limit: 50_000 }
const settled = c => until('the scripts to be in place', () => c.worker.run(`chrome.scripting.getRegisteredContentScripts().then(all => all.some(s => s.id === 'calm-off'))`))
const shown = (p, css) => p.run(`!!document.querySelector('${css}')?.checkVisibility()`)
const gone = (p, css) => until(`${css} hidden`, async () => (await p.run(`!!document.querySelector('${css}')`)) && !(await shown(p, css)))
const scrolls = p => until('it scrolls', () => p.run(`(scrollTo(0, 300), scrollY > 200)`))
const stays = async (p, css) => (await sleep(2500), assert(await shown(p, css), `${css} was taken away`))
const calm = c => c.worker.run(`chrome.storage.local.get('calm').then(x => x.calm || {})`)

test('hides what lies over a page, and leaves what is his', async (d, c) => {
  await settled(c)
  const all = ['unknown', 'known', 'late', 'letter', 'app', 'header', 'beside', 'his', 'terms', 'opened', 'pay', 'veil', 'sealed']
  const tabs = {}
  for (const name of all) tabs[name] = await c.tab(`http://news.example/${name}`)
  const front = p => c.send('Target.activateTarget', { targetId: p.target })
  const see = async (name, css) => (await front(tabs[name]), await gone(tabs[name], css))
  await see('unknown', '#x7')
  await scrolls(tabs.unknown)
  await see('late', '#x7')
  await scrolls(tabs.late)
  await until('open to readers again', () => tabs.late.run(`!document.querySelector('main').inert`))
  await see('letter', '#letter')
  await see('app', '#app')
  await see('pay', '#x7')
  await see('veil', '#x7')
  await see('veil', '#veil')
  await scrolls(tabs.veil)
  await see('sealed', '#sealed')
  await front(tabs.header)
  await tabs.header.cdp('Input.dispatchMouseEvent', { type: 'mouseWheel', x: 600, y: 600, deltaX: 0, deltaY: 900 })
  await until('the header goes with the page', () => tabs.header.run(`document.querySelector('#head').getBoundingClientRect().bottom < 0`))
  // What he may have to answer himself.
  await front(tabs.beside)
  await stays(tabs.beside, '#nav')
  assert(await shown(tabs.beside, '#side'), 'a column beside the text is part of the page')
  await front(tabs.his)
  await stays(tabs.his, '#login')
  assert(await shown(tabs.his, '#pay'), 'a request to pay is not ours to hide')
  await see('terms', '#x7')
  await tabs.terms.click('#recipe')
  await stays(tabs.terms, '#terms')
  assert(!(await shown(tabs.terms, '#x7')), 'a recipe is not the cookie settings')
  await front(tabs.opened)
  await tabs.opened.click('#ask')
  await stays(tabs.opened, '#mine')
  // By name it is never seen, and it comes when he asks for it.
  await front(tabs.known)
  assert(!(await shown(tabs.known, '#onetrust-consent-sdk')))
  await tabs.known.click('#set')
  await until('the settings he asked for', () => shown(tabs.known, '#onetrust-consent-sdk'))
  assert.deepEqual(arrived().filter(x => x.startsWith('POST')), [], 'hiding presses nothing')
}, how)

test('ads and trackers stay out, a check for people comes through', async (d, c) => {
  await settled(c)
  assert(await c.worker.run(`chrome.scripting.getRegisteredContentScripts().then(all => all.some(s => s.id === 'bl-local-errors'))`), 'the scripts of others stay')
  arrived()
  const p = await c.tab('http://news.example/ads')
  await gone(p, '#gap')
  assert(!(await shown(p, '#banner')))
  assert.deepEqual(await p.run('broken'), [], 'a strict page has nothing to complain of')
  const got = arrived()
  assert(got.includes('GET js.hcaptcha.com/1/api.js'), `${got}`)
  assert(!got.some(x => /doubleclick|adnxs/.test(x)), `${got}`)
}, how)

test('a site that will not go on without its ads gets them, until he says otherwise', async (d, c) => {
  await settled(c)
  // It loads anew by itself, so nothing holds on to it before that.
  arrived()
  const { targetId } = await c.send('Target.createTarget', { url: 'http://news.example/wall' })
  await until('the ads are let in', () => log.some(x => /doubleclick/.test(x)))
  const p = await c.attach(t => t.targetId === targetId)
  await until('the page without the wall', () => p.run(`document.readyState === 'complete' && !document.querySelector('#wall')`))
  assert.equal((await calm(c))['news.example'].what, 'ads')
  await p.key('Alt+Shift+c')
  await until('his word', async () => (await calm(c))['news.example'].what === 'hide')
  await until('the wall', () => p.run(`!!document.querySelector('#wall')`))
  await sleep(1500)
  assert.equal((await calm(c))['news.example'].what, 'hide', 'it goes by what he said')
}, how)

test('a film with sound that starts by itself stops, a moving picture goes on, and he can start it', async (d, c) => {
  await settled(c)
  // Asking the page as `run` does counts as a press of his, so this asks without.
  const { targetId } = await c.send('Target.createTarget', { url: 'http://news.example/films' })
  const p = await c.attach(t => t.targetId === targetId)
  const state = async () => (await p.cdp('Runtime.evaluate', { expression: `['film', 'loop', 'mute'].map(id => { const v = document.getElementById(id); return [v.paused, v.controls, v.currentTime > 0].join() }).join(' ')`, returnByValue: true })).result.value
  await until('only the film stands', async () => { const now = await state(); if (now !== 'true,true,true false,false,true false,false,true') throw new Error(now); return true })
  // The preview he points at is one he started.
  for (const x of [600, 100]) await p.cdp('Input.dispatchMouseEvent', { type: 'mouseMoved', x, y: 460 })
  await sleep(1500)
  assert.equal((await p.cdp('Runtime.evaluate', { expression: `(v => [v.paused, v.controls, v.currentTime > 0.5].join())(document.getElementById('peek'))`, returnByValue: true })).result.value, 'false,false,true')
  await p.run(`document.getElementById('film').play()`)
  await sleep(1000)
  assert.equal(await p.run(`document.getElementById('film').paused`), false, 'he started it')
}, how)

test('says no only where he turned that on, and never yes', async (d, c) => {
  await settled(c)
  const q = await c.open('task.html?screen=site', [380, 800])
  await q.click('details.clutter summary')
  await push(q, 'Hide it, and say no to cookiesPresses the button that refuses, where a page has one. Never one that accepts. Agents only hide.')
  await until('it is kept', async () => (await calm(c))['']?.what === 'no')
  await until('it holds', () => c.worker.run(`chrome.scripting.getRegisteredContentScripts({ ids: ['calm'] }).then(([s]) => s.js.includes('calm-no.js'))`))
  arrived()
  for (const name of ['unknown', 'framed']) {
    await c.tab(`http://news.example/${name}`)
    await until(`no on ${name}`, () => log.some(x => /^POST \w+\.example\/reject$/.test(x)))
    assert.deepEqual([...new Set(arrived().filter(x => x.startsWith('POST')))].map(x => x.split('/')[1]), ['reject'])
  }
  const pay = await c.tab('http://news.example/pay')
  await gone(pay, '#x7')
  await sleep(1500)
  // The frame on the page before may still say its no.
  assert.deepEqual(arrived().filter(x => x.startsWith('POST') && !x.includes('cmp.example')), [], 'paying is not a no')
}, how)

test('one press shows the page as it was, and it stays so', async (d, c) => {
  await settled(c)
  let p = await c.tab('http://www.news.example/unknown')
  await gone(p, '#x7')
  await p.key('Alt+Shift+c')
  await until('as it was', () => shown(p, '#x7'))
  await until('the daemon knows', async () => (await d.call('calm.sync')).sites['news.example']?.what === 'off')
  arrived()
  // On this site everything comes again, also what a frame of it would load, and also after a restart of the worker.
  p = await c.tab('http://sub.news.example/ads')
  await until('the ad is asked for', () => log.some(x => /doubleclick/.test(x)))
  assert(await shown(p, '#gap'))
  p = await c.tab('http://other.example/unknown')
  await gone(p, '#x7')
  // The same key there quiets it again, for the whole site.
  p = await c.tab('http://news.example/unknown')
  assert(await shown(p, '#x7'))
  await p.key('Alt+Shift+c')
  await gone(p, '#x7')
  await until('quiet again', async () => (await calm(c))['news.example']?.what === '')
  // What he has written is not thrown away for it.
  p = await c.tab('http://news.example/form')
  await gone(p, '#x7')
  await p.click('#name')
  await p.type('Ada')
  await p.key('Alt+Shift+c')
  await until('shown at once', () => shown(p, '#x7'))
  await sleep(1000)
  assert.equal(await p.run(`document.querySelector('#name').value`), 'Ada')
  // And a page he builds himself is left alone until he says so.
  p = await c.tab(`http://127.0.0.1:${site.address().port}/unknown`)
  await stays(p, '#x7')
}, how)

test('the panel says what was hidden, and turns it', async (d, c) => {
  await settled(c)
  const p = await c.tab('http://news.example/unknown')
  await gone(p, '#x7')
  const q = await c.open('task.html?screen=site', [380, 800])
  // In a tab the page beside the panel is the panel itself. The side panel has the last window's page, so it is asked for that.
  await q.run(`(() => { const all = chrome.windows.getLastFocused; chrome.windows.getLastFocused = async o => { const w = await all.call(chrome.windows, o); const t = (await chrome.tabs.query({ url: 'http://news.example/*' }))[0]; return { ...w, tabs: [{ ...t, active: true }] } } })()`)
  await c.send('Target.activateTarget', { targetId: p.target })
  await c.send('Target.activateTarget', { targetId: q.target })
  await has(q, 'Hidden on this page: cookie banner.')
  await sound(q)
  await push(q, 'Show it as the site made it')
  await has(q, 'This is exactly the page the site made.')
  await until('as it was', () => shown(p, '#x7'))
  await q.click('details.clutter summary')
  await has(q, 'news.example', '.as-is')
  await push(q, 'Put it back as you had it')
  await has(q, 'Hidden on this page: cookie banner.')
}, how)

test('off is exactly the page the site made: no trace of ours, also of his own change to it', async (d, c) => {
  await settled(c)
  const at = 'http://news.example/unknown'
  const change = await d.call('bend.add', { text: JSON.stringify({ kind: 'change of a site', site: 'news.example', name: 'Red', css: 'h1{color:rgb(255, 0, 0)}', steps: [{ do: 'copy', on: 'h1' }] }) })
  await d.call('bend.set', { id: change.id, on: true })
  await until('his change is here', () => c.worker.run(`chrome.scripting.getRegisteredContentScripts({ ids: ['bend'] }).then(all => all.length === 1)`))
  let p = await c.tab(at)
  await until('his change', () => p.run(`getComputedStyle(document.querySelector('h1')).color === 'rgb(255, 0, 0)' && !!document.querySelector('h1 span')`))
  await gone(p, '#x7')
  await p.key('Alt+Shift+c')
  const look = `(async () => {
    const styles = [...document.querySelectorAll('*')].map(e => { const s = getComputedStyle(e); return [...s].map(k => s.getPropertyValue(k)).join() }).join('|')
    const made = new DOMParser().parseFromString(await (await fetch(location.href)).text(), 'text/html')
    return { same: document.documentElement.outerHTML === made.documentElement.outerHTML, sheets: document.adoptedStyleSheets.length, painted: CSS.highlights.size, styles }
  })()`
  await until('as it was made', () => p.run(`document.readyState === 'complete' && !!document.querySelector('#x7')?.checkVisibility() && !document.querySelector('h1 span')`))
  await p.size(1200, 800)
  await sleep(3200) // the later looks of calm-page.js would have come by now
  const now = await p.run(look)
  assert.deepEqual([now.same, now.sheets, now.painted], [true, 0, 0])
  // The same page in a Chrome that has nothing of ours.
  await c.worker.run(`chrome.scripting.unregisterContentScripts()`)
  const bare = await c.tab(at)
  await bare.size(1200, 800)
  assert.equal(now.styles, (await bare.run(look)).styles)
  // And back, with his change.
  await p.cdp('Page.bringToFront')
  await p.key('Alt+Shift+c')
  await until('as he had it', () => p.run(`getComputedStyle(document.querySelector('h1')).color === 'rgb(255, 0, 0)' && !document.querySelector('#x7').checkVisibility()`))
}, how)

test('LOOK the screen in both colours', async (d, c) => {
  await settled(c)
  await d.call('calm.sync', { sites: { 'a-shop-with-a-long-name.example': { what: 'off', at: 5 }, 'news.example': { what: 'off', at: 5 } } })
  for (const [w, scheme] of [[360, 'light'], [360, 'dark'], [1200, 'dark']]) {
    const p = await c.open('task.html?screen=site', [w, 860])
    await p.look(['prefers-color-scheme', scheme])
    await p.click('details.clutter summary')
    await has(p, 'a-shop-with-a-long-name.example')
    await sound(p)
    if (shots) await p.shot(`${shots}/CALM-screen-${w}-${scheme}.png`)
  }
}, how)
await run()
