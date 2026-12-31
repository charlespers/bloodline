# Opening a page for its first outline

Use the existing `run` tool in a thread, or the command line:

```sh
bloodline run 'await open("https://example.org"); return snap()'
```

Tasks that open a page use the same wait. There is no new operation or setting.

- Default `open` waits for parsing. It normally waits for the load event too,
  for up to four more seconds. Deferred scripts and load handlers can supply
  the answer. A stuck download must not hold the tab forever.
- Plain HTML can give an outline while illustrations download. The check
  rules out scripts, removed nodes, inline handlers, frames and stylesheets.
  Pictures still load. Screenshots and pointer targeting wait on the
  remaining picture budget, including in a later run in the same document.
- If the page says it is busy, looks like an empty app or shows a loading
  message, give it up to 1.5 seconds to fill in. Pending fetch or XHR in
  the main frame gets up to 1.5 seconds too. No fixed wait for quiet.
- Explicit `waitUntil` and `page.goto` keep their own rules. Use
  `await open(url, {waitUntil:'load'})` for direct measurements of layout.

These are signals, not proof. Background requests and lingering busy flags
can cost time. A timer with no loading sign, work inside another frame, or
an update after a deadline may still be missing. For a known result, check
it directly: `return snap({expect:{'#price':/^[$][0-9]/},timeout:5000})`.

An address can have effects even on a GET. No speculative opens, spare tabs,
blocked media, or sharing connections across thread contexts.

## Reproduce

Save a release build from before the change as /tmp/open-old. Build again:

```sh
cargo build --release
tests/apart.sh python3 tests/speed-open.py /tmp/open-old target/release/bloodline
tests/apart.sh python3 tests/speed-open.py /tmp/open-old target/release/bloodline --exam
cargo test --test open
```

Local servers and real browsers. The first command after the build alternates
warm MCP calls, nine per case per build. It checks a different ticket each
time. Times include returning the result. The busy case times twenty together.
Connections count client ports for the main document. The exam checks for
specific strings in the first outline, not completion of a model task.
