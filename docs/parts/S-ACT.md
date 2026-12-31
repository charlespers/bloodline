# Clicks and navigation

In a task, ask for a step on a page. From the command line or MCP, use
`run` with `await page.click(selector)` or `await approve(locator, reason)`.
There are no new operations or settings.

- An ordinary click can aim again at the same node if hover moves or
  covers it. It never retries mouse down. A replacement needs a new look.
  Chrome listens for page changes during longer waits. A timer still
  catches changes made by CSS alone.
- For a held press, Chrome hovers behind the request gate and checks the
  original node, reviewed facts and hit point before pressing. If the
  page changed, open it again. In a hidden tab behind a popup, Chrome
  delays pointer moves until the press. There we skip the move but
  still check the target. A user edit still requires the replacement
  request to match the reviewed edit.
- After a click or Enter, a navigation that has started can wake the
  script when it commits. A commit is not the end of parsing. Chrome
  checks the document too. If the next page times out, check what
  happened before pressing again.

A page can still change between the last check and delivery of input,
or change its own behavior on mouse down. A click is not proof of a send.
For work scheduled later by the page, wait for the specific result, e.g.
`await snap({expect:{output:"Saved"}})`. There is no general signal that
a page has finished reacting. The request windows and approval rules
are unchanged.

## Measure

Save a release build from before the change as /tmp/old. Build this one
with `cargo build --release`. From the repository run:

    tests/apart.sh python3 tests/speed-S-ACT.py /tmp/old target/release/bloodline

This uses temporary homes, loopback pages, a made-up upload and a local
yes command. Both programs run the same cases in turn. Timings are
medians in ms. The 20-way case includes CLI startup, session selection,
opening and clicking. The slow navigation also counts 5 ms timers in
the agent. The movement score counts hits on the original node, wrong
or repeated hits, stops and silent misses separately.
