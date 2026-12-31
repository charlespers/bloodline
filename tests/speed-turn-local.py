"""Measure two read recipes through real MCP. Local pages only. No plan."""
import json
import os
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from statistics import median
import subprocess
import sys
import tempfile
import threading
import time


class Site(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        if self.path == '/hang':
            self.connection.recv(1)  # Chrome closes this when it leaves the page
            return
        body = b'<output>Loading</output>'
        if self.path.startswith('/large/'):
            body += b'<p>' + b'a ' * 2_500_000 + b'</p>'
        if self.path.startswith('/stalled/'):
            body += b'<img src="/hang">'
        delay = 200 if self.path.startswith('/late/') else 0
        body += (f"<script>addEventListener('DOMContentLoaded',()=>setTimeout(()=>"
                 f"document.querySelector('output').textContent='Ready {self.path}',{delay}))</script>").encode()
        self.send_response(200)
        self.send_header("Content-Type", "text/html")
        self.end_headers()
        self.wfile.write(body)


def measure(binary, mode, base):
    with tempfile.TemporaryDirectory() as home:
        env = dict(PATH=os.environ["PATH"], HOME=home, BLOODLINE_HOME=home)
        try:
            private = subprocess.check_output(
                [binary, "task-mcp"], input=b'{"id":1,"method":"tools/list"}\n',
                env=dict(env, BLOODLINE_SCOPE="demo", BLOODLINE_FRONT=home+"/bloodline.front"))
            with subprocess.Popen([binary, "mcp"], env=env, stdin=-1, stdout=-1, text=True) as p:
                def send(i, method, **params):
                    print(json.dumps(dict(id=i, method=method, params=params)), file=p.stdin, flush=True)

                def receive():
                    r = json.loads(p.stdout.readline())
                    assert not r["result"].get("isError"), r
                    return r["id"], r["result"]

                send(1, "tools/list")
                tools = {t["name"]: t["description"] for t in receive()[1]["tools"]}
                recipe = f"await open(url{mode}); return snap({{expect:{{output:/^Ready /}}}})"
                if mode:
                    assert recipe in tools["run"]
                send(2, "tools/call", name="session", arguments={"engine": "chrome"})
                receive()
                result = {"task_list_bytes": len(private), "public_descriptions": sum(len(t.encode()) for t in tools.values())}
                for case in ("small", "late", "large", "stalled", "twenty"):
                    count = 20 if case == "twenty" else 1
                    start = time.monotonic()
                    for i in range(count):
                        code = recipe.replace("url", repr(f"{base}/{case}/{i}"))
                        send(i, "tools/call", name="run", arguments=dict(tab=str(i), code=code))
                    for _ in range(count):
                        i, r = receive()
                        assert f'Ready /{case}/{i}' in r["content"][0]["text"], r
                    result[case] = round(time.monotonic() - start, 3)
                return result
        finally:
            subprocess.run([binary, "stop", "--force"], env=env, stdout=subprocess.DEVNULL)


if __name__ == "__main__":
    old, new = (Path(arg).resolve(strict=True) for arg in sys.argv[1:])
    with ThreadingHTTPServer(("127.0.0.1", 0), Site) as site:
        threading.Thread(target=site.serve_forever, daemon=True).start()
        results = {"old": [], "new": []}
        for _ in range(9):
            for side, binary, mode in [("old", old, ""), ("new", new, ",{waitUntil:'domcontentloaded'}")]:
                row = measure(binary, mode, f"http://127.0.0.1:{site.server_port}")
                print(side, row, flush=True)
                results[side].append(row)
        for side, rows in results.items():
            print(side, "median", {k: median(r[k] for r in rows) for k in rows[0]})
