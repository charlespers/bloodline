"""TMPDIR=/dev/shm PANEL=:7 tests/apart.sh python3 tests/speed-last.py /tmp/before /tmp/all9 .
Pass checkout directories with target/release/bloodline built. N=1 for smoke.
Times in ms, fresh HOME and daemon each round (not a cold filesystem cache).
"""
import collections
import http.server
import json
import math
import os
from pathlib import Path
import runpy
import statistics
import subprocess as sp
import sys
import tempfile
import threading
from time import monotonic as now, sleep

task = runpy.run_path(str(Path(__file__).with_name('speed-S-TASK.py')))['daemon']
story = b'<title>Ready</title>' + b'<p>A page about a local library and its books.</p>' * 60
outline = b'<title>Ready</title>' + b'<div><button>Print</button></div>' * 5000
form = b'<title>Ready</title><input id=f><button id=b>Go</button><script>document.getElementById("b").onclick=()=>document.title=document.getElementById("f").value</script>'


class Site(http.server.BaseHTTPRequestHandler):
    protocol_version = 'HTTP/1.1'
    disable_nagle_algorithm = True

    def do_GET(self):
        body = {'/form': form, '/big': outline}.get(self.path, story)
        self.send_response_only(200)
        self.send_header('Content-Type', 'text/html')
        self.send_header('Content-Length', str(len(body)))
        self.send_header('Cache-Control', 'no-store')
        self.end_headers()
        self.wfile.write(body)


http.server.ThreadingHTTPServer.request_queue_size = 100
server = http.server.ThreadingHTTPServer(('127.0.0.1', 0), Site)
threading.Thread(target=server.serve_forever, daemon=True).start()
site = f'http://127.0.0.1:{server.server_port}'

panel = """
import {Chrome, until, sleep} from './tests/panel.chrome.mjs'
import {Fake} from './tests/panel.fake.mjs'
const home = process.env.BLOODLINE_HOME
const d = new Fake(home)
await d.open()
for(let i=0;i<1000;i++) d.task({id:'m'+i,title:'Task '+i,state:i<6?'working':'done',changed:Date.now()/1000-i})
const c = await Chrome.start({home})
try {
  const p = await c.open('task.html?panel',[400,900])
  await until('tasks',()=>p.run("document.querySelectorAll('.row').length>6"))
  const first = await until('paint',()=>p.run("performance.getEntriesByName('first-contentful-paint')[0]?.startTime"))
  await sleep(400)
  await p.run(`addEventListener('keydown',e=>requestAnimationFrame(()=>{
    const c=new MessageChannel()
    c.port1.onmessage=()=>window.shown=performance.now()-e.timeStamp
    c.port2.postMessage(0)
  }),{once:true})`)
  await p.key('a')
  const letter = await until('letter',()=>p.run("document.activeElement.value==='a' && window.shown"))
  console.log(JSON.stringify({first, letter}))
} finally { await c.close(); await d.close() }
process.exit(0)
"""


def sample(root, home):
    binary = root / 'target/release/bloodline'
    env = dict(PATH=os.environ['PATH'], HOME=str(home), BLOODLINE_HOME=str(home))
    row = {}

    def time(key, fn, *args):
        start = now()
        result = fn(*args)
        row[key] = (now()-start)*1000
        return result

    def cmd(*args):
        p = sp.run([binary, *args, '--thread', 'test'], env=env, text=True, stdout=-1, timeout=60)
        assert p.returncode == 0, p.stdout[:300]
        return p.stdout

    def visit(path):
        return cmd('run', f"await open('{site}/{path}');return page.title()")

    def status():
        return json.loads(cmd('status'))

    try:
        time('fresh', cmd, 'ws', 'task.list')
        assert 'Ready' in time('Blood', visit, 'form')
        for n in (1, 20, 200):
            batch = 20 if n == 200 and not (root/'tests/speed-read.py').exists() else n
            urls = [f'{site}/{n}/{i}' for i in range(n)]
            out = time(f'read{n}', lambda: ''.join(cmd('read', *urls[i:i+batch]) for i in range(0,n,batch)))
            assert out.count('local library') == 60*n, out[:300]
        action = """await page.fill('#f','Ana');await page.click('#b');
                    await page.waitForFunction(()=>document.title==='Ana');return page.title()"""
        assert 'Ana' in time('act', cmd, 'run', action)
        assert 'Ready' in visit('big')
        assert 'Print' in time('snap10k', cmd, 'run', 'snap()')
        cmd('session', '--close')
        start = now()
        cmd('session', '--engine', 'chrome')
        assert 'Ready' in visit('form')
        row['Chrome'] = (now()-start)*1000
        cmd('run', """page.evaluate(()=>{for(let i=0;i<1500;i++)localStorage[i]='x'.repeat(100)})""")
        cmd('session', 'stop')
        assert '1500' in time('wake', cmd, 'run', 'page.evaluate(()=>localStorage.length)')
        cmd('stop', '--force')
        cmd('ws', 'task.list')
        base = status()
        start = now()
        with sp.Popen([binary,'mcp'], env=env, stdin=-1, stdout=-1, text=True) as p:
            def send(i, method, **params):
                print(json.dumps(dict(id=i, method=method, params=params)), file=p.stdin, flush=True)

            send(100, 'initialize', protocolVersion='2024-11-05', capabilities={}, clientInfo=dict(name='bench',version='1'))
            assert 'result' in json.loads(p.stdout.readline())
            row['mcp'] = (now()-start)*1000
            start = now()
            for i in range(50):
                send(i,'tools/call',name='run',arguments=dict(code=f"await open('{site}/{i}');return page.title()"),_meta=dict(threadId=f't{i}'))
            for _ in range(50):
                answer = json.loads(p.stdout.readline())
                assert 'Ready' in answer['result']['content'][0]['text'], answer
            row['50Blood'] = (now()-start)*1000
            sleep(2)
            row['MiB/thread'] = (status()['memoryMb']-base['memoryMb'])/50

            def cpu(pid):
                ticks = {}
                for t in Path(f'/proc/{pid}/task').iterdir():
                    try:
                        ticks[t.name] = int((t/'schedstat').read_text().split()[0])
                        for child in (t/'children').read_text().split():
                            ticks.update(cpu(child))
                    except OSError:
                        pass
                return ticks

            t, c = now(), cpu(base['pid'])
            sleep(2)
            end = cpu(base['pid'])
            row['idle ms/s'] = sum(end[k]-v for k,v in c.items() if k in end)/1e6/(now()-t)
    finally:
        cmd('stop', '--force')

    with task(binary) as measure:
        rows = collections.defaultdict(list)
        measure('codex','new',rows)
        row['word'] = rows['total'][0]*1000
    with tempfile.TemporaryDirectory() as tmp:
        pe = dict(os.environ, BLOODLINE=str(binary), BLOODLINE_HOME=tmp, DISPLAY=os.environ['PANEL'])
        row.update(json.loads(sp.check_output(['node','--input-type=module','-e',panel], cwd=root, env=pe, timeout=45)))
    return row


runs = {Path(p).resolve(): [] for p in sys.argv[1:]}
for _ in range(int(os.getenv('N','20'))):
    for root, history in runs.items():
        with tempfile.TemporaryDirectory() as tmp:
            row = sample(root, Path(tmp))
        print(root, json.dumps(row), file=sys.stderr, flush=True)
        history.append(row)
print('median/p95'.ljust(18), *(p.name.rjust(18) for p in runs))
for key in row:
    print(key.ljust(18), end=' ')
    for history in runs.values():
        vs = sorted(r[key] for r in history)
        print(f'{statistics.median(vs):8.2f}/{vs[math.ceil(.95*len(vs))-1]:<9.2f}',end=' ')
    print()
