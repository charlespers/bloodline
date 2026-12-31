# Reading public pages

Use `bloodline read URL` or the agent's read tool. Nothing is installed.
Lightpanda needs to be on PATH and support a private Unix socket. It runs
without telemetry.

For a separate headless browser, use `bloodline session --engine lightpanda`
or the same engine in the agent's session tool. Then use `bloodline run`
as usual. This browser only reads. No saved sign-ins, secrets or approvals.
A site can still act on a GET. Use a Chrome session for actions or accounts.

Run `bloodline status`. Under `reads`, look for the site, the browser that
worked and why. On a new site, try Lightpanda if present, Blood, then
Chrome. On localhost, try Blood before Lightpanda. Each came first for
memory among browsers in its column below. A page needs text, no reported
script error and controls. A long static article
doesn't need controls. A short page with links can still be a loading screen.
Late changes and errors the browser doesn't report can fool this check.

The next read starts with the winner. If it fails, other browsers get a turn.
After a day, check again from the start. The daemon keeps up to 128 site origins
(no paths or queries) and shows the latest 20. Forget clears these choices.
Forget and site blocks also drop cached pages for continuing a read.
Selected excerpts and password pages don't teach it. A public refusal ends
the read. Local test apps may require another browser.

A fresh run starting with `await open("https://…")` or `page.goto("https://…")`
can use the same choice. A computed address, saved tab, explicit engine,
task or routine keeps its usual browser. Scripts aren't replayed.

Lightpanda can open another tab before it tells us. It cannot reach any
address directly here. Only intercepted HTTP(S) GETs go through curl.
No cookies or custom request headers go with them. Resources over 8 MiB
and more than eight at once can fail. Some pages need Chrome.

## Page check, 2026-12-30

`cargo bench --bench engines -- --public` on Linux. Without `--public`,
only the local exams run. Python 3.12.3, Blood Browser 0.1.11,
Lightpanda 1.0.11 with curl 8.5.0, Chrome 159.0.8154.112, bloodline 0.3.0.

| Engine | Public /60 | ms | MiB | Exams /75 | ms | MiB |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| HTTP | 60 | 97.9 | 16 | 63 | 3.0 | 12 |
| Blood | 60 | 365.1 | 78 | 64 | 21.2 | 32 |
| Lightpanda | 60 | 418.4 | 66 | 64 | 20.0 | 35 |
| Chrome | 60 | 542.0 | 493 | 65 | 128.6 | 332 |

One pass. Five URLs each on 12 public hosts, mostly documentation.
First job per site across three exams. No clicks. Same check on HTTP HTML
and the DOM at load: 200, title, 40 nonspace body characters and a link
or control. Navigation alone can pass. This doesn't test script errors,
late changes, frames, shadow trees or whether controls work.

Medians include misses. Time covers fetching and checking, not browser
startup or Markdown. Memory at return, not peak: Python HTTP process or
daemon and browser tree (PSS, RSS where unavailable). Each browser gets
a fresh read-only context. Shared processes and network caches can affect
the figures. HTTP doesn't run scripts. It is a comparison, not a browser.
