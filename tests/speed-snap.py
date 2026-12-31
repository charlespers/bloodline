"""tests/apart.sh python3 tests/speed-snap.py /tmp/before target/release/bloodline
Pass one binary for a baseline. Optional tiktoken counts o200k tokens.
"""
import json
import os
import re
import subprocess
import sys
import tempfile
import threading
import time
from contextlib import ExitStack
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from statistics import median

try:
    import tiktoken
    encoding = tiktoken.get_encoding('o200k_base')
except ImportError:
    encoding = None


class Site(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_GET(self):
        if self.path == '/hang':
            self.server.done.wait()
            return
        data = self.server.pages.get(self.path, '').encode()
        self.send_response(200)
        self.send_header('Content-type', 'text/html;charset=utf-8')
        self.send_header('Content-length', str(len(data)))
        self.end_headers()
        self.wfile.write(data)


class Agent:
    def __init__(self, stack, binary):
        home = Path(stack.enter_context(tempfile.TemporaryDirectory()))
        (home / 'config.json').write_text('{"maxJobs":20}')
        env = dict(PATH=os.environ['PATH'], HOME=os.environ['HOME'], BLOODLINE_HOME=str(home))
        self.status = lambda: json.loads(subprocess.check_output([binary, 'status'], env=env))
        stack.callback(subprocess.run, [binary, 'stop', '--force'], env=env, stdout=subprocess.DEVNULL)
        self.server = stack.enter_context(subprocess.Popen(
            [binary, 'mcp'], env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True))

    def call(self, code, name='run', count=1):
        for i in range(count):
            args = dict(code=code, max=2000000) if name == 'run' else dict(engine=code)
            params = dict(name=name, arguments=args, _meta=dict(threadId=f't{i}'))
            req = dict(jsonrpc='2.0', method='tools/call', params=params, id=i+1)
            print(json.dumps(req), file=self.server.stdin, flush=True)
        for _ in range(count):
            r = json.loads(self.server.stdout.readline())['result']
            text = r['content'][0]['text']
            if r.get('isError'):
                raise RuntimeError(text[:500])
        return text.split('\n[page:')[0]


def rows(n):
    return '<table>' + ''.join(
        f'<tr><td>Order {i}<td><button>View details</button><td><button>Print</button>'
        for i in range(n)) + '</table>'


def measure(agents, code, count=1):
    timings = [[] for _ in agents]
    for _ in range(10):
        for agent, times in zip(agents, timings):
            start = time.perf_counter()
            text = agent.call(code, count=count)
            times.append(1000 * (time.perf_counter() - start))
            if code == 'snap()':
                assert 'Nothing changed' in text, text[:100]
            if 'find:' in code:
                assert 'Print' in text and 'Order 0' in text, text[:100]
    for times in timings:
        print(f'{median(times[1:]):8.2f}', end='')
    print(flush=True)


def bench():
    pages = {f'/rows{n}': rows(n) for n in [5, 110, 1100, 5555]}
    pages['/5MB'] = ('<p>' + 'Long lines of text. ' * 50) * 5000 + '<button>End</button>'
    pages['/never'] = rows(30) + '<img src="/hang">'
    pages['/inbox'] = '<output>0</output>' + ''.join(
        f'<article>Thread {i} — München <a href="/msg/{i}">Read</a>'
        f'<button>Mute</button><button>Archive</button></article>'
        for i in range(430))
    pages['/20'] = rows(75)
    with ThreadingHTTPServer(('127.0.0.1', 0), Site) as site, ExitStack() as stack:
        site.done, site.pages = threading.Event(), pages
        threading.Thread(target=site.serve_forever, daemon=True).start()
        stack.callback(site.shutdown)
        stack.callback(site.done.set)
        agents = [Agent(stack, binary) for binary in sys.argv[1:]]
        assert agents
        for engine in ('blood', 'chrome'):
            for a in agents:
                a.call(engine, 'session', 20)
            for path in pages:
                count = 20 if path == '/20' else 1
                url = f'http://127.0.0.1:{site.server_port}{path}'
                for a in agents:
                    a.call(f"await open('{url}', {{waitUntil:'domcontentloaded'}}); return 1", count=count)
                modes = [('full', 'snap({full:true})'), ('same', 'snap()')]
                if path == '/inbox':
                    modes.append(('edit', "await page.evaluate(()=>document.querySelector('output').textContent++); return snap()"))
                for mode, code in modes:
                    print(f'{engine} {path:10} {mode}', end='', flush=True)
                    measure(agents, code, count)
                for a in agents:
                    status = a.status()
                    assert len(status['threads']) >= count
                    memory = Path(f"/proc/{status['pid']}/smaps_rollup")
                    if memory.exists():
                        print('daemon PSS (KiB)', re.search(r'Pss: +(\d+)', memory.read_text())[1])
                    if path != '/5MB':
                        default = a.call('snap({full:true})')
                        text = a.call('snap({full:true,max:2000000})')
                        if 'more characters in ' in text:
                            raise ValueError('clipped')
                        tokens = len(encoding.encode_ordinary(text)) if encoding else '-'
                        refs = lambda s: len(re.findall(r'\[e\d+\]', s))
                        print(refs(default), 'of', refs(text), 'refs shown at default max;', len(text.encode()), 'bytes', tokens, 'tokens total')
                if path == '/rows5555':
                    for a in agents:
                        a.call("""await page.evaluate(()=>{
                            const m=document.createElement('main');
                            document.body.appendChild(m);
                            m.appendChild(document.querySelector('table'));
                        }); return snap()""")
                    print(f'{engine} {path:10} find', end='', flush=True)
                    measure(agents, "snap({find:'Print'})")


if __name__ == '__main__':
    bench()
