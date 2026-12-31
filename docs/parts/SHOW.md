# Record a job

He does a job once in a tab. From then on it runs by its name, without a model, in a browser of its own, and asks him before it sends.

## How he reaches it

- **Record a job** in Find (Ctrl+K), behind ⋯, or after `/`. He opens the starting page beside the panel, presses **Record**, does the job, presses **Done** and gives it a name. What he sends while recording is really sent.
- `/name` and Enter opens a job he has. He fills in the fields and presses **Run**.
- **For several at once** takes up to ten rows pasted from a sheet, or from a table of his (**Copy** there). With headings, they say which column is which, and others are left out.
- **On a schedule** keeps what is filled in and runs at that time ("every weekday at 9"). Times that were missed become one run. A time that comes while it runs is skipped.
- **For your agents** makes the job a tool `show_NAME` for agents outside. One may ask to start it with values of its own. He says yes to that first, and again to each send. It can't start, answer, schedule or change one.

## What one yes covers

Before anything is typed the page is shut: whatever it tries to send is refused or held. A press lets one request be held, and the card shows all of it. For several rows one card shows every request in full. The yes counts for exactly these, each with a receipt of its own, one after the other. **Leave out row 2** takes the card back and shows a new one. If the rows would go to different places or press different buttons, it stops. So it does when the site refuses one or doesn't answer.

When a button has another name than before, he can let a connected plan pick from the names on the page: one question, without tools and without his values. He sees the new name before it is kept, once per run.

## In the store

`show_job`: name, steps (kind, name of the control, row, input), starting address, the run, the schedule with its values. A step has no value, no script and no place in the page. A run that is cut off by a restart ends there and doesn't go on by itself. Forgetting a word takes every job that has it. It keeps no pictures: what a task did is on its tape (TAPE.md), which holds values and goes after 14 days, while a job holds none and stays.

## Limits

- Not signed in. So a job behind a sign-in can't run yet. When he keeps one, the starting page is opened once without a sign-in, and he reads right away whether its first step is there. One site, only the page itself and not its frames, up to 40 steps. The first address has no `?` or `#`.
- Buttons, links, checkboxes, calendar days and ordinary fields, by their visible names. Two with the same name in the same row stop it. Fields for passwords and codes end a recording.
- A file goes along once and by hand, up to 16 MB. Its copy stays for a day.
- Names of buttons, fields and rows come from the page, and can hold something private.
- The first page loads before the page is shut, so a site that acts on being opened does so.
- "The site took it" is its answer to the request, and no proof that the job is done.

Operations: `show.*` in [WORKSPACE.md](../WORKSPACE.md). Watch `show`. Code: `src/workspace/parts/show.rs`, `ext/show.js` (runs in the page), `ext/panel/show.js`. Tests: `tests/show.mjs`.
