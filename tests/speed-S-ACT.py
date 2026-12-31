"""tests/apart.sh python3 tests/speed-S-ACT.py /tmp/old target/release/bloodline"""
import collections, concurrent.futures, http.server, json, os, pathlib, statistics, subprocess, sys, tempfile, threading, time

PAGE = """<!doctype html><title>Test</title><button id=b>Try</button>
<input id=f><input type=checkbox id=c><select><option>A<option>B</select><input id=u type=file>
<a href="/stream">Next</a><script>
window.times = [];
for (const k of ['mousemove','mousedown','click']) b.addEventListener(k,()=>times.push(Date.now()))
</script>"""
class Site(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args): pass
    def do_GET(self):
        if self.path == "/slow": time.sleep(.25)
        self.send_response(200)
        self.send_header('Content-type', 'text/html')
        self.end_headers()
        if self.path == '/hang':
            self.rfile.read()
            return
        if self.path == '/stream':
            self.wfile.write(b'<!doctype html><title>Loading</title><body>')
            time.sleep(.095)
            self.wfile.write(b'<div id=end>Loaded</div>')
            return
        self.wfile.write(PAGE.encode())
        if self.path == '/many': self.wfile.write(b'<section><button>Other</button></section>'*1200)
        if self.path == '/big': self.wfile.write(b'<!--' + b'x'*5000000 + b'-->')
        if self.path == '/pending': self.wfile.write(b'<img src=/hang>')
    def do_POST(self):
        self.server.sent.append(time.time_ns()/1e6)
        self.send_response(200)
        self.end_headers()

server = http.server.ThreadingHTTPServer(('127.0.0.1',0), Site)
server.sent = []
url = f'http://127.0.0.1:{server.server_port}'
threading.Thread(target=server.serve_forever,daemon=True).start()

class Agent:
    def __init__(self, path):
        self.path = path
        self.temp = tempfile.TemporaryDirectory()
        self.home = pathlib.Path(self.temp.name)
        self.times = collections.defaultdict(list)
        ask = ['sh', '-c', 'cat >/dev/null; date +%s%N >> "$BLOODLINE_HOME/yes"; echo yes']
        (self.home/'config.json').write_text(json.dumps(dict(maxJobs=20, ask=ask)))
        self.cli('a','session','--engine','chrome')
        self.run('await open("SITE"); await page.click("#b"); return 1')
    def cli(self, thread,*args):
        return subprocess.check_output([self.path,*args,'--thread',thread],
            env=dict(PATH=os.environ['PATH'],HOME=str(self.home),BLOODLINE_HOME=str(self.home)),
            text=True,stderr=subprocess.STDOUT,timeout=60)
    def run(self, code, thread='a'):
        out = self.cli(thread,'run',code.replace('SITE',url))
        try: return json.loads(next(l for l in out.splitlines() if l.startswith(("{","[")) and not l.startswith("[page:") or l.isdigit()))
        except Exception: raise ValueError(out[:500])
    def bench(self):
        sample = self.run("""
          await open("SITE")
          const t={}, start=Date.now()
          for (const [k,f] of Object.entries({
              click:()=>page.click('#b'), fill:()=>page.fill('#f','Ana'),
              select:()=>page.selectOption('select','B'), check:()=>page.check('#c'),
              upload:()=>page.setInputFiles('#u',{name:'hi.txt',buffer:'hi'})
          })) {const now=Date.now(); await f(); t[k]=Date.now()-now}
          const [move,down,click]=await page.evaluate(()=>{
            if(f.value!=='Ana'||document.querySelector('select').value!=='B'||!c.checked||u.files.length!==1||times.length!==3) throw Error('miss')
            return times
          })
          return {...t,move:move-start,down:down-move,up:click-down,settle:t.click+start-click}
        """)
        for k,v in sample.items(): self.times[k].append(v)
        for k in ['big','pending','stream','disabled','cover','late','many','slow','panel','blood']:
            ms, ok, calls, polls, events = self.run("""
              const k='CASE'
              if(k==='blood') await open('SITE')
              else await page.goto('SITE/'+(['stream','slow'].includes(k)?'':k),{waitUntil:'domcontentloaded'})
              await page.evaluate(k=>{
                if(k==='slow'||k==='blood')document.querySelector('a').href='/slow'
                if(k==='panel'){b.parentNode.setAttribute('aria-disabled','true');setTimeout(()=>b.parentNode.removeAttribute('aria-disabled'),173)}
                if(k==='disabled'){b.disabled=true;setTimeout(()=>b.disabled=false,91)}
                if(k==='cover'){const d=document.createElement('div');d.style='position:fixed;inset:0';document.body.append(d);setTimeout(()=>d.remove(),109)}
                if(k==='late')b.onclick=()=>setTimeout(()=>document.body.insertAdjacentHTML('beforeend','<button id=second>Next</button>'),87)
              },k)
              // Count only scheduling in the agent, not the web page.
              let calls=0,polls=0,events=0
              const ask=globalThis.__ask
              globalThis.__ask=(id,op,...args)=>{
                if(op==='cdp')calls++
                if(op==='sleep' && args[0]==='5')polls++
                if(op==='landing')events++
                ask(id,op,...args)
              }
              const start=Date.now()
              if(k==='many')await page.getByRole('button',{name:'Try'}).click()
              else await page.click(['stream','slow','blood'].includes(k)?'a':'#b')
              if(k==='late')await page.click('#second')
              const ms=Date.now()-start
              globalThis.__ask=ask
              const ok=await page.evaluate(k=>k==='stream'?!!document.querySelector('#end'):(k==='slow'||k==='blood')?location.pathname==='/slow':times.length===3,k)
              return [ms,ok,calls,polls,events]
            """.replace('CASE',k),'blood' if k=='blood' else 'a')
            if k in ['slow','many']:
                self.times[k+" CDP"].append(calls)
            if k in ['slow','blood']:
                self.times[k+' 5ms timers'].append(polls)
                self.times[k+' commit waits'].append(events)
            self.times[k+" misses"].append(int(not ok))
            self.times[k].append(ms)
        server.sent = []
        start,clicked,end = self.run("""
          await open('SITE')
          await page.evaluate(()=>b.onclick=()=>fetch('/post',{method:'POST',body:'test'}))
          const start=Date.now()
          await approve('#b','Local test')
          return [start,await page.evaluate(()=>times[2]),Date.now()]
        """)
        sent, = server.sent
        self.times['approve-sent'].append(sent-start)
        yes = int((self.home/'yes').read_text().splitlines()[-1])/1e6
        for key,v in zip(['hold','press','question','yes-sent','after'],[end-start,clicked-start,yes-clicked,sent-yes,end-sent]):
            self.times[key].append(v)
    def busy(self, pool):
        def one(i):
            t = 'busy'+str(i)
            self.cli(t,'session','--engine','chrome')
            return self.run("await open('SITE');await page.click('#b');return page.evaluate(()=>times.length)",t)
        start=time.monotonic()
        assert list(pool.map(one,range(20)))==[3]*20
        self.times['20'].append((time.monotonic()-start)*1000)
    def score(self):
        result = self.run("""
          const results=[]
          for(let mode=0;mode<5;mode++)for(let i=1;i<=4;i++){
            await open('SITE/test'+mode+'-'+i)
            await page.evaluate(([mode,i])=>{
              window.count=[0,0]
              const pinned=b
              document.onclick=e=>count[+(e.target!==pinned)]++
              const d=document.createElement('div')
              d.style='position:fixed;inset:0'
              if(mode===0)b.onmouseenter=()=>b.style.marginLeft=i*70+'px'
              if(mode===1)b.onmousemove=()=>{b.onmousemove=null;document.body.append(d);setTimeout(()=>d.remove(),i*23)}
              if(mode===2)b.onmouseenter=()=>b.replaceWith(b.cloneNode(true))
              if(mode===3){b.disabled=true;setTimeout(()=>b.disabled=false,i*41)}
              if(mode===4){document.body.append(d);setTimeout(()=>d.remove(),i*32)}
            },[mode,i])
            let refused=false
            try{await page.click('#b',{timeout:1500})}catch{refused=true}
            const [hit,miss]=await page.evaluate(()=>count)
            results.push(miss || hit>1?'wrong':hit?'hit':refused?'stop':'empty')
          }
          return results
        """)
        print(self.path,collections.Counter(result),flush=True)
        for i in range(4):
            result = self.run("""
              await open("SITE/moving"+INDEX)
              await page.evaluate(i=>{
                window.hit="stop"
                document.onclick=e=>{hit=e.target===b?"hit":"wrong";fetch("/test",{method:"POST"})}
                b.onmouseenter=()=>b.style.marginLeft=(i+1)*90+"px"
              },INDEX)
              try {await approve("#b","Moving target")}catch{}
              return [await page.evaluate(()=>hit)]
            """.replace("INDEX",str(i)))
            print("held move",result,flush=True)

agents=[]
try:
    agents=[Agent(path) for path in sys.argv[1:]]
    for a in agents: a.score()
    for _ in range(int(os.getenv('N','9'))):
        for a in agents: a.bench()
    with concurrent.futures.ThreadPoolExecutor(20) as pool:
        for _ in range(int(os.getenv('N','9'))):
            for a in agents: a.busy(pool)
    for a in agents:
        print(a.path,'median ms', {k:round(statistics.median(v),2) if "misses" not in k else sum(v) for k,v in a.times.items()})
finally:
    for a in agents: a.cli('a','stop','--force')
