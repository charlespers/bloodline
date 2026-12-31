# The first words of an answer

Choose a connected plan below the panel's text box. Type a task and press
Enter. Reply the same way. This uses `task.new`, `task.send` and the existing
watch on `task:ID`. No new setting or permission.

For a small recurring decision, open **Routines**, describe it and click the
plan next to **Plan**. Pick a model you have tried on the work. Choose
**Reads only** if it needs no changes. Review the terms before turning it
on. **Run now** uses the saved choice (`routine.put` or `routine.set`, then
`routine.run`). Use a new task each time for independent decisions. If
appending to a task, match its plan, model and access. We don't infer which
model is good enough or switch plans when the requested model disappears.

## What stays ready

- One recent process per plan, up to two for each program. No extra
  speculative turns. Idle entries expire after a minute, checked every ten
  seconds, or sooner under memory pressure.
- Codex can start different threads on one server. We still check the
  account, sandbox and tool list. Claude can reuse a process only for
  the same conversation, account check, model, instructions and tools.
  Switching access starts a different process with a fresh tool key.
- Read-only turns don't advertise the write tool. Drafts advertise no tools.
  The daemon still checks permissions on every call.
- Initial whitespace waits for visible text, not the other way round.
  If nobody is listening when the first text comes, it's in the first
  saved message. A panel joining an existing stream can still wait up
  to a second for a complete prefix. Tables wait for validation. A browser
  action without confirmation can hold the answer until the turn ends.

## Measure locally

Build both versions with `cargo build --release`. Keep separate copies
of the binaries as OLD and NEW. Use a private display for Chrome.

```sh
tests/apart.sh python3 tests/speed-S-TASK.py OLD NEW
tests/apart.sh env DISPLAY=:7 node tests/speed-S-TASK.mjs OLD NEW
tests/apart.sh env DISPLAY=:7 PAGES=1 node tests/speed-S-TASK.mjs OLD NEW
tests/apart.sh unshare -rn python3 tests/speed-S-TASK.cli.py NEW
```

The first two alternate 11 times. The socket test includes plain replies,
a space then a word, a large attachment, an unread tab, switching accounts,
a routine and 20 tasks at once. The Chrome test measures Enter to the next
frame with visible text. Its stand-in waits for that frame before finishing.
With PAGES it sends one unsplit word after receiving text from a 5 MB tab
or a tab that never finishes loading. The last command starts the installed
CLIs offline with empty homes. None measures signed-in network or model time.
