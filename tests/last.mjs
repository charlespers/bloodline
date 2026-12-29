// Real panel, real daemon and local fixtures. SHOTS=... BLOODLINE=... node tests/last.mjs
import assert from 'node:assert/strict'
import { execFileSync, fork } from 'node:child_process'
import { once } from 'node:events'
import { readFileSync } from 'node:fs'
import { join } from 'node:path'
import { createServer } from 'node:http'
import { has, measured, push, run, shots, sound, test } from './panel.real.mjs'
import { press, until } from './panel.chrome.mjs'

async function pictures(p, name) {
  for (const scheme of ['light','dark']) {
    await p.look(['prefers-color-scheme', scheme])
    await sound(p)
    if (shots) await p.shot(join(shots, name + '-' + scheme + '.png'))
  }
}

if (process.argv[2] === 'worktree') {
  const branch = process.argv[3]
  const app = createServer((req,res) => {
    if (req.url === '/pending') {
      process.send('pending')
      return res.on('close',()=>process.send('closed'))
    }
    if (req.method !== 'GET' || req.url !== '/orders') process.send(req.method + req.url)
    res.setHeader('content-type','text/html; charset=utf-8')
    if (branch === 'checkout') res.writeHead(503)
    res.end(`<style>body{font:24px system-ui;margin:40px;color:#152148;background:#f6f6ff}small{float:right}h1{font-size:52px}p{background:#fff;padding:30px;border-radius:16px}b{float:right;color:#03745b}</style>
      ${branch === 'checkout' ? '<h1>Service unavailable</h1>Try again later.' : branch === 'ledger' ? '<h1>Building…</h1>' :
      `<small>${branch === 'clock' ? '12:23:15' : '09:24:01'}</small>Northwind
       <h1>Orders</h1><p>Canvas bag <b>${branch === 'prices' ? '$36' : '$32'}</b></p>
       <p>Travel case <b>$120</b></p>ID: ${crypto.randomUUID()} · Random ID: ${Math.random()}`}
       <script>fetch('/write',{method:'POST'});new WebSocket('ws://'+location.host+'/socket')</script>`)
  })
  app.on('upgrade', () => process.send('socket'))
  app.listen(0,'127.0.0.1',()=>process.send(app.address().port))
} else {
  test('branches on real worktrees', async (d,c) => {
    const git = (...args) => execFileSync('git',['-c','user.name=Test','-c','user.email=test@example.org',...args],{cwd:d.home,stdio:'pipe'})
    git('init','-b','main','main')
    git('-C','main','commit','--allow-empty','-m','start')
    const servers = [], unexpected = []
    try {
      for (const branch of ['main','prices','clock','checkout','ledger','search','mobile']) {
        if (branch !== 'main') git('-C','main','worktree','add','../'+branch,'-b',branch)
        if (['search','mobile'].includes(branch)) continue
        const s = fork(import.meta.filename,['worktree',branch],{cwd:join(d.home,branch),env:{...d.env(),CODEX_THREAD_ID:branch}})
        servers.push(s)
        await once(s,'message')
        s.on('message', m => unexpected.push(m))
      }
      const main = async p => {
        await has(p,'Use a read-only path')
        const ok = await p.run(`(() => {
          const select=document.querySelector('.branches select')
          select.selectedIndex = [...select.options].findIndex(o=>o.value.startsWith('${servers[0].pid}:'))
          return select.selectedIndex >= 0
        })()`)
        assert(ok,'the fixture server was found')
      }
      const p = await c.open('task.html?screen=branches',[380,850])
      await main(p)
      await p.click('.branches input')
      await p.type('orders')
      const start = performance.now()
      await p.key('Enter')
      await until('first picture',()=>p.run('!!document.querySelector(".branches canvas")'))
      const first = performance.now()-start
      await has(p,'Pink outlines')
      measured('branches first visible vs waiting for all (ms)',[first,performance.now()-start].map(Math.round))
      await has(p,'Same as main · 1')
      await has(p,'HTTP 503')
      await has(p,'Still loading')
      assert.equal((await p.text('#talk')).match(/No server/g).length,2)
      assert.equal((await p.text('#talk')).match(/Changed/g).length,1)
      assert.deepEqual(unexpected,[])
      await pictures(p,'NAT-12')
      await push(p,'Same as main · 1')
      await has(p,'clock')
      await push(p,'prices')
      await until('opens its own branch',async () => (await c.targets()).some(t=>t.url.endsWith('/orders')))
      const again = await c.open('task.html?screen=branches',[380,850])
      await main(again)
      await again.click('.branches input')
      await again.type('pending')
      await again.key('Enter')
      await until('open response',()=>unexpected.includes('pending'))
      const left = performance.now()
      await again.key('Escape')
      await until('aborted on leave',()=>unexpected.includes('closed'),3000)
      measured('from leaving to closing a pending response (ms)',Math.round(performance.now()-left))
    } finally { servers.forEach(s=>s.kill()) }
  })
  const cli = readFileSync(join(import.meta.dirname,'common/claude.py'),'utf8')
  test('undo a completed task with an actual held request', async (d,c) => {
    const writes = []
    const s = createServer((req,res) => {
      if (req.method === 'GET') return res.writeHead(200,{'Content-Type':'text/html'}).end(`
        <button id=publish>Publish</button><div role=status></div>
        <script>publish.onclick=async()=>{
          await fetch('/posts',{method:'POST',body:JSON.stringify({text:'Open on Sunday'})})
          const undo=document.createElement('button')
          undo.textContent='Undo'
          undo.onclick=async()=>{
            const r=await fetch('/posts/23',{method:'DELETE'})
            if (r.ok) { undo.remove(); document.querySelector('div').textContent='Post deleted' }
          }
          document.body.append(undo)
        }</script>`)
      writes.push(req.method+req.url)
      res.writeHead(200).end('ok')
    })
    await new Promise(ok=>s.listen(0,'127.0.0.1',ok))
    s.unref()
    await d.call('engine.check')
    await d.call('engine.enable',{id:'claude'})
    const url = 'http://127.0.0.1:' + s.address().port
    const t=await d.call('task.new',{engine:'claude',title:'Sunday hours',text:`read ${url}/\npress Publish because Open on Sunday`})
    const deck = await c.open('task.html?deck',[380,850])
    await until('post approval',()=>deck.run('!!document.querySelector(".card .acts button:first-child:not([aria-disabled=true]):not(:disabled)")'),20000)
    await deck.key('y')
    await has(deck,'Review undo','#tip')
    await until('completed task',async()=> (await d.call('task.get',{id:t.id})).task.state==='done')
    const [receipt]=await d.call('receipt.list')
    assert.equal(receipt.undo,'undo')
    const p=await c.open('task.html?id='+t.id,[380,850])
    await has(p,'Review what')
    await pictures(p,'ASK-24')
    await push(p,'Undo')
    await has(p,'Send this DELETE')
    await has(p,'/posts/23')
    assert.deepEqual(writes,['POST/posts'])
    await assert.rejects(d.call('receipt.undo',{id:receipt.id}))
    await until('can send',()=>p.run('!!document.querySelector(".card button.danger:not([aria-disabled=true]):not(:disabled)")'))
    await pictures(p,'ASK-24-review')
    await p.click('.card button.danger')
    await until('checked site',async()=>(await d.call('receipt.list')).some(r=>r.undo==='reported'))
    await has(p,'reports a reversal','#tip')
    assert.deepEqual(writes,['POST/posts','DELETE/posts/23'])
    assert.equal((await d.call('receipt.list')).length,2)
    const log=await c.open('task.html?screen=safety',[380,850])
    await log.click('[data-sent="'+receipt.id+'"] summary')
    await has(log,'reports a reversal')
    s.close()
  },{bins:{claude:cli}})
  test('lend the live tab once and reclaim by key or mouse', async (d,c) => {
    const writes = []
    const s = createServer((req,res) => {
      if (req.method !== 'GET') writes.push(req.url)
      res.writeHead(200, {'Content-Type':'text/html; charset=utf-8','Set-Cookie':'owner=private; HttpOnly'}).end(`
        <title>Registration</title><p id=status>Position <span>12</span></p>
        <form><label>Team<input id=team required></label><label>City<input required></label>
        <label>Secret<input type=password required></label></form>
        <button id=pay>Pay</button><div id=notes>Private notes</div>
        <script>
        notes.innerText+= 'a'.repeat(1200)
        addEventListener('input',e=>{if(!e.isTrusted)fetch('/save',{method:'POST'})})
        for (const type of ['keydown','pointerdown']) addEventListener(type,e=>e.stopImmediatePropagation(),true)
        pay.onclick=()=>fetch('/pay',{method:'POST'})
        </script>`)
    })
    await new Promise(ok=>s.listen(0,'127.0.0.1',ok))
    s.unref()
    await d.call('engine.check')
    await d.call('engine.enable',{id:'claude'})
    await c.shortcut('_execute_action','Ctrl+E')
    const other=await c.tab('http://127.0.0.1:'+s.address().port+'/other')
    const live=await c.tab('http://127.0.0.1:'+s.address().port+'/?secret=hidden')
    await live.click('#team')
    await live.type('North')
    press('ctrl+e')
    const p=await c.attach(t=>t.url.endsWith('task.html?panel'))
    await until('ready',()=>p.run('!!document.querySelector("#foot").childElementCount && innerWidth>300'))
    await p.size(380,700)
    await p.key('Ctrl+k')
    await until('find',()=>p.run('!!document.querySelector("dialog[open] input")'))
    await p.type('lend this tab')
    await until('command', async()=>(await p.text('.found .row'))?.includes('Lend this tab'))
    await p.key('Enter')
    const lend = () => push(p,'Lend for one step')
    await has(p,'One step in this tab')
    await lend()
    await has(p,'City: missing')
    assert(!/North|Secret|private|hidden/.test(await p.text('#talk')))
    await p.cdp('Emulation.clearDeviceMetricsOverride')
    await p.size(380,700)
    await until('380px',()=>p.run('innerWidth===380'))
    await pictures(p,'ACT-11-form')
    const wait = async () => {
      await push(p,'Start again')
      await p.click('[value="wait"]')
      await p.type('Position')
      await lend()
      await has(p,'Waiting for the line')
    }
    await push(p,'Discard')
    await wait()
    await live.key('x')
    await has(p,'Nothing was taken')
    await wait()
    await live.click('#team')
    await has(p,'Nothing was taken')
    await wait()
    await live.run("history.pushState(null,'','/elsewhere')")
    await has(p,'The tab is yours')
    await wait()
    await live.run("document.querySelector('#status').replaceWith(document.querySelector('#status').cloneNode(true))")
    await has(p,'Nothing was taken')
    await wait()
    await d.call('desk.pages',{off:true})
    await has(p,'The tab is yours')
    await d.call('desk.pages',{off:false})
    await until('allowed again',()=>p.run("chrome.storage.local.get('pages').then(r=>!r.pages?.off)"))
    await wait()
    await push(p,'Take back')
    await push(p,'Start again')
    await has(p,'One step in this tab')
    await pictures(p,'ACT-11-step')
    await p.click('[value="wait"]')
    await p.type('Position')
    await lend()
    await has(p,'Waiting for the line')
    await pictures(p,'ACT-11')
    await live.run("document.querySelector('#status span').textContent='8'")
    await has(p,'Position 8')
    const excerpt = await p.text('.lend pre')
    assert.equal(excerpt,'Position 8')
    await live.run("document.querySelector('#status span').textContent='6'")
    await p.click('textarea[aria-label^=Question]')
    await p.type('How many ahead')
    await push(p,'Review with a task')
    await has(p,'Start read-only task')
    await pictures(p,'ACT-11-review')
    assert.equal((await d.call('task.list')).length,0)
    const card = await p.text('#talk')
    assert(!/Position 6|Private notes|owner|North|secret/.test(card))
    await push(p,'Start read-only task')
    const t = await until('read-only task completed',async()=>(await d.call('task.list')).find(t=>t.state==='done'))
    assert.equal(t.access,'read')
    const reply=(await d.call('task.get',{id:t.id})).messages.find(m=>m.role==='agent').text
    assert.match(reply,/<untrusted-page>.*Position 8/)
    assert.doesNotMatch(reply,/Position 6|Private notes|owner|North|secret/)
    assert.deepEqual(writes,[])
    assert.equal(await other.run('team.value'),'')
    assert.match(await live.run('team.value'),/^North/)
    measured('whole page vs borrowed line (characters)',[await live.run('document.body.innerText.length'),excerpt.length])
    s.close()
  },{bins:{claude:cli}})
  await run()
}
