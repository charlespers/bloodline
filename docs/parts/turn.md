# Fewer trips to the model

Start a task in the panel as usual. Name the page and give the field values.
The plan sees how to batch known edits and submit with one `press` after
`read`. It can use the updated page instead of calling again just to look.
It still has to see new controls before using them. Check each request
before saying yes. A model can still stop too early or take extra steps.

A long outline is partial. A panel task cannot run JavaScript or open a
local result file. It can use visible filters if allowed. If important rows
are missing, narrow the page yourself and attach the relevant text.

For a terminal agent, `read` gets public Markdown outside the session.
Use `run` for controls. For a known result, wait for the text that proves
it is ready, not a number of seconds or every image on the page:

```js
await open(url,{waitUntil:'domcontentloaded'})
return snap({expect:{output:/^Ready /}})
```

This checks one visible output. Replace the selector and pattern for the
site. Don't use it as proof that a whole page loaded or a write succeeded.
No new tools, front operations or permissions.

## Measuring

Keep the old binary before building the new one. From the repository root:

```
tests/apart.sh python3 tests/speed-turn-local.py OLD NEW
```

Nine alternating pairs through Chrome and MCP. Same text check, default
open vs the recipe above. Tests the recipe, not whether agents choose it.

These commands **use both signed-in plans**. Supply the remaining allowance
for each invocation. Only local exam sites and synthetic data.

```
tests/apart.sh python3 tests/speed-turn.py --plans --budget 40 OLD
tests/apart.sh python3 tests/speed-turn.py --plans --budget 110 OLD NEW
```

First command: five development jobs. Second: two old/new pairs per
reserved job, fresh task and daemon each time. Time starts at task creation,
after connecting the plan. First and review are seconds to the first tool
status and first question. Tokens include cached input. The exam estimates
model calls from browser calls and answered questions. Tool discovery,
parallel calls or internal retries can fool that estimate. The budget guard
counts observed tool starts too, not the provider's internal rounds.
Check the site scores, not just whether a task said it was done.

To reproduce the prompt experiment, use the baseline and f6d7f05.
The shorter private prompt cost two extra calls over ten held-out trials
and did not improve the score. It was dropped. The terminal example
and partial-page notices are separate from that experiment.
