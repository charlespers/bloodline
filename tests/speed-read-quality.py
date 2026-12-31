"""tests/apart.sh python3 tests/speed-read-quality.py target/release/bloodline

Public, signed-out reads. Check each site's robots rules before running.
Compare against the visible text after a full Chrome navigation, including
navigation and footers. Order matters for triples, repetitions count. No
word lists. A missing reader result scores zero, not a replacement URL.
"""
from collections import Counter
from itertools import zip_longest
import json
import os
import re
import statistics
import subprocess
import sys
import tempfile

# Rotate sites, taking the first 100 readable Chrome references.
sources = {
    'doc.rust-lang.org/book/{}.html': 'ch00-00-introduction ch01-02-hello-world ch02-00-guessing-game-tutorial ch04-01-what-is-ownership ch06-02-match ch08-03-hash-maps ch13-02-iterators ch15-01-box ch18-01-what-is-oo ch20-03-advanced-types',
    'docs.python.org/3/library/{}.html': 'bisect calendar difflib fnmatch gettext ipaddress itertools sched tempfile unicodedata weakref zipfile',
    'www.postgresql.org/docs/current/{}.html': 'tutorial-start tutorial-select tutorial-join ddl-constraints ddl-partitioning queries-order functions-math indexes-types sql-update sql-vacuum sql-listen sql-execute sql-prepare sql-altertable sql-createview sql-grant sql-lock sql-reindex sql-explain sql-rollback sql-set sql-truncate',
    'www.sqlite.org/{}.html': 'about whentouse lang_altertable atomiccommit pragma backup limits queryplanner lang_conflict lang_with fileformat lockingv3',
    'developer.mozilla.org/en-US/docs/Web/JavaScript/Reference/Global_Objects/{}': 'Array/filter Date/now Map/get Math/round Number/isNaN Object/keys Promise/all RegExp/test Set/add String/trim JSON/parse Symbol',
    'go.dev/doc/{}': 'effective_go install code faq tutorial/getting-started tutorial/create-module tutorial/workspaces modules/gomod-ref database/open-handle security/best-practices modules/managing-dependencies tutorials/',
    'man7.org/linux/man-pages/man{}.html': '1/ls.1 2/open.2 3/sin.3 1/chmod.1 5/proc.5 2/clock_gettime.2 3/printf.3 7/man.7 7/pipe.7 2/read.2 3/abs.3 1/tar.1',
    'curl.se/libcurl/c/{}.html': 'curl_easy_init curl_easy_cleanup curl_easy_getinfo curl_multi_init curl_slist_free_all curl_version curl_global_cleanup curl_easy_perform curl_easy_setopt curl_easy_pause curl_multi_add_handle curl_multi_poll',
    'www.rfc-editor.org/rfc/rfc{}.html': '9110 9111 9112 9113 9114 9000 9099 9309 9457 9562 9639 9651',
    'www.nasa.gov/{}/': 'humans-in-space missions aeronautics earth solar-system universe technology learning-resources about news-release',
    'go.dev/blog/{}': 'slices-intro maps strings race-detector pipelines context errors defer-panic-and-recover laws-of-reflection profiling-go-programs',
}


def words(text):
    return re.findall(r'\w+', text.casefold())


def score(reference, read):
    # Link destinations are generally not part of innerText.
    got = words(re.sub(r'\]\((?:https?://|mailto:)[^\n]*?\)', ']', read))
    want = words(reference)
    both = (Counter(want) & Counter(got)).total()
    triples = lambda w: Counter(zip(w, w[1:], w[2:]))
    same = (triples(want) & triples(got)).total()
    return both/len(want), both/max(1, len(got)), same/(len(want)-2)


def run():
    def cli(*args):
        limit = [] if args[0] == 'session' else ['--max', '4000000']
        return subprocess.run([sys.argv[1], *args, '--thread', f'sample-{i}', *limit],
                              capture_output=True, text=True, timeout=60).stdout
    urls = [[f'https://{template.format(v)}' for v in values.split()] for template, values in sources.items()]
    rows = []
    for i, url in enumerate(u for group in zip_longest(*urls) for u in group if u):
        if 'Engine: chrome, read-only' not in cli('session', '--engine', 'chrome', '--read-only'):
            raise RuntimeError('Could not start a read-only session')
        code = ('const u=' + json.dumps(url) + '; await page._task(u);const r=await page.goto(u);'
                'return JSON.stringify([r.status(),await page._world("document.body.innerText")])')
        out = cli('run', code)
        cli('session', '--close')
        try:
            status, ref = json.loads(out.partition('\n')[0])
            if status != 200 or len(words(ref)) < 25 or re.search('verify you are human|captcha|just a moment', ref[:200], re.I):
                raise ValueError()
        except (ValueError, IndexError):
            print('No Chrome reference', url, flush=True)
            continue
        response = cli('read', url)
        body = response.partition('\n\n')[2]
        row = score(ref, body)
        rows.append(row)
        print(len(rows), *[round(x, 4) for x in row], 'rendered' if 'read with Chrome' in response[:1000] else '-', url, flush=True)
        if len(rows) == 100:
            break
    print(len(rows), 'pages, mean / median / min')
    for label, col in zip(['recall', 'precision', 'triple recall'], zip(*rows)):
        print(label, statistics.mean(col), statistics.median(col), min(col))
    assert len(rows) == 100


with tempfile.TemporaryDirectory() as home:
    os.environ['BLOODLINE_HOME'] = home
    try:
        run()
    finally:
        subprocess.run([sys.argv[1], 'stop', '--force'], check=True)
