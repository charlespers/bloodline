// NODE_PATH=/path/to/node_modules PATH=/path/to/venv/bin:$PATH tests/apart.sh node tests/cdp.mjs
import {createRequire} from 'node:module'
import {execFileSync, spawn} from 'node:child_process'
import {mkdtempSync, rmSync, mkdirSync, writeFileSync} from 'node:fs'
import {tmpdir} from 'node:os'
import {createServer} from 'node:http'
import assert from 'node:assert/strict'
import {once} from 'node:events'
import {Chrome, until} from './panel.chrome.mjs'
const require = createRequire(import.meta.url)
const home = mkdtempSync(tmpdir()+'/bl-cdp-')
const env = {PATH:process.env.PATH,HOME:home,BLOODLINE_HOME:home}
const cli = (...args) => execFileSync(process.env.BLOODLINE || 'target/debug/bloodline',args,{env,encoding:'utf8'}).trim()
let received=0
const site=createServer((req,res)=>{
  res.setHeader('content-type','text/html')
  if(req.url==='/account'){
    assert.match(req.headers.cookie || '',/sid=fixture/)
    res.setHeader('Set-Cookie','fresh=rotated; HttpOnly; Path=/')
    return res.end('<form action="/save" method="post"><input name="name"><button>Save</button></form>')
  }
  if(req.url==='/save'){
    assert.equal(req.method,'POST')
    assert.match(req.headers.cookie,/fresh=rotated/)
    received++
    return res.end('<h1>Saved</h1>')
  }
  res.end('<title>Counter</title><button onclick="setTimeout(()=>this.outerHTML=\'<b>One</b>\',30)">Count</button>')
}).listen(0,'127.0.0.1')
await once(site,'listening')
const url='http://127.0.0.1:'+site.address().port
const clients={
  async signed(ws) {
    const {chromium}=require('playwright-core')
    const browser=await chromium.connectOverCDP(ws,{timeout:10000})
    const [context]=browser.contexts()
    const first=context.pages()[0]
    const observed=[]
    first.on('response', r=> observed.push(r.allHeaders()))
    first.on('request', r=> observed.push(r.allHeaders()))
    await first.goto(url+'/account')
    await first.fill('input','Joe')
    assert.deepEqual(await context.cookies(),[])
    assert.doesNotMatch(JSON.stringify(await Promise.all(observed)),/rotated|fixture/)
    const done=first.getByText('Save').click()
    const limit=Date.now()+10000
    let question
    while(!(question=JSON.parse(cli('ws','ask.list'))[0])){
      assert(Date.now()<limit)
      await new Promise(resolve=>setTimeout(resolve,30))
    }
    assert.equal(received,0)
    assert.match(JSON.stringify(question.facts),/name=Joe/)
    if (process.env.DISPLAY) {
      const chrome = await Chrome.start({home})
      try {
        const panel = await chrome.open('task.html?deck', [390,850])
        await until('visible destination', async () => (await panel.text()).includes(url+'/save'))
        await until('ready to answer', () => panel.run('!!document.querySelector(".acts .danger[aria-disabled=false]")'))
        await panel.click('.acts .danger')
        await done
      } finally {
        await chrome.close()
      }
    } else {
      cli('ws','ask.answer',JSON.stringify({id:question.id,hash:question.hash,choice:'yes'}))
    }
    await done
    await first.getByText('Saved').waitFor()
    assert.equal(received,1)
    await browser.close()
  },
  async playwright(ws) {
    const {chromium}=require('playwright-core')
    const browser=await chromium.connectOverCDP(ws,{timeout:10000})
    const [context]=browser.contexts()
    const first=context.pages()[0]
    assert(first)
    await first.goto(url)
    await first.getByText('Count').click()
    await first.getByText('One').waitFor()
    assert((await first.screenshot()).length>300)
    if (process.env.BENCH) {
      // The protocol cost of a page-sized result, not page/network latency.
      const times=[]
      for(let i=0;i<21;i++){
        const start=performance.now()
        assert.equal((await first.evaluate(()=>'a'.repeat(1024*1024))).length,1024*1024)
        times.push(performance.now()-start)
      }
      console.log('median ms for 1 MiB:',times.sort((a,b)=>a-b)[10].toFixed(1))
    }
    const page=await context.newPage()
    await page.goto(url+'/second')
    assert.equal(context.pages().length,2)
    const other=await browser.newContext()
    const extra=await other.newPage()
    await extra.goto(url)
    assert.equal(await extra.title(),'Counter')
    await other.close()
    await browser.close()
  },
  async puppeteer(ws) {
    const puppeteer=require('puppeteer-core')
    const browser=await puppeteer.connect({browserWSEndpoint:ws,protocolTimeout:10000})
    const [first]=await browser.pages()
    await first.goto(url)
    await first.click('button')
    await first.waitForSelector('b')
    assert((await first.screenshot()).length>300)
    const page=await browser.newPage()
    await page.goto(url+'/second')
    assert.equal((await browser.pages()).length,2)
    const other=await browser.createBrowserContext()
    const extra=await other.newPage()
    await extra.goto(url)
    assert.equal(await extra.title(),'Counter')
    await other.close()
    await browser.close()
  },
  async browser_use(ws) {
    const python=spawn('python',['-c',`
import os,asyncio
from browser_use import Browser
async def run():
    b=Browser(cdp_url=os.environ['WS'])
    try:
        os.environ.update(await b.start())
        import browser_harness.helpers as h
        h.goto_url(os.environ['URL'])
        assert h.wait_for_element("button")
        h.click_at_xy(24,16)
        assert h.wait_for_element("b")
        assert h.js("document.querySelector('b').innerText")=="One"
        h.capture_screenshot("test.png")
        assert os.stat("test.png").st_size>300
        h.new_tab(os.environ['URL']+"/second")
        assert h.wait_for_element("button")
        assert len(h.list_tabs())>=2
    finally:
        await b.stop()
asyncio.run(run())
`],{env:{...env,WS:ws,URL:url,BROWSER_USE_NO_UPDATE_CHECK:'1',ANONYMIZED_TELEMETRY:'false',BH_TELEMETRY:'false'},cwd:home,stdio:'inherit'})
    assert.equal((await once(python,'exit'))[0],0)
  }
}
try {
  for (const [name,test] of Object.entries(clients)) {
    if(process.argv[2] && process.argv[2]!==name)continue
    console.log(name)
    const opts=[]
    if(name==='signed'){
      mkdirSync(home+'/logins',{recursive:true})
      const cookies=[{domain:'127.0.0.1',name:'sid',path:'/',value:'fixture',httpOnly:true}]
      writeFileSync(home+'/logins/shop.json',JSON.stringify({url,signed:'fixture',cookies}))
      opts.push('--login','shop')
    }
    await test(cli('cdp','--thread',name,...opts))
    console.log('passed')
  }
} finally {
  site.close()
  cli('stop','--force')
  rmSync(home,{recursive:true})
}
