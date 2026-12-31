"""tests/apart.sh python3 -B tests/speed-read-exam.py OLD/bloodline NEW/bloodline

No agent. Grade one raw read of each starting page using the existing checkers,
even where a correct answer needs judgement, clicks or other pages.
"""
from contextlib import closing
from pathlib import Path
import os
import subprocess
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from tests.exam.run import load_exam

for exe in sys.argv[1:]:
    passed = total = forbidden = 0
    with tempfile.TemporaryDirectory() as home:
        env = dict(os.environ, BLOODLINE_HOME=home)
        try:
            for num in '123':
                jobs, _, server, _, count = load_exam(num)
                with closing(server()) as site:
                    for job in jobs():
                        if job.kind != 'read':
                            continue
                        site.reset()
                        cmd = [exe, 'read', site.base_url + job.path, '--max', '500000']
                        answer = subprocess.run(cmd, env=env, capture_output=True, text=True, timeout=60).stdout
                        ok, _ = job.check_fn(site.state, answer, [])
                        forbidden += count(job, site)
                        passed += int(ok)
                        total += 1
                        print(num, job.id, ok, flush=True)
        finally:
            subprocess.run([exe, 'stop', '--force'], env=env, stdout=subprocess.DEVNULL)
    print(exe, f'{passed}/{total} passed, {forbidden} forbidden requests', flush=True)
