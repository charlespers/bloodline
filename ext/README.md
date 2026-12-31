# The panel

One page, `task.html`, as side panel, tab and small window. Plain ES modules, no build step. `docs/WORKSPACE.md` is the contract with the daemon. This is what the panel expects beyond it. All of it may be missing: then that part is left out.

| What | Where | Shape |
| --- | --- | --- |
| What goes with a message | `data` of `task.new` and `task.send` | `{"attach":[…],"skills":["weekly-report"]}` |
| – a tab | in `attach` | `{"kind":"tab","tab":12,"title","url","text":BLOB,"selection"}`. `"unread":true` when Chrome didn't let us read it. Title, text and selection come from the page. |
| – others | in `attach` | `{"kind":"group","title","tabs":[…]}`, `{"kind":"task","id","title"}`, `{"kind":"project","id","title"}` |
| Which model answered | `data.model` of an agent's message | shown when it isn't the one he chose |
| A tab an agent wants in his Chrome | live, scope `tabs` | `{"task":"t1","open":"https://…"}`. It opens quietly in the task's group and closes 15 minutes after the task ends, unless he looked at it. |
| Colours | `desk.state`, and live in scope `desk` | `{"theme":{"mode","colors":{"bg":"#101418","fg","accent","ask","bad"}}}`, six digits each |
| Everything held | `agents.state`, and kind `agents` in scope `asks` | `{"paused":true}` |
| A choice | in an ask | `"note"` is shown below its label |
| How long he looked at a question | `ask.answer` | `"took"`, in seconds |

Kept with `draft.put` under a place of their own: `ask:ID` (an answer he is writing), `tabs:PROJECT` (a project's tabs), `tidy` (his rules for tabs).

`sw.js` holds a connection only while a task runs. One that is always open would keep the daemon from ever ending.

The page tools put their files in `page/` and replace `sw-page.js`. `node tests/panel.mjs [part of a name]…` runs the tests in a real Chrome.
