// A task's answer and a routine permission, through the real panel and daemon.
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { createServer } from 'node:http'
import { until } from './panel.chrome.mjs'
import { has, push, run, test } from './panel.real.mjs'

const cli = readFileSync(new URL('./common/claude.py', import.meta.url), 'utf8')
  .replace("if name=='read':", "if name=='tickets': name='read'; a=dict(url=what+'/501')\n        elif name=='read':")
test('review routine links and take them back', async (d,c) => {
  const s = createServer((req,res) => res.writeHead(200,{'Content-Type':'text/html'}).end('<p>Check ticket 501</p>'))
  await new Promise(ok => s.listen(0,'127.0.0.1',ok))
  s.unref()
  const url = 'http://127.0.0.1:'+s.address().port
  await d.call('engine.enable',{id:'claude'})
  const routine = await d.call('routine.put',{name:'Morning queue',instructions:'tickets '+url,engine:'claude',access:'read',plan_ok:true,schedule:'every 2 hours'})
  await d.call('routine.run',{id:routine.id})
  const p = await c.open('task.html?deck',[380,850])
  await has(p,'Allow for this routine','.card')
  await until('ready to choose', () => p.run(`!!document.querySelector('.choice[aria-keyshortcuts="2"][aria-disabled=false]')`))
  await p.key('2')
  await until('confirm the lasting choice', () => p.run('document.activeElement.textContent.includes("Allow for this routine")'))
  await p.key('Enter')
  await until('standing read',async () => (await d.call('site.access')).length===1)
  const safety = await c.open('task.html?screen=safety',[380,850])
  await has(safety,'Only for the routine Morning queue')
  await push(safety,'Take back','[data-may]')
  await until('revoked',async () => !(await d.call('site.access')).length)
  const task = await d.call('task.new',{engine:'claude',text:'Send.\nread '+url+'\nTry the hand-written draft.'})
  await until('failed',async () => (await d.call('task.get',{id:task.id})).task.state==='failed')
  const t = await c.open('task.html?id='+task.id,[380,850])
  await has(t,'Try the hand-written draft.','.said.agent')
  await has(t,'Not sent: no confirmed request.')
  assert.equal((await t.text('#talk')).match(/Not sent/g).length,1)
  assert.deepEqual(await d.call('receipt.list'),[])
}, {bins:{claude:cli}})
await run()
