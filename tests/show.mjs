// DISPLAY=:7 BLOODLINE=$PWD/target/debug/bloodline node tests/show.mjs
import { Chrome, until, root, press } from './panel.chrome.mjs'
import { createInterface } from 'node:readline'
import { spawn, execFileSync } from 'node:child_process'
import { tmpdir } from "node:os"
import { mkdtempSync, rmSync, readFileSync, writeFileSync } from 'node:fs'
import { createServer } from 'node:http'
import assert from 'node:assert/strict'
import { join } from 'node:path'

const received = []
const sites = {
  order: '<form method=post action=/orders><label>Customer name<input name=customer></label><button>Order</button></form>',
  private: '<input name=otp autocomplete=one-time-code>',
}
const server = createServer(async (req, res) => {
  if (req.method !== 'GET') {
    let body = ''
    for await (const chunk of req) body += chunk
    received.push([req.url, body])
  }
  res.setHeader('Content-Type','text/html')
  res.end(sites[req.url.slice(1)] || '<output>Accepted</output>')
})
await new Promise(done => server.listen(0, '127.0.0.1', done))
server.unref()
const url = 'http://127.0.0.1:' + server.address().port + '/'
process.env.CHROME ||= execFileSync('sh', ['-c', 'command -v google-chrome || command -v google-chrome-stable || command -v chromium'], { encoding:'utf8' }).trim()
// Only this local stand-in can answer the repair request.
const home = mkdtempSync(join(tmpdir(),'show-'))
process.env.PATH = home + ':/usr/bin:/bin'
process.env.HOME = home
const log = join(home, 'calls')
writeFileSync(join(home,'claude'), `#!/usr/bin/python3
import sys,json,os
if sys.argv[1]=='auth':
    print('{"loggedIn":true,"authMethod":"claude.ai","email":"fixture@example.test"}')
    sys.exit()
assert '--restricted' in sys.argv and sys.argv[sys.argv.index('--tools')+1]==''
def send(**v):print(json.dumps(v), flush=True)
for line in sys.stdin:
    v=json.loads(line)
    if v['type']=='control_request':
        send(type='control_response',response=dict(request_id=v['request_id'],subtype='success',response=dict(models=[dict(value='sonnet')])))
    elif v['type']=='user':
        prompt=v['message']['content']
        assert 'Order' in prompt or 'Place order' in prompt
        open(os.path.join(os.environ['HOME'],'calls'),'a').write('x')
        send(type='system',subtype='init',session_id='local',model='sonnet')
        said='1' if '\\"x\\"' in prompt else '2'
        send(type='stream_event',event=dict(type='content_block_delta',delta=dict(type='text_delta',text=said)))
        send(type='result',subtype='success',is_error=False,session_id='local',result=said)
`, {mode:0o700})
const c = await Chrome.start({ home, bin: process.env.BLOODLINE || join(root, 'target/debug/bloodline') })
let p
try {
  await c.shortcut('_execute_action','Ctrl+E')
  const page = await c.tab(url + 'order')
  await c.worker.run(`chrome.sidePanel.setOptions({path:'task.html?screen=show&panel'})`)
  press('ctrl+e')
  p = await c.attach(t => t.url.includes('task.html?screen=show'))
  const has = text => until(text, async () => (await p.text()).includes(text))
  const hit = name => p.press(name, `[...document.querySelectorAll('button')].find(x=>x.checkVisibility()&&x.textContent.trim()===${JSON.stringify(name)})`)
  const call = (op, arg={}) => p.run(`import('./link.js').then(m=>m.call('${op}',${JSON.stringify(arg)}))`)
  async function shot(name){
    if(!process.env.SHOW_SHOTS)return
    for(const value of ['dark','light']){
      await p.cdp('Emulation.setEmulatedMedia',{media:'screen',features:[{name:'prefers-color-scheme',value}]})
      await p.run('new Promise(done=>requestAnimationFrame(()=>requestAnimationFrame(done)))')
      await p.shot(join(process.env.SHOW_SHOTS,'SHOW-'+name+'-'+value+'.png'))
    }
  }
  await has('Show a job once')
  await until('connected',()=>call('show.list'))
  await shot('empty')
  await hit('Record')
  await has('Do the job in that tab now')
  await page.click('input')
  await page.type('example')
  await page.click('button')
  await has('Press Order')
  await shot('record')
  await hit('Done')
  await has('What should')
  await p.type('order')
  await shot('review')
  await hit('Keep it')
  await has('/order')
  const job = await call('show.get',{name:'order'})
  assert.equal(job.steps.length,2)
  assert(!JSON.stringify(job).includes('example'))
  await p.click("[name=customer_name]")
  await p.type("Alice")
  await has('Its first step is there')
  await shot('run')
  await hit("Run")
  await has('Order on 127')
  assert.equal(received.length,1)
  const approve = async () => { await until("ready",()=>p.run('document.querySelector(`.card button[aria-keyshortcuts=Y][aria-disabled=false]`)!=null')); await p.click(".card button[aria-keyshortcuts=Y]") }
  await approve()
  await has('HTTP 200')
  assert.deepEqual(received.at(-1),["/orders","customer=Alice"])
  await p.click('.know details summary')
  await p.click('.know details textarea')
  await p.insert('Bob\nMallory\nEve')
  await hit('Run')
  await has('for 3 rows')
  await shot('batch')
  const [stale] = await call('ask.list')
  assert(stale.facts.some(([,value])=>value==='Mallory'))
  await until("remove",()=>p.run(`!!document.querySelector('.card button[aria-keyshortcuts="4"][aria-disabled=false]')`))
  await p.click('.card button[aria-keyshortcuts="4"]')
  await has('for 2 rows')
  assert(!(await p.text('.card')).includes('Mallory'))
  await assert.rejects(call('ask.answer',{id:stale.id,hash:stale.hash,choice:'yes'}))
  assert.equal(received.length,2)
  await approve()
  await has('row 3 (HTTP 200)')
  assert.deepEqual(received.slice(2),[['/orders','customer=Bob'],['/orders','customer=Eve']])
  console.log('order and batch passed')
  await p.click('.know details:nth-of-type(2) summary')
  await p.click('[aria-label=When]')
  await p.type('every minute')
  await hit('Set')
  await has('Next:')
  await shot('timer')
  // Move the clock of this one schedule, not the system clock.
  const db = join(c.home,'workspace.db')
  execFileSync('python3',['-c',`import sqlite3,sys
with sqlite3.connect(sys.argv[1]) as db:
  assert db.execute("update show_job set due=unixepoch() where name='order'").rowcount==1`,db])
  await Promise.all([call('routine.tick'),call('routine.tick')])
  await has('for 3 rows')
  await shot('batch')
  assert.equal((await call('ask.list')).length,1)
  const [q] = await call('ask.list')
  await call('ask.answer',{id:q.id,hash:q.hash,choice:'no'})
  await has('You said no')
  await hit('Take it off')
  await has('Not set.')
  console.log('schedule passed')
  // A script tries to send during fill, on a delayed timer, and twice on click.
  sites.order = sites.order.replace('<input ', `<input oninput="fetch('/silently',{method:'POST'});setTimeout(()=>fetch('/delayed',{method:'PATCH'}),100)" `)
    .replace('<button>', `<button onclick="event.preventDefault();fetch('/first',{method:'POST'});fetch('/again',{method:'POST'})">`)
  await call('show.run',{name:'order',rows:[{customer_name:'Sneak'}]})
  await has('on 127.0.0.1:')
  await until('ready',()=>p.run('!!document.querySelector(`.card button[aria-keyshortcuts=N][aria-disabled=false]`)'))
  await p.key('n')
  await has('You said no')
  assert.equal(received.length,4)
  assert.equal((await call('receipt.list')).length,3)
  console.log('no sends after refusal')
  sites.order = '<main><form method=post action=/orders><label>Customer name<input name=customer></label><button>Delete</button><button>Place order</button></form></main>'
  const plan = await call('engine.enable',{id:'claude'})
  assert.equal(plan.state,'ready')
  await call('show.run',{name:'order',rows:[{customer_name:'New'}]})
  await has('Ask your plan')
  assert(!(await p.text('.card')).includes('customer_name'))
  await approve()
  await has('Keep this change')
  await shot('repair')
  assert.equal((await call('show.get',{name:'order'})).steps[1].label,'Order')
  await approve()
  await has('on 127.0.0.1:')
  assert.equal((await call('show.get',{name:'order'})).steps[1].label,'Place order')
  await approve()
  await has('HTTP 200')
  assert.deepEqual(received.at(-1),['/orders','customer=New'])
  await call('show.run',{name:'order',rows:[{customer_name:'Again'}]})
  await has('on 127.0.0.1:')
  await approve()
  await has('HTTP 200')
  assert.deepEqual(received.at(-1),['/orders','customer=Again'])
  assert.equal(readFileSync(log,'utf8'),'x')
  console.log('redesign passed')
  const client = spawn(c.bin,['mcp'],{env:{...process.env,BLOODLINE_HOME:home}})
  const lines = createInterface({input:client.stdout})[Symbol.asyncIterator]()
  let id=0
  async function rpc(method,params={}) {
    client.stdin.write(JSON.stringify({jsonrpc:'2.0',id:++id,method,params})+'\n')
    return JSON.parse((await lines.next()).value).result
  }
  await rpc('initialize')
  const tool = async () => (await rpc('tools/list')).tools.find(t=>t.name==='show_order')
  assert(!await tool())
  await p.click('.know details:nth-of-type(3) summary')
  await hit('Let them ask for it')
  await has('Stop that')
  assert.deepEqual((await tool()).inputSchema.required,['customer_name'])
  const propose = customer_name => rpc('tools/call',{name:'show_order',arguments:{customer_name}})
  assert((await propose(5)).isError)
  assert(!(await propose('MCP')).isError)
  await has('Start /order for an agent')
  await shot('agent')
  assert((await p.text('.card')).includes('MCP'))
  await approve()
  await has('on 127.0.0.1:')
  await approve()
  await has('HTTP 200')
  assert.deepEqual(received.at(-1),['/orders','customer=MCP'])
  await hit('Stop that')
  await has('Let them ask for it')
  assert((await propose('Revoked')).isError)
  client.stdin.end()
  console.log('MCP passed')
  const navigate = async name => {
    await page.cdp('Page.navigate',{url:url+name})
    await until(name,()=>page.run(`location.pathname==='/${name}' && document.readyState==='complete'`))
  }
  const file = join(home,'invoice.txt')
  const attach = async target => {
    const {root} = await target.cdp('DOM.getDocument')
    const {nodeId} = await target.cdp('DOM.querySelector',{nodeId:root.nodeId,selector:'input[type=file]'})
    await target.cdp('DOM.setFileInputFiles',{nodeId,files:[file]})
  }
  const fill = async (selector='input') => {await page.click(selector); await page.type('sample')}
  const fixtures = [
    ['paging',`<button type=button onclick="rows.innerHTML=next.innerHTML">Next page</button>
      <table><tbody id=rows><tr><td>Smith<td><button name=id value=1>Pick</button></tbody></table>
      <template id=next><tr><td>Ada<td><button name=id value=2>Pick</button><tr><td>Ben<td><button name=id value=3>Pick</button></template>`,
      async()=>{await page.click('button');await page.click('#rows tr:last-child button')}, {}, 'id=3'],
    ['calendar',`<button type=button onclick="days.hidden=false">Choose date</button>
      <div hidden id=days><button role=gridcell name=day value=17>17</button><button role=gridcell name=day value=18>18</button></div>`,
      async()=>{await page.click('button');await page.click('#days button:last-child')},{},'day=18'],
    ['upload','<label>Invoice<input type=file name=invoice></label><button>Submit</button>',
      async()=>{writeFileSync(file,'original');await attach(page);await page.click('button')}, {invoice:'new'}, 'new document'],
    ['contact','<label>Email<input type=email name=address></label><button>Submit</button>',
      async()=>{await fill();await page.type('@example.test');await page.click('button')},{email:'new@example.test'},'address=new%40example.test'],
    ['quantity','<label>Amount<input type=number name=amount></label><button>Submit</button>',
      async()=>{await page.click('input');await page.type('12');await page.click('button')},{amount:35},'amount=35'],
    ['message','<label>Message<textarea name=text></textarea></label><button>Submit</button>',
      async()=>{await fill('textarea');await page.click('button')},{message:'Hello'},'text=Hello'],
    ['delivery','<label for=ship>Delivery</label><select id=ship name=ship><option>Mail<option>Courier</select><button>Submit</button>',
      async()=>{await page.key('Tab');await page.key('ArrowDown');await page.click('button')},{delivery:'Mail'},'ship=Mail'],
    ['toggle','<label>Weekly<input type=checkbox name=updates></label><button>Submit</button>',
      async()=>{await page.click('input');await page.click('button')},{},'updates=on'],
    ['wizard','<button type=button onclick="step.hidden=false">Continue</button><div id=step hidden><label>Department<input name=d></label><button>Submit</button></div>',
      async()=>{await page.click('button');await fill();await page.click('div button')},{department:'Sales'},'d=Sales'],
  ]
  for (const [name,html,demo,values,expected] of fixtures) {
    await hit('All jobs')
    const path='/submit/'+name
    sites[name]='<form method=post action='+path+(name==='upload'?' enctype=multipart/form-data':'')+'>'+html+'</form>'
    await navigate(name)
    await hit('Record')
    await has('Do the job in that tab now')
    const before = received.length
    await demo()
    await until('real submission',()=>received.length>before)
    await has('Press ')
    await hit('Done')
    await has('What should')
    await p.type(name)
    await hit('Keep it')
    await has('/'+name)
    const {steps}=await call('show.get',{name})
    assert(!JSON.stringify(steps).includes('invoice.txt'))
    assert.deepEqual(steps.flatMap(s=>s.input?[s.input]:[]),Object.keys(values),JSON.stringify(steps))
    for (const [input,value] of Object.entries(values)) {
      if(name==='upload'){
        writeFileSync(file,expected)
        await attach(p)
      }else{
        await p.click('[name='+input+']')
        await p.insert(String(value))
      }
    }
    await hit('Run')
    if(name==='upload'){
      await has('Give this file')
      await approve()
    }
    await has('on 127.0.0.1:')
    assert.equal(received.length,before+1)
    await approve()
    await has('HTTP 200')
    assert.equal(received.length,before+2)
    assert.equal(received.at(-1)[0],path)
    assert(received.at(-1)[1].includes(expected),received.at(-1)[1])
    console.log(name,'passed')
  }
  await hit('All jobs')
  // The last field is in the next document, not just a new pane.
  sites.start='<a href="/second">Continue</a>'
  sites.second='<form action="/finish" method=post><label>Title<input name=title></label><button>Finish</button></form>'
  await navigate('start')
  await hit('Record')
  await has('Do the job in that tab now')
  await page.click('a')
  await until('second page',()=>page.run('location.pathname==="/second" && document.readyState==="complete"'))
  await has('Do the job in that tab now')
  await fill()
  await page.click('button')
  await has('Press Finish')
  await hit('Done')
  await has('What should')
  await p.type('twopages')
  await hit('Keep it')
  await has('/twopages')
  const two=await call('show.get',{name:'twopages'})
  assert.equal(two.steps.length,3)
  await call('show.run',{name:'twopages',rows:[{title:'Dear'}]})
  await has('Continue on')
  await approve()
  await has('Finish on')
  await approve()
  await has('HTTP 200')
  assert.deepEqual(received.at(-1),['/finish','title=Dear'])
  console.log('navigation passed')
  await hit('All jobs')
  await navigate('private')
  await hit('Record')
  await has('without passwords')
  await shot('private')
  sites.locked='<label>Sign in<input type=password></label>'
  await navigate('locked')
  await hit('Record')
  await has('without passwords')
  sites.pin='<input name=verification_code>'
  await navigate('pin')
  await hit('Record')
  await has('Do the job in that tab now')
  await page.click('input')
  await page.type('456789')
  await has('Recording discarded')
  assert(!(await p.text()).includes('456789'))
  await p.click('#back')
  await p.click('#box')
  await p.type('/order')
  await p.key('Enter')
  await has('Press Place order')
  console.log('secret fields and /name passed')
  const rows=Array.from({length:10},(_,i)=>({customer_name:'Row '+i}))
  async function measure(groups) {
    const start = performance.now(), before=received.length
    let cards=0
    for(const rows of groups){
      await call('show.run',{name:'order',rows})
      const q = await until('review',async()=> (await call('ask.list'))[0],20000)
      cards++
      await call('ask.answer',{id:q.id,hash:q.hash,choice:'yes'})
      await until('finished',async()=> !(await call('show.get',{name:'order'})).run)
    }
    assert.equal(received.length-before,10)
    console.log('10 rows:', cards,'cards,',Math.round(performance.now()-start),'ms')
  }
  await measure(rows.map(r=>[r]))
  await measure([rows])
  const before=received.length
  await call('show.run',{name:'order',rows:[rows[0]]})
  const pending=await until('waiting',async()=> (await call('ask.list'))[0])
  execFileSync(c.bin,['stop','--force'],{env:{...process.env,BLOODLINE_HOME:home}})
  await until('recovered',async()=> (await call('show.get',{name:'order'})).status.startsWith('Interrupted'))
  await assert.rejects(call('ask.answer',{id:pending.id,hash:pending.hash,choice:'yes'}))
  assert.equal((await call('ask.list')).length,0)
  assert.equal(received.length,before)
  console.log('restart passed')
  // One yes is for the button he sees. A page that names it otherwise for the second row stops the job.
  const [form, renamed] = [sites.order, sites.order.replace('Place order</button>', 'x</button>')]
  sites.order = form
  let loads = 0
  Object.defineProperty(sites, 'order', { configurable: true, get: () => (loads++ ? renamed : form) })
  await call('show.run',{name:'order',rows:rows.slice(0,2)})
  await until('the question about the other name',async()=>(await call('ask.list')).some(q=>q.title.startsWith('Ask your plan')))
  for (const title of ['Ask your plan','Keep this change']) {
    const q = await until(title,async()=>(await call('ask.list')).find(q=>q.title.startsWith(title)))
    await call('ask.answer',{id:q.id,hash:q.hash,choice:'yes'})
  }
  await until('it stops',async()=>/different buttons/.test((await call('show.get',{name:'order'})).status))
  assert.equal(received.length,before)
  console.log('another button passed')
  // Recorded where he is signed in. Without that the page is another one, and he hears it at once.
  sites.account='<h1>Sign in</h1><button>Sign in</button>'
  const seen=received.length
  await call('show.save',{name:'mine',url:url+'account',steps:[{kind:'submit',label:'Pay the invoice',row:''}]})
  await until('it says so',async()=>/isn’t on the page then/.test((await call('show.get',{name:'mine'})).status))
  assert.equal(received.length,seen)
  console.log('sign-in passed')
  // His rows as they come from a sheet, with headings, in another order and with more columns than the job has.
  assert.deepEqual(await p.run(`import('./panel/show.js').then(m=>m.table('Price\\tCustomer name\\n5\\tAna\\n6\\tBo\\n',[{label:'Customer name',input:'customer_name'}]))`),[['Ana'],['Bo']])
  assert.deepEqual(await p.run(`import('./panel/show.js').then(m=>m.table('Ana\\nBo',[{label:'Customer name',input:'customer_name'}]))`),[['Ana'],['Bo']])
  // What he forgets goes from here too, with what was kept for the schedule.
  await call('show.schedule',{name:'contact',schedule:'every day at 9',rows:[{email:'quartz@example.test'}]})
  await call('history.forget',{query:'quartz@example.test'})
  const left = (await call('show.list')).map(j=>j.name)
  assert(!left.includes('contact')&&left.includes('order'),String(left))
  console.log('forgetting passed')
} catch(e) {
  console.error(await p?.text(),p?.errors)
  console.error(await p?.run(`import("./link.js").then(m=>m.call("task.list"))`))
  throw e
} finally {
  await c.close()
  execFileSync(c.bin, ['stop','--force'], { env:{...process.env,BLOODLINE_HOME:c.home}, stdio:'ignore' })
  rmSync(c.home,{force:true,recursive:true,maxRetries:3})
}
