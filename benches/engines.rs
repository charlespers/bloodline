//! cargo bench --bench engines -- --public. No outside traffic without --public.
#[path = "../tests/common/mod.rs"]
mod common;
use common::Home;
use scraper::{ElementRef, Html, Selector};
use serde::Deserialize;
use serde_json::json;
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::time::Instant;

const PUBLIC: &str = "
doc.rust-lang.org book/ std/ cargo/ reference/ edition-guide/
docs.python.org 3/ 3/tutorial/ 3/library/ 3/library/functions.html 3/howto/
go.dev doc/ doc/effective_go ref/spec blog/ learn/
www.sqlite.org index.html lang.html docs.html about.html datatype3.html
www.iana.org / domains domains/reserved numbers protocols
www.rfc-editor.org rfc/rfc9110.html rfc/rfc9111.html rfc/rfc9112.html rfc/rfc9113.html rfc/rfc9114.html
www.w3.org / standards/ WAI/ about/ news/
www.kernel.org / category/releases.html category/about.html category/signatures.html releases.html
www.postgresql.org / docs/ docs/current/ docs/current/tutorial.html about/
nodejs.org api/ api/fs.html api/path.html api/http.html api/url.html
developer.mozilla.org en-US/docs/Web en-US/docs/Web/CSS en-US/docs/Web/HTML en-US/docs/Web/JavaScript en-US/docs/Web/API
www.python.org / about/ downloads/ doc/ community/
";

// Python runs the existing three independent sites. Take the first job per site, in file order.
const EXAMS: &str = r#"
from importlib import import_module
servers=[]
for n in ('','2','3'):
    base='tests.exam'+n
    s=getattr(import_module(base+'.sites'),'Exam'+n+'Server')()
    servers.append(s)
    seen=set()
    for j in import_module(base+'.jobs').build_jobs():
        if j.site not in seen: print(s.base_url+j.path)
        seen.add(j.site)
print('', flush=True)
input()
assert not any(s.state.writes for s in servers)
for s in servers: s.close()
"#;

// One warm HTTP client, with no browser or cookie jar. A robots failure skips all four.
const HTTP: &str = r#"
import sys,json,socket,urllib.request,urllib.robotparser,urllib.parse,urllib.error
socket.setdefaulttimeout(10)
rules={}
for line in sys.stdin:
    url=line.strip()
    host=urllib.parse.urlsplit(url).netloc
    if url.startswith('https:') and host not in rules:
        r=urllib.robotparser.RobotFileParser('https://'+host+'/robots.txt')
        try: r.read()
        except OSError: pass
        rules[host]=r
    if host in rules and not all(rules[host].can_fetch(a,url) for a in ('*','Blood','Lightpanda','Python-urllib')):
        print('skip',flush=True)
        continue
    try:
        print('start',flush=True)
        with urllib.request.urlopen(url,timeout=10) as f:
            status=f.status
            html=f.read(4<<20).decode('utf8','replace')
    except urllib.error.HTTPError as e: status,html=e.code,''
    except (OSError,ValueError): status,html=0,''
    pss=next(int(l.split()[1]) for l in open('/proc/self/smaps_rollup') if l.startswith('Pss:'))
    print(json.dumps([status,html,pss//1024]),flush=True)
"#;

#[derive(Default, Deserialize)]
struct Page(u16, String, u64);
#[derive(Default)]
struct Score {
    ok: usize,
    refused: usize,
    ms: Vec<u128>,
    mb: Vec<u64>,
}

fn judge(page: Page, score: &mut Score, start: Instant) -> bool {
    let Page(status, html, memory) = page;
    let doc = Html::parse_document(&html);
    let select = |s| Selector::parse(s).unwrap();
    let title = doc.select(&select("title")).next().map(|t| t.text().collect::<String>().to_lowercase()).unwrap_or_default();
    let hidden = select("script,style,noscript,template,[hidden],[aria-hidden=true]");
    let visible = |e: ElementRef| !e.ancestors().filter_map(ElementRef::wrap).chain([e]).any(|a| hidden.matches(&a));
    let text = doc.select(&select("body")).next().map_or(0, |body| {
        body.descendants()
            .filter_map(|n| Some((n.value().as_text()?, ElementRef::wrap(n.parent()?)?)))
            .filter(|(_, e)| visible(*e))
            .flat_map(|(t, _)| t.chars())
            .filter(|c| !c.is_whitespace())
            .take(40)
            .count()
    });
    let control = doc.select(&select("a[href],button,input:not([type=hidden]),textarea,select,[role=button],[role=link]")).any(visible);
    let refusal = matches!(status, 401 | 403 | 406 | 429 | 503)
        || ["captcha", "just a moment", "access denied", "verify you are human"].iter().any(|s| title.contains(s));
    let ok = !refusal && status == 200 && !title.trim().is_empty() && text == 40 && control;
    score.ok += usize::from(ok);
    score.ms.push(start.elapsed().as_micros());
    score.mb.push(memory);
    eprint!(" {status}:{}us/{memory}MiB{}", score.ms.last().unwrap(), if ok { "" } else { "-miss" });
    refusal
}

fn browser(h: &Home, engine: &str, url: &str, score: &mut Score) -> bool {
    let session = h.cli("bench", &["session", "--read-only", "--engine", engine]);
    if engine == "lightpanda" && session.contains("not found") {
        score.refused += 1;
        eprint!(" missing");
        return false;
    }
    assert!(session.contains(&format!("Engine: {engine}, read-only")), "{session}");
    h.cli("bench", &["session", "resume"]);
    let code =
        format!("const r=await page.goto({},{{timeout:10000}}); return JSON.stringify([r.status(),await page.content(),0])", json!(url));
    let start = Instant::now();
    let out = h.run_with("bench", &code, &["--limit", "12", "--max", "6000000"]);
    let mut page: Page = out.lines().find_map(|s| serde_json::from_str(s).ok()).unwrap_or_default();
    let elapsed = start.elapsed();
    page.2 = h.status()["memoryMb"].as_u64().unwrap();
    let refused = judge(page, score, Instant::now() - elapsed);
    h.cli("bench", &["session", "--close"]);
    refused
}

fn main() {
    if std::env::args().any(|s| s == "--test") {
        return;
    }
    let mut exams = Command::new("python3").args(["-B", "-c", EXAMS]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let local: Vec<_> = BufReader::new(exams.stdout.take().unwrap()).lines().map_while(Result::ok).take_while(|s| !s.is_empty()).collect();
    assert_eq!(local.len(), 75);
    let mut http = Command::new("python3").args(["-c", HTTP]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let mut reader = BufReader::new(http.stdout.take().unwrap()).lines().map(|s| s.unwrap());
    let names = ["http", "blood", "lightpanda", "chrome"];
    let homes: [Home; 3] = std::array::from_fn(|_| Home::new(json!({})));
    let mut suites = vec![("exam", local)];
    if std::env::args().any(|s| s == "--public") {
        let mut urls = Vec::new();
        for row in PUBLIC.trim().lines() {
            let mut fields = row.split_whitespace();
            let host = fields.next().unwrap();
            urls.extend(fields.map(|path| format!("https://{host}/{}", path.trim_start_matches('/'))));
        }
        assert_eq!(urls.len(), 60);
        suites.push(("public", urls));
    }
    for (set, urls) in suites {
        let mut scores: [Score; 4] = Default::default();
        for url in &urls {
            eprint!("{url}");
            writeln!(http.stdin.as_mut().unwrap(), "{url}").unwrap();
            let mut skip = reader.next().unwrap() == "skip";
            for (i, score) in scores.iter_mut().enumerate() {
                if skip {
                    score.refused += 1;
                    eprint!(" skipped");
                } else if i == 0 {
                    let start = Instant::now();
                    skip = judge(serde_json::from_str(&reader.next().unwrap()).unwrap(), score, start);
                } else {
                    skip = browser(&homes[i - 1], names[i], url, score);
                }
            }
            eprintln!();
        }
        for (engine, mut s) in names.into_iter().zip(scores) {
            s.ms.sort();
            s.mb.sort();
            let mid = s.ms.len() / 2;
            if !s.ms.is_empty() {
                println!(
                    "{set} {engine}: {}/{} ({} skipped) median {:.1} ms, {} MiB",
                    s.ok,
                    urls.len(),
                    s.refused,
                    s.ms[mid] as f64 / 1000.,
                    s.mb[mid]
                );
            } else {
                println!("{set} {engine}: skipped");
            }
        }
    }
    drop(http.stdin.take());
    assert!(http.wait().unwrap().success());
    writeln!(exams.stdin.as_mut().unwrap()).unwrap();
    assert!(exams.wait().unwrap().success());
}
