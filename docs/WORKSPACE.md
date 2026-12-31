# The workspace

What you see of your agents, on Linux: a panel in your own Chrome, questions you can answer from anywhere, tasks on your own AI plans, routines, memory. All of it lives in the bloodline daemon. Chrome, the bar, the command line and MCP are views.

## Decided

1. **His own Chrome plus an extension.** No browser of our own. Chrome 159 already has vertical tabs, tab groups and split view, and an extension can control the last two. So a task with tabs in his Chrome is a tab group, and we build no second tab list.
2. **The daemon owns everything that lasts.** Extension storage is a cache for the first paint.
3. **Steps in his name happen in bloodline's Chrome**, where the outgoing request can be held and shown to him. In his own tabs the extension reads, and fills in what he can see. It never presses Send, Pay, Publish or Delete there. No `debugger` permission, because it puts a warning bar on every window.
4. **His AI plans run only through the official, signed-in tools** (`claude`, `codex`, `agy`). Nobody reads, copies or passes on their tokens. Work that starts by itself uses a plan only after he has turned that on for the routine, having seen the vendor's rule. Checks for "did it change" never use a model.
5. **Installed by policy**, in a file of our own with `ExtensionInstallForcelist`. Never set `ExtensionSettings`: Omarchy 4 does, and Chrome keeps only one of the two.
6. **Honest limits.** Any program running as him can reach the sockets and files. We keep honest agents from mistakes, and hostile pages from giving orders. We don't claim more.

## Hostile text

Text from a page, mail, file, title or model is data. It is shown with `textContent`, never as HTML. It reaches a model inside marks that say where it came from. It can't add a button, choose a recipient, change what a task may do, start a skill, write memory or answer a question. Facts read from the page are shown apart from what the agent says.

## Modules

`src/workspace/parts/NAME.rs`, or a folder of that name. Each has a `Module`: its tables, its operations, and what it starts. `parts.rs` already lists them all. Rules:

- `Op::Read` must be quick. `Op::Write` may carry a `"key"`: the same key twice is done once. Anything over 50 ms is `Op::Slow`.
- `Caller::Agent` never answers a question, widens access, or turns on a routine.
- Change the store only in `ws.change(|tx, changes| …)`, and `changes.add(scope, kind, id, now)` for everything a front end shows. Never wait for a process, the network or another lock inside it.
- Migrations: add, never edit one that was merged.
- Hold `ws.hold("why")` while something must keep the daemon alive. An idle daemon ends after ten minutes, and that is wanted: routines wake it through systemd.
- Times are seconds since 1970, as numbers. Ids are text.
- Match the code around you: short, plain names, comments only for what the code can't say. `cargo fmt`, `cargo clippy --all-targets` without warnings. No new crate without a good reason.

## Talking to it

One JSON object per line on `bloodline.front`, or through `bloodline native-host` from Chrome, or `bloodline ws OP JSON` by hand.

```
{"id":1,"op":"task.list","arg":{}}            → {"id":1,"ok":[…]}  or  {"id":1,"error":{"code":"missing","message":"…"}}
{"id":2,"op":"watch","arg":{"scopes":["tasks","asks","task:t1"]}} → {"id":2,"ok":{"protocol":1,"version":"…","seq":41}}
{"seq":42,"scope":"tasks","kind":"task","id":"t1","now":{…}}     a change that is in the store; now is null when it is gone
{"scope":"task:t1","live":{"message":7,"add":"some te"}}          passing: text as it is written, never stored in this form
```

Watch first, then load. After a disconnect: connect, watch, load again. There is no replay. A client that falls 2,000 lines behind is cut off. Requests are up to 256 KB and answers to Chrome up to 1 MB, so pictures and page texts go through `blob.put` and `blob.get`, 128 KB at a time.

### Front operations

Send an object as `arg`. Match replies by outer `id`, not by order. In the table **R** reads, **W** accepts an optional `arg.key` (text) for retries, and **S** may reply later and does not deduplicate. **P** is connection state. A key belongs to one operation and one set of arguments. Reuse with different input gives `conflict`. A saved reply survives a restart, but a crash between action and reply storage can lose that protection. Check current state before retrying. On a request carrying data read from Chrome, also send `pages` **outside** `arg`, with the number from `desk.state.pages` at capture.

Fields below are JSON keys, not positional arguments. `?` means optional, `[]` an array, `+` additional fields, `/` alternatives. Leave out unused fields; most operations reject extras. Text unless the name or value indicates a number, flag, object or array. Missing associations can be null. Times are Unix seconds. The outer `id` identifies a call; `arg.id` identifies a record. Message ids, document numbers and routine memory versions are integers.

| Operation | Mode | Arguments | Value of `ok` |
| --- | --- | --- | --- |
| `hello` | P | profile? (Chrome id, up to 64 bytes); first message | {protocol,own}; own says that it is the browser of `bloodline browser`; no reply without a call id. First profile allowed, others may get `unpaired` |
| `watch` | P | scopes[] (nonempty; trailing * matches prefixes) | {protocol,version,seq,forgot}; replaces the preceding watch. `forgot` is when something was last erased: throw away every copy kept from before it, also on a live change of kind `forgot` in `tasks` |
| `show.list` | R | — | [{name,url,status,running,due}] recorded jobs. Front only, like all that follow. See parts/SHOW.md |
| `show.get` | R | name | {name,url,steps[],run,status,schedule,due,rows[],shared} |
| `show.save` | W | name, url, steps[{kind,label,row?,input?}] | {}. Kinds: click, submit, link, and with an input text, email, date (YYYY-MM-DD), number, select, file (blob) |
| `show.drop` | W | name | {} |
| `show.run` | S | name, rows[object] | {run}; watch show and load show.get again |
| `show.stop` | W | name, run | {} |
| `show.schedule` | W | name, schedule (empty stops), rows?[object] | {due}; local time |
| `show.share` | W | name, shared (boolean) | {}; offers it to agents as the tool show_NAME |
| `task.local` | R | text, tab? (a web tab goes with it) | "memory" (no page needed), "watch" (address only) or null. Only checks words. Does not read the page or run a task |
| `task.list` | R | project?, archived?=false, limit?=200 (max 1000) | Task[], newest change first |
| `task.get` | R | id, before? (exclusive message id), limit?=50 (max 200) | {task:Task,messages:Message[],more}; oldest message first. Use its id as `before` for the next page |
| `task.new` | W | text?, title?, project?, engine?, model?, access?=guard, source?=user, data? | Task. Nonblank text starts the first turn |
| `task.set` | W | id, title?, project?, engine?, model?, access?, archived?, seen? (true marks read) | Task. Empty project or model clears it; a new plan or model applies to future messages, new access at once: to the turn under way, its open site and sign-in questions, and the messages behind it |
| `task.send` | W | id, text, data?, now? (try to steer instead of queueing) | {message} with the new message number. Watch the task for delivery |
| `task.stop` | W | id | Task; cancels active work and queued messages |
| `task.resume` | W | id | {message}; front only, continue a stopped Claude or Codex conversation read-only. No action or queued message is replayed. Resolve unknown receipts first. For routines use run.resume |
| `project.list` | R | — | Project[] including archived |
| `project.put` | W | name, id?, folder? (whole path of a directory, or from ~), archived?=false | Project, replaces by id |
| `draft.get` | R | place (task id or new), text?, data? (last two ignored) | {text,data}; empty string and {} if absent |
| `draft.put` | W | place, text?="", data?={} | {}; both empty removes it |
| `blob.put` | S | data (base64), id? (omit first time), at?=0 (byte offset), type? (MIME), name?, last?=false | {id,size}; send parts in order, last=true to finish. Max 64 MiB total |
| `blob.get` | R | id, at?=0 | {type,name,size,at,data,last}; completed uploads only |
| `app.list` | S | task? or project?, refresh? | [{service,via,mode,read:tool names[],ask:tool names[],account?,origin?,binding?,why?}]. Connect Codex first. Account is the plan; binding identifies its linked app |
| `app.allow` | W | task or project, service (gmail/slack/notion/github/calendar), mode (none/read/ask), binding (from app.list, omit to revoke) | {task or project,service,mode}. Default none. What a project allows holds for personal tasks, now and later, unless a task says otherwise. A task no survives moves. Only permissions in force when you send a message and still valid when used count. Page actions and agent messages do not borrow them. Ask includes reads. Task access still applies |
| `app.access` | R | — | [{task,project,service,mode}] Everything he allowed. One of task and project is null |
| `app.search` | S | service, query, limit?=5 (max 8), task? (requires permission if given) | {items:[{service,title,id,time (nullable),text}],why?}. Front only. A user search without task gives no task access. Attach a selected result with kind app |
| `engine.list` | R | — | Engine[] from the last checks |
| `engine.check` | S | id? | Engine for one id, otherwise Engine[]. Does not opt in |
| `engine.enable` | S | id, enabled?=true, reference? and capCents? (API only), base?, model?, upstreams?[] (OpenRouter only) | Engine or `blocked`. Connect only after the user chooses |
| `engine.preview` | S | id? (task, else engine? and model?), text?, data?, remove?[] (zero-based attachment indices) | {destination,billing,engine,model,data,notes,input}; `input` is the text as it goes out. Pass back the selected plan and returned data including review |
| `engine.handoff` | W | id (stuck task), engine, text, model?, review? | {engine,model,access,input,review}; repeating with review creates a read-only Task. Changed preview: `stale` |
| `engine.later` | S | id (stuck task), cancel?=false | {at}; the refused message goes again, once, soon after the plan’s reset. Uses the plan without him, so say so first. Cancel takes it back |
| `engine.tool` | S | scope, call, name, input (private task MCP only) | Text from read, ask, press, propose or app. Never a panel control |
| `engine.cancel` | W | scope, call (private task MCP only) | {}; withdraws the tool's outstanding question |
| `ask.question` | W | title, words, choices[], default? | {id}; choices and safe default as below |
| `ask.list` | R | — | Open Question[], oldest first |
| `ask.get` | R | id | Question including closed ones |
| `ask.answer` | W | id, hash, choice, text?, took? (seconds), grant? (false/true or 1–10) | {}; `stale` if changed or closed. For a free answer send choice="text" plus text |
| `grant.list` | R | task? | [{id,task,total,remaining,revoked,to}] with uses left |
| `grant.revoke` | W | id | {} |
| `site.list` | R | — | Blocked origin strings[] |
| `site.access` | R | — | [{id,routine,name,origin}] Standing reads allowed from a routine question. Front only. No sign-in or actions |
| `site.revoke` | W | id | {} Takes back a routine read permission. Front only. Blocking the site or deleting the routine also removes it |
| `site.block` | W | origin (exact HTTPS origin or HTTP localhost or 127.0.0.1), blocked?=true | {}; removes reviewed copies when blocking |
| `snapshot.allow` | W | task, origin, worker, account, scope (once/task), text (1–32768 bytes) | {id} for this reviewed copy |
| `snapshot.read` | S | id, task, origin, worker, account | {origin,untrusted:true,text}; once consumes it |
| `receipt.list` | R | task?, state?, before? (exclusive made time), query? (words anywhere in the request) | Receipt[], newest first, up to 100. With a task alone also what he said yes to and what never left, as state `unsent` |
| `receipt.resolve` | W | id, outcome (sent/not-sent) | {}; only after checking an unknown result, otherwise `stale` |
| `receipt.undo` | S | id (receipt with a live offer; front only) | {id} of a new action question. One attempt, no grants or retries |
| `agents.state` | R | — | {paused} |
| `agents.pause` | S | — | {paused:true}; stops tasks and browsers, persists on restart |
| `agents.go` | S | — | {paused:false}; does not replay work |
| `thread.list` | R | — | [{id,source,title,folder,delivery:{receipt,status}?,state,line,since,changed,asks:[ids]}], up to 300. States: working, asking, idle, stuck, done; T3 can also report queued, stopped or failed |
| `thread.act` | S | id, action (open/stop/nudge), text? (for nudge) | T3: {url} or {}. A terminal takes open only: {shown:true}, or {why,command?} where its window can’t come forward |
| `thread.hooks` | S | add? (true puts them in place; front only) | {state,names[],running[]}. Whether Claude Code and Codex in terminals tell of themselves: none (neither is here), fine, missing or old. `running` are those at work in a terminal now that don’t |
| `thread.page` | S | id, folder, text, data (untrusted page text), picture? (JPEG blob), whole? (text/plain blob, when `data` is only the start), pages (also outside arg); or id and cancel (receipt) | {receipt} or {} on cancellation. See thread.list delivery: sending, accepted, queued (it works), waits (he has to write in its terminal), hook (it has it), read (a turn has ended with it), cancelled, expired or unknown. An idle Codex is started with `codex queue`, an idle Claude Code by the hook that rests beside it. Waits up to an hour, in memory |
| `thread.diagnose` | S | engine, model?, text, report, pages (also outside arg) | New read-only Task. The report goes to the first turn only. The answer and the plan’s own records can contain excerpts |
| `thread.hook` | S | vendor (claude/codex), event (hook_event_name, session_id and vendor fields), pid? (needed when waiting), repeat?, interactive? | null or {hookSpecificOutput}. Terminal hook only. A visible panel watches terminal to take Claude questions. Without that at the desk, or for Codex, thread.list shows the question in line for a terminal answer |
| `thread.ask` | W | source (thread:KEY), text and choices?[] OR questions:[{text,choices?[]}] | {id,state:"open"}; up to six questions, ten choices each |
| `thread.check` | R | source, id | {id,state,choice,label,text}; only questions from this thread |
| `claim.list` | R | — | Claim[] |
| `claim.take` | S | owner, resource (site URL, login:name or absolute folder), release? | Claim + held flag (wait if false) or {released}; ten-minute claim |
| `port.list` | S | port?, logs? (front only, for one port; include recent errors from redirected output) | [{port,address,pid,folder,root,branch,agent,project,name,errors?}] |
| `branch.compare` | S | id (watch branch:ID), pid and port from port.list, path (no query or fragment) | {} after live {rows:[{branch,folder,url?,agent?,why?}]} then {index,picture? (JPEG),why?} per server. Stops when unwatched |
| `qa.check` | S | url (HTTP or HTTPS, no credentials, query or fragment), pages? (also outside arg for Chrome), press? (exact origin: his yes to press and type on a site that isn’t on his computer) | {url, looked (true: nothing was pressed or typed), paths:[{width, steps, blocked, findings:[{after,kind,what,where,picture,source?}]}],spec}. Front only. Pictures are temporary JPEG blobs |
| `t3.status` | R | — | {port,state,why} |
| `t3.connect` | S | port (0 disconnects) | {port,state,why}; watch threads for changes |
| `routine.list` | R | project?, enabled?, kind? | Routine[] |
| `routine.get` | R | id | Routine |
| `routine.put` | S | Routine input below | Routine; replaces by id, and keeps its own task, runs and notes |
| `routine.propose` | S | Routine input for a new routine | Disabled Routine with proposal_ask; consent comes from the user |
| `routine.set` | S | id, any optional Routine input fields except kind and trigger, deleted? (false brings it back), next_due? | Routine or {id,deleted:true} |
| `routine.run` | S | id, force? (skip page change check) | Run or short status (below); a digest trigger returns a Digest |
| `routine.try` | S | id OR unsaved Routine input fields | Dry-run preview without sending or saving: {check,prompt,tokens_estimate,access,blockers,model_called:false} |
| `routine.preview` | R | schedule, tz?, now? (integer), count?=3 (1–20) | {tz,schedule:parsed,next:[{at,local,utc}]} |
| `routine.tick` | S | id?, reason?=timer | {now,reason,fired:[],next_timer}; checks due work |
| `routine.alerts` | R | routine?, limit? | [{id,routine,kind,message,at}] |
| `routine.budget` | R | — | {caps,defaults,tz,usage:{day,week},stopped,stopped_reason,how_to_continue} |
| `routine.budget.set` | W | runs_day?, runs_week?, minutes_run?, minutes_day?, minutes_week?, tokens_day?, tokens_week?, cents_day?, cents_week?, tz?, reset? | Updated global budget view |
| `routine.digest` | W | action?=build (build/list/pending), title?, routine?, project?, limit? | Digest for build, Digest[] without items for list, {pending:count} for pending |
| `routine.memory.get` | R | id (routine), version? | {routine,path,content,sha256,bytes,max_bytes,versions:[{id,sha256,note,at,bytes}]} |
| `routine.memory.put` | W | id, content, append?, note? | {routine,path,version,sha256,bytes,diff,content} |
| `routine.memory.rollback` | W | id, version? | Same as routine.memory.put |
| `routine.wait` | S | task, kind?=page, url?, selector?, render?, match?, text?, folder?, glob?, watch_task?, states?[], repo?, pr?, on?, checks?, version?, header?, field?, status?, pid?, host?, port?, every?, note? | Routine. Kinds: page, file, task, mail, pr, deploy, process, port. Match: change, contains, not_contains, absent, exact |
| `routine.waits` | R | task?, all?=false | Routine[] of waits |
| `routine.unwait` | S | id | {id,cancelled:true} |
| `eye.list` | R | — | Eye[], the newest first: what he watches on pages. Front only, as all of eye: it can hold what his own pages say. See [parts/eye.md](parts/eye.md) |
| `eye.propose` | S | page (complete blob: HTML from `ext/eye-read.js`, with the thing marked; consumed), part? (the words he marked) | {place,kind,value,shown,name,title,offers:[{is,words,than}]}. `than` is a limit he may change, empty where he has to write words, or null |
| `eye.put` | S | url, place, kind, value and name from eye.propose, is and than? from one of its offers, title? | Eye, after the first look. `lost` or `note` says what is different without him |
| `eye.set` | S | id, seen?, login? (true lends his sign-in for that site to each look) | Eye |
| `eye.look` | S | id | Eye, after a look now |
| `eye.drop` | W | id, undo? | {} or Eye. Can be undone until the daemon starts again |
| `run.list` | R | routine?, status?, limit?=50 (max 500) | Run[], newest first |
| `run.get` | R | id | Run |
| `run.report` | W | id or task, status (running/done/failed/interrupted), summary?, error?, tokens_in?, tokens_out?, cost_cents?, diff?, diff_blob?, checkpoint?, offline? | Run. For engines, not a panel acknowledgement |
| `run.resume` | S | id or task | New Run for interrupted work; otherwise `conflict`. Check receipts first |
| `memory.privacy` | R | — | Privacy + default_categories |
| `memory.privacy.set` | W | paused?, snapshot_mode? (all_safe/allowlist), block?, unblock?, allow_snapshot?, disallow_snapshot? (domains) | Privacy |
| `memory.privacy.check` | R | url, incognito?, has_password? | {allowed,reason,scrubbed_url,domain,scrubbed,snapshot_allowed} |
| `memory.scope.list` | R | — | {default,rules:[{agent,facts,project,notes,history,chats,updated}]} |
| `memory.scope.set` | W | agent, facts?, project? (id/name/"none"/null), notes?, history?, chats?, reset? | Agent scope rule or {agent,reset:true} |
| `memory.audit` | R | agent?, since?, limit?=100 (max 500) | [{id,at,agent,op,query,hits:[ids],allowed}], last 30 days |
| `memory.list` | R | scope?, project?, routine?, site?, state?=active (active/proposed/all), limit?=200, offset?=0 | Fact[], as many as fit in 1 MB. Ask again with offset until it is empty |
| `memory.get` | R | id | Fact |
| `memory.put` | S | body, id?, title?, scope?, project?, routine?, site?, source?, propose?, from_page? | Fact. Web sources are proposals; from_page=true is forbidden |
| `memory.accept` | S | id, title?, body?, scope?, project?, routine?, site? | Fact |
| `memory.drop` | S | id, undo? (true for a spoken note: restores what it replaced, unless edited or forgotten) | {deleted:id} |
| `memory.search` | S | Search input | Search result across kinds |
| `tide.save` | S | document, seen, url, title, text, x, y, pages (also outside arg) | {id} of a tab that is put away. Found with memory.search only=shelf, taken away by history.forget. The same words of a page are kept once, other versions three times |
| `tide.get` | R | id | {url,x,y,text}. Front only |
| `memory.pick` | R | query?, project?, limit?=20 (max 50) | {query,ms,items:[{kind,id,title,subtitle,chars,tokens,ts,...}]}; `@`-box picker for pages, notes, facts |
| `memory.tabs` | W | tabs?[], groups?[] | {tabs,groups}; live in memory only, never written to disk, incognito dropped |
| `memory.pack` | S | task?, project?, site?, query?, max_tokens?=1500 (max 4000) | {pack,tokens,facts:[ids],trust_tiers:[]} |
| `memory.project` | S | project (id or name) | {id,name,folder,agents_md,claude_md,memory_file,facts:Fact[],pack,tokens} |
| `memory.vault.list` | R | — | [{id,name,path,kind,read_only,made,synced,notes}] |
| `memory.vault.add` | S | path, name?, kind? | {id,name,path,kind,read_only} + Sync counts |
| `memory.vault.drop` | W | id | {deleted:id} |
| `memory.vault.sync` | S | id? (omit for all) | Sync counts {indexed,updated,unchanged,removed,ms} |
| `memory.note.get` | R | id or path | {path,vault_id,title,tags,links,frontmatter,read_only,trust,text} |
| `memory.doctor` | R | — | {counts,live_tabs,live_groups,vaults,tombstones,db_bytes,wal_bytes,shm_bytes,memory_files_bytes,disk_bytes,snapshot_raw_bytes,snapshot_compressed_bytes,last_import,last_vault_sync,last_sync,paused,blocked_domains,private,rebuild}; `private` counts lines of his files that agents don’t get |
| `memory.rebuild` | S | — | {rebuilt,ms,counts}; rebuilds search index from stored data |
| `memory.sync.status` | R | — | {enabled,path,last_sync,conflicts} |
| `memory.sync.set` | W | path (whole path of a folder, or from ~; "" to disable). Compared each time the daemon starts | {enabled,path} |
| `memory.sync` | S | — | {synced,path,exported,imported,forgotten,conflicts,ms}; plain-file sync for Git/Syncthing |
| `schema.list` | R | — | Schema[] |
| `schema.get` | R | id or name | Schema |
| `schema.put` | W | name, fields[], id?, strict?=true | Schema; upsert by name |
| `schema.drop` | W | id or name | {deleted:id}; deletes its batches too |
| `record.check` | W | schema, rows or text, save?, task?, routine?, source? | {valid,accepted,batch_id,rows,errors:[{row,field,code,message,got}]}; row is zero-based. Invalid rows save nothing |
| `record.list` | R | schema? (id or name), task?, routine?, limit?=50 (max 500) | Batch[] |
| `record.get` | R | id | Batch + rows[] |
| `history.put` | S | url, title?, at?, kind?=history (history/bookmark), text?, blob?, dwell_s?, incognito?, has_password?, folder?, pinned? | {recorded:false,reason} or {recorded:true,id,doc_id,url,domain,scrubbed,snapshot,dwell_skipped,deduplicated,changed} |
| `history.get` | R | id or url, wrap? | {doc_id,kind,id,url,title,site,trust,ts,visit_count,pinned,folder}; snapshot adds text, body_len, compressed_len, content_hash, captured_at, has_prev and optional envelope |
| `history.search` | S | Search input | Search result; defaults to history, bookmark and snapshot |
| `history.forget` | S | url, domain, query, since, until or all:true; include_chats?, block?, preview?, review? | {forgotten,history,snapshots,versions,memory,messages,drafts,tasks,asks,receipts,unsettled,other,requests,blobs,tombstones}. A query means all of its words. Includes chats by default for url/domain/query. With preview nothing changes, and it adds what:{pages,facts,chats}, stays:{notes,settings,files,backups} and review; with that review it is `stale` if anything else matches by then |
| `history.pin` | S | id or url, pinned?=true | {id,url,pinned} |
| `history.diff` | S | id or url | {id,url,title,changed,current_at,prev_at,diff,added_lines,removed_lines} |
| `history.gc` | S | keep_days?=90 | {expired_snapshots,kept_pinned,keep_days} |
| `history.stats` | R | — | {total_history,bookmarks,snapshots,pinned,raw_snapshot_bytes,compressed_snapshot_bytes,imported_at,following (profile or null)} |
| `history.import_firefox` | S | profile (path from history.chrome) | {imported_history,imported_bookmarks,skipped} One copy from Firefox or Zen. Front only |
| `history.chrome` | R | — | [{path,name,app,browser}]; the profiles of his browsers, last used first |
| `history.import_chrome` | S | profile (directory), limit?, follow?=false (take in later visits and deletions too) | Changes in `history` with {done,of} while it runs, then {imported_history,imported_bookmarks,skipped_privacy,skipped_password,skipped_tombstone,ms} |
| `history.sync_chrome` | S | stop?=false (follow no more) | {synced,imported_history,imported_bookmarks,deleted,skipped_privacy,skipped_password,skipped_tombstone,ms} |
| `skill.list` | S | query?, source?, url? | Skill[] |
| `skill.get` | S | name (or slug) | Full Skill |
| `skill.put` | W | slug or name, body or raw, description?, sites?[], tools?[], approval?, read_only?, propose?, source?, from_page? | Full Skill or {proposed:true,id,slug,name,ask_id,diff,sites,tools,state} |
| `skill.match` | S | url | Skill[] matching this site |
| `skill.expand` | S | name, input?, from_page? | {slug,name,source,text}; a page cannot start a skill |
| `skill.proposals` | S | state?=pending (all includes closed) | [{id,slug,name,ask_id,diff,sites,tools,state,source,made,closed}] |
| `skill.accept` | W | id (proposal) | Full Skill |
| `skill.reject` | W | id (proposal) | {rejected:id} |
| `skill.validate` | S | path, name or raw; slug? | {valid,slug,errors,warnings,skill,diff}; the difference to the one in use under this name |
| `skill.install` | S | source (local path or git URL), slug?, overwrite?, look?, review? | {installed,slug,path,warnings,skill}. With look nothing is written: {installed:false,slug,skill (full),files,warnings,diff,exists,review}; with that review it is `stale` if the source changed since |
| `private.plans` | R | — | [{id,allowed,why}] Policy, not a check that a model is installed |
| `private.turn` | S | engine (ollama), model, text | {text} Single offline turn. Never save the input in a draft. No attachments, retries, history or resume |
| `login.limits` | R | — | {currency,minor,deletions} null means off |
| `login.limits.set` | S | currency? (three uppercase letters), minor? (integer amount in minor units), deletions? (integer count) | Replaces limits after a system check |
| `login.checkout` | S | url, confirm (exact origin), cart (draft, no card details), currency, minor | {id,site} Review, then watch logins for {opened,error?}. No payment is submitted |
| `login.refusals` | S | — | [{thread,kind,count,muted,suppressed}] Grouped browser refusals. Watch asks and reload |
| `login.mute` | S | thread, kind (act/sign-in/secret/takeover), muted (flag) | Same list. Suppress future questions of this kind from this thread until unmuted or restart. Never grants access |
| `login.chrome` | S | profile? (directory of a browser profile) | {profile,sites:[{site,visits,used,name?}]} Sites his Chrome is signed in to, most visited first. No names or values of cookies. AI plans are left out. `name` if it was imported from that profile already. Firefox and Zen give no visits and used |
| `login.bring` | S | sites:[1-200], profile? (needed if there are several) | {saved:[{name,site,cookies}],left:[{site,why}]} Copies these sign-ins from his Chrome for agents, without a window. Needs unlocked storage. Never an AI plan. When a browser opens with one, what that profile has got since is taken first: some sites replace a sign-in every few minutes. If its account name was read, the page must still show it. Signing out there signs agents out too |
| `login.status` | S | — | {enrolled,locked,moved,logins,threads,jobs,asks}. Each folder has plain and encrypted file counts |
| `login.protect` | S | — | Status. Set up the keyring and encrypt old sign-in and thread files. Repeat if interrupted |
| `login.unlock` | S | — | Status. Open with the existing key after screen unlock or daemon restart |
| `login.lock` | S | — | {locked:true} Close protected browser sessions and drop the key |
| `login.list` | S | — | [{name,site,account,imported,profile?,revision?,remembered?:[{for,site}],lastTask?:{id,title,at},used,confirmed,threads:[],status}] status: unknown, expired, signed-out (reported by a thread), locked, unavailable. Does not contact sites |
| `login.handoff` | S | url, confirm (exact HTTPS origin) | {site,shared:false,check} Open your Chrome, disconnect pages and leave them off |
| `login.secret` | S | url, confirm (exact HTTPS origin) | {site,shared:false,check,id} Type **only** into the site form. The question takes Done or No. No automatic verification or return of the field |
| `login.code` | S | id, hash, code | {} Answer a manager code question. Front only, never retry. Use the panel, not command line arguments |
| `login.keys` | S | name, url, account, manager, item?, database? | {id,site} Review and save an exact-site sign-in. Front only. Watch logins for {keys:true,id,saved,error?}. [Managers](parts/KEYS.md) |
| `login.open` | S | name, url? (HTTPS, or HTTP on localhost or 127.0.0.1; omit to reopen), account? (label) | {id,site} Answer the sign-in question to save. Watch logins for {saved,error?} |
| `login.refresh` | S | name, account? | Same, using the saved address |
| `login.reset` | W | name | {} Ask again before using this account for future reads. Front only |
| `login.identify` | S | name, url, account? (exact line) | {account} Read an imported account's name on that page. Front only |
| `login.forget` | S | name, confirm (repeat the name), revision? (from login.list) | {forgotten,threads,remote} Local only. Retires the name, closes affected sessions, removes their job files and disables linked routines |
| `password.list` | S | — | [{name,site,user,chrome}] Never a password. chrome: it came from there |
| `password.bring` | S | sites?:[], not?:[], profile? | {saved:[{name,site,user}],left:[{site,why}]} Copies passwords his Chrome has saved, all without sites. Needs unlocked storage. Never an AI plan |
| `password.add` | S | site, user, password | {name} One he gives himself. Chrome never replaces it. Use `bloodline password add`, which doesn’t show it |
| `password.forget` | S | name | {} |
| `screen.attach` | W | task or discard:true, blob (completed Screen PNG from bloodline screen) | {message} or {} on discard; keeps a note in the chosen task, not model input |
| `sheet.list` | R | — | [{id,title,state,line,rows,changed}] his tables, newest change first. Front only, like all that follow. States: working, done, stopped, stuck |
| `sheet.get` | R | id, after? (row number) | {sheet,rows,more}; ask again with the last `n` while more is true. Watch sheet:ID for `sheet` and `row`. See parts/SHEET.md |
| `sheet.new` | W | text, rows?[] (names or addresses, one each) | Sheet. Starts at once on his Claude Code or Codex plan |
| `sheet.ask` | S | id, text | {columns[],rules,more,say}; what he typed over a table, as columns, rows, conditions or order |
| `sheet.add` | W | id, column?, rows?[] | {rows:number added} |
| `sheet.set` | W | id, title?, rules?[], sort?, row? or column? with gone (flag) | Sheet. gone=false brings it back with all that was in it |
| `sheet.fill` | W | id, how? (refresh/further) | Sheet. Goes on with what waits, reads all pages again, or searches the web for what wasn’t found |
| `sheet.stop` | W | id | Sheet |
| `sheet.drop` | W | id, undo? | {}; kept for a day |
| `desk.state` | R | — | Desk |
| `desk.front` | S | title (Chrome window title prefix) | Boolean |
| `desk.link` | S | url (HTTP or HTTPS) | true. Opens it in the window for links, as `bloodline open URL` does. The panel uses it in a window of its own |
| `desk.look` | S | — | Refreshed Desk |
| `desk.locked` | W | locked (boolean) | {} |
| `desk.pages` | W | off (boolean), number? | {off,number}; higher number wins, off wins ties |
| `desk.profiles` | R | — | [{id,allowed,first,seen,open:count}] |
| `desk.profile` | W | id, allowed (boolean) | Updated profile list. Closes this profile's connections |
| `desk.test` | W | end? (string) | {id} of the setup question; with end withdraws it and returns {} |
| `desk.doctor` | S | — | [{name,state (fine/not/broken),text,mend (here/terminal/null)}] What `bloodline doctor` says |
| `desk.browser` | S | url? (web address), review? | {} Opens the browser or the first page. Front only |
| `desk.move` | S | action? (list, preview, bring, skip, tabs, forgetTabs, extensions, again, undoAgain, undo, cancel), profile? (path from list), revision? (from list to reject stale choices) | {profiles,revision,installed,running,tabs,result,changes}, {source?,counts,notes}, tab or extension list, or change result. Front only. Progress on desk. [Moving in](parts/MOVE.md) |
| `desk.mend` | S | name (one with mend) | The same list, after it was repaired. With mend=terminal a terminal opens for his password |
| `launcher.ask` | S | want (who, tabs, past, tab, page, task, start), arg?, to? (one page) | [{from,got,error}] of the open pages of the panel; [] when none is open. Kept nowhere. See parts/DOCK.md |
| `launcher.here` | W | id, from, got?, error? | {}; a page of the panel answers launcher.ask |
| `tape.get` | R | task, brief?=false | {task,title,share,project,days,steps:[{id,message,at,took,waited,kind,label,url,signed,words,share:{words,error},error,why[],wrong,sent:[{words,bad,facts,share}],before,after,spot,cost}],turns:[{message,text}],rules:[{id,words}]}, the last 1,000 steps; with brief {steps,wrong}. `share` is without accounts, addresses of people and what fields about a person held. took, waited (for him) in seconds, cost (what the agent waited for the tape) in milliseconds. Front only. See [parts/TAPE.md](parts/TAPE.md) |
| `tape.pictures` | R | ids[] | [{id,data? (base64 WebP),view,signed}] as many as fit in 700 KB, in that order; without data it is gone. view.marks are parts to cover for others. Front only |
| `tape.again` | S | id (step), words? | {message}; sends the task a message that starts at this step. `busy` while it works. Front only |
| `tape.never` | S | id (step), words | {id} of the fact that keeps the rule. The step is refused in later tasks of the project. memory.drop takes it back. Front only |
| `tape.forget` | S | task | {pictures}; its steps and pictures. Front only |
| `look.list` | S | — | [{thread,open,queued?,idle (seconds),engine,login,tabs:{name:url}}]; open=false is asleep or not started. A waiting first run has only thread, open and queued |
| `cdp.open` | S | thread, engine? (chrome), login? | {url} One local WebSocket connection to this thread. Front only. See [CDP](parts/CDP.md) |
| `look.job` | S | id (j and 8 letters) | {id,thread,state (queued/running/asking/done/failed/cancelled),text,ended?}; the agent that waits for it still gets it |
| `wall.list` | S | — | [{key,page (has one open),idle (seconds),busy (in a step),task?,since?,step?,login?,hand?}] every agent with a browser, and tasks at work. Front only, as all of wall |
| `wall.steps` | R | key | [{at,text}] its last steps, newest first |
| `wall.look` | S | keys?[] (small), open? (key, large) | {}; watch `wall:KEY` or `wall-open:KEY` first: {live:{picture (base64 JPEG),w,h,url}} on a change, small at most once a second, or {live:{why}}: none, private (a sign-in or card, never shown small), busy. Ends when nobody watches |
| `wall.take` | S | key, back? (true hands it back) | {}; `wall-open:KEY` says {live:{hand}}: yours once its step has ended, null when it is back. Given back after ten minutes without a watcher |
| `wall.hand` | R | key, does[] ({do:move/press/release,x,y,…}, {do:wheel,x,y,dx,dy}, {do:key,key,code,number,mods}, {do:text,text}) | {}; only while he has the page, otherwise `stale` |
| `wall.cancel` | S | key | {stopped} steps in its browser. The agent goes on |
| `reach.hook` | S | id (enabled routine), host? (Tailscale DNS name with :8443), off? (true revokes) | {path,socket,secret,url} or {} on revoke. Replaces key. Front only. See reach/README.md |
| `reach.phone` | S | host? (Tailscale DNS name with :8443, replaces phone), off? (true revokes), ready? (true asks Tailscale) | {code} to pair within five minutes; with ready {installed,why?,host?,url?,qr?[] (rows of 0 and 1),serve?,served?}; otherwise {until,paired,alerts,peer}. Front only |
| `bend.list` | R | — | Change[]: {id,site (host with port),path,state (new/on/off/broken),work (""/making/ready/failed),why,source (user/file),run,now,next,mend,made,changed}. `now` is kept, `next` waits to be looked at: {name,words?,css,steps[],selectors[],marks?}. All `bend` operations are front only. Watch bend |
| `bend.make` | W | site, words, page (outline of the page), id? (change or mend that one), engine?, model? | Change with work=making; asked once, outside any task, on Claude Code or Codex. Send `pages` outside arg |
| `bend.ready` | S | engine?, model? | {}; starts the plan’s program, as he has begun to write. Asks nothing and ends after a minute |
| `bend.set` | W | id, keep? (marks to know the page by), marks? (the same for one from a file), drop?, on?, path?, broken? ({why,mend:[[old,new]]}), mend?, gone? (false brings it back until the next start) | Change. keep takes `next` into `now` and turns it on |
| `bend.add` | W | text (of a file from `bend.file`) | Change, off. Refused if anything in it could name an address or isn’t a known step |
| `bend.file` | R | id | {name,text} without his words or what is remembered of the page |
| `far.check` | S | name (SSH alias or bx_ ID), engine (claude/codex), dedicated? (required for Boat), setup? (true puts this program there, connects the plan and turns on lingering first; `setup` as an error code means it is needed) | Machine {name,engine,version,why,mb,awake,linger}. Front only |
| `far.list` | R | — | Machine[] from last checks, plus usage and asleep (0/1) for Boat. Front only |
| `far.probe` | S | engine | Machine checks on the receiving side. Front only |
| `far.idle` | R | — | May stop a dedicated machine. Front only |
| `far.node` | R | — | Workspace id. Front only |
| `far.run` | S | name, key (lasting run id seed), engine, model?, text, schedule?, tz?, plan_ok?, budget? | {id}. Guard task or time routine there. Front only |
| `far.pin` | S | id (time routine), name, review?, plan_ok? | {review,routine}; repeat with review and plan_ok=true for {id}. Cedes permanently. Front only |
| `calm.sync` | W | sites? ({site: {what (hide/no/ads/off, empty for as everywhere), at}}, site "" for all). ads: nothing is hidden. off: as the site made it, also without his own changes | {sites}: all of them after taking what is newer. Front only. What agents' pages hide and leave out goes by it too |
| `far.jobs` | R | — | [{id,far,title,state,line,made,changed,scheduled,next?}], watch tasks for kind far. Front only |
| `far.get` | S | id, before?, stop?, wake? (paid Boat resume) | {messages:[{id,user,text}],more,stopping?}. Stop is a request, not confirmation. It also turns off a schedule. Front only |
| `far.receive` | S | id, engine, text, model?, schedule?, tz?, plan_ok?, budget?, transfer? (reviewed handoff or schedule cursor) | {}. Receiver reservation. Front only |
| `far.peek` | S | id, stop?, read?, before?, question?, answer?, at? | Status and open questions or messages without metadata. With question: read its picture at byte offset at or answer that question (hash,choice,text?). Front only |
| `far.move` | S | id (local task to move or far run to take back), name? (outbound), engine, text, review? or cancel=true | Stops first. {context,base,patch,review}; repeat with review for {id} there or {task} here. Front only |
| `far.take` | S | id, cancel? or seal?, epoch? | Receiver stop and snapshot or seal. Front only |
| `far.stage` | S | name, base, patch, run | Separate project id on receiver. Front only |
| `home.get` | R | — | {waits[],done[],projects:[{id,name,working}],plan (name of the one a new task would use, or null)}. Rows are {kind (ask/task/agent/routine),id,title,line,at,source}, up to 50 each. `done` is what ended in the last seven days and he hasn't read. See parts/home.md |
| `home.seen` | W | items:[[id,at]] (as in `done`), undo?=false | {}; what ended after `at` stays new. Front only |
| `margin.put` | S | url, quote, id? (letters and digits, the same twice is kept once), title?, before?, after?, at? (0 to 1), note?, made? | Mark + why? (the file could not be written) |
| `margin.set` | S | id, note?, was? (the note he saw; `stale` if it changed in its file), state? (there/changed/gone) | Mark + why? |
| `margin.drop` | S | id | {dropped,in_file} true: he changed it in the file, where it stays |
| `margin.list` | S | query?, url?, offset?, agent? (agents only) | {pages:[{url,title,file,marks:[{id,quote,before,after,at,note,state,made}]}],next,found,total,folder,why,projects}. Agents get [{url,title,marked,users_note}] where their project is allowed |
| `margin.sync` | R | since? | {pages:[{url,marks}],at,more}: pages that changed, also those without marks now |
| `margin.folder` | S | path ("" to stop; one new folder is made) | {path,files}. Writes all marks there. Old files stay |
| `margin.allow` | W | project, allowed (boolean) | {project,allowed}. Agents of this project may read his marks |
| `page.pdf` | S | blob or path (absolute .pdf), attachment? (true consumes uploaded PDF and returns just pages and text_blob for a tab) | {text,pages,chars,truncated,ms,text_blob?}; incomplete blob: `incomplete` |
| `page.tts.speak` | W | sentences[], index?=0, speed?=1, dry_run_wav? (absolute path) | Speech or {ok:true,backend,wav,bytes} for a file |
| `page.tts.control` | W | action (pause/resume/stop/skip/speed), delta?, speed? | Speech |
| `page.tts.state` | R | — | Speech |

### Records and errors

- **Task** {id,project,title,state,line,engine,model,access,source,made,changed,seen,archived}. States: idle, queued, working, asking, stuck, done, failed, stopped. Show `line` on failure. **Project** {id,name,folder,archived}. **Message** {id,at,role,state,text,data}. Roles: user, agent, tool, note. A stored message replaces any live text for that id. User input goes from queued to waiting, delivered, then answered. A partial answer becomes done. Interrupted messages become cut; never silently resend them.
- **Apps**: Connect Codex in Plans. For an existing task run `bloodline ws app.list '{"task":"TASK_ID"}'`, then `bloodline ws app.allow '{"task":"TASK_ID","service":"gmail","binding":"BINDING","mode":"ask"}'` with the returned binding. Send the next message in that task. The selected model (including Claude) can receive data through Codex. Review requested changes in Questions. No grant is needed to click **Handle this** on a visible Gmail or Slack thread: only the visible excerpt goes to the plan, and approving the resulting draft never sends it.
- **Other agents**: For a separate agent without apps, make an empty task with source `agent:app`, then use `app.list` and `app.allow` on its id. Start its dedicated MCP server with `BLOODLINE_THREAD=app:TASK_ID bloodline mcp`. Only this fixed thread gets `app`. Give service to list tools, add tool for the schema, and arguments to call it once. Revoke with mode none.
- **Paid API**: In a terminal store a key with `secret-tool store --label=Bloodline service bloodline-api origin https://api.openai.com account personal` (or origin https://api.anthropic.com). Use `bloodline ws engine.enable '{"id":"openai-api","reference":"personal","capCents":3}'` or `anthropic-api` with at least 22 cents. Select it in the plan picker. Each personal task permits one approved request, no tools or retries. The receipt reserves the full context plus 2048 output tokens at standard text rates ([GPT-5 nano](https://developers.openai.com/api/docs/models/gpt-5-nano), [Haiku 4.5](https://platform.claude.com/docs/en/about-claude/pricing)). This is a per-request token charge bound at those rates, not a provider billing limit. Check prices before approving. No keys in messages or settings.
- **Gateway**: Use keyring origin https://openrouter.ai and `engine.enable` with `{"id":"openrouter","reference":"personal","base":"https://openrouter.ai/api/v1","model":"openai/gpt-5-nano","upstreams":["azure"],"capCents":3}`. Also supports `anthropic/claude-haiku-4.5` (22 cents). Name the model vendor or azure as upstream. [Price filters](https://openrouter.ai/docs/guides/routing/provider-selection) and no fallbacks. Other gateways and models are blocked.
- **Other engines**: Check plans, connect and select a loaded LM Studio instance (`lmstudio`, local server, not network isolated), or start one new full-access user task for GitHub Copilot (`copilot`, project folder required) or Grok (`grok`, select a named model). Check seat and plan limits before use. These agents do not resume.
- **Several accounts of one tool**: Where Omarchy keeps several accounts for Claude Code, Codex or Grok, each is a plan of its own with its own yes. The active one keeps the plain id (`claude`), another is `claude@KEY`. Bloodline starts the official program with that account's own folder and never opens the sign-in itself. A task stays with the account it began on, also when Omarchy's active account changes. If the account is gone or signed out, the task fails rather than moving to another. To sign in again: `omarchy agent account add --reauth KEY TOOL`.
- **Antigravity** needs a full-access project task and a Google AI Pro or Ultra plan with paid credits off or at zero. Bloodline asks `agy` for both before every connection. **Grok** needs a full-access user task and answers one question per task.
- **Engine** {id,name,state,why,enabled,login,models:[],usage,path?,checked?,account?,retryAt?}. States: ready, missing, signed-out, blocked. Usage may be null or {primary,secondary,at}; each available window has usedPercent, resetsAt and minutes, possibly null. Only connected ready plans can be chosen automatically. The task shows the choice in `engine`. Prefer the last user plan used, then list order. Antigravity needs an explicit full-access project. Never fall back from an explicit plan.
- Access is read, guard (default), or full. For Claude and Codex tasks, read allows only addresses in the message. Guard checks each address. Even full cannot approve a press. The task can ask a free question or request one named button on the page it just read. Only the held request can produce a receipt. A proposal never sends anything.
- Panel `data.attach` is an array of tabs {kind:"tab",title,url,text:blobId,selection?,unread?}, groups {kind:"group",title,tabs:[]}, or references {kind:"task"/"project"/"note"/"fact"/"page",id}, the last three by the id from memory.search (page: a snapshot). Use whole text/plain blobs. A tab includes selection first. A task supplies its title and last finished answer, a project its name and memory pack. Up to 64 items, 16 KiB each, 64 KiB combined with expanded `data.skills` (an array of names). Missing and shortened items produce task notes. A missing skill fails the turn. Only explicit user choices start skills.
- Message `data` may contain a text excerpt `page:{url,text}`, `attachments:[{name,text}]`, `schema` and `review`. A task also gets its project and memory pack in instructions. The preview binds message content and destination, not changing memory. Answer data can include engine, model, requested, session, turn, tokens:{input,output}, total and checked rows.
- **Receipt** {id,answer,task,source,made,request:[[label,value]],state,status,ended,resolved,check}. State: pending, sent, failed, unknown or not-sent, and unsent in the list of a task. Status is HTTP status or null. A missing response, including a restart after release, means unknown, not failure. Check the site before resolving. **Claim** {resource,owner,expires,waiting:[]}.
- **Routine input** {name,instructions,id?,kind?=time,schedule?,tz?,trigger?,project?,engine?,model?,access?,plan_ok?=false,catch_up?=true,keep_awake?=true,delivery?=task,target_task?,budget?,enabled?=true}. Time needs a schedule; use routine.preview first. Page needs trigger {url,selector?,render?,ignore?[],fire_on_first?}. File needs {folder,glob?,include_existing?}; the folder may start with ~, the glob may be several with commas between, and capitals don't matter. Mail needs {maildir|command,from?,subject?,label?,include_existing?}; a command prints one JSON object a line, each with a lasting id, and repeats what wasn’t taken yet. Any trigger may have `once` (it runs once and is off then) and `schema` (the name of a stored schema: each answer is rows for it). Without an engine a new routine gets the plan a new task would. Task uses {task?,project?,states?[],once?}. For wait use routine.wait. Delivery is task, own, digest or append (needs target_task). Budget fields are optional numbers: runs_hour, runs_day, runs_week, minutes_run, minutes_day, minutes_week, tokens_run, tokens_day, tokens_week, cents_day, cents_week. A consumer plan requires plan_ok. Token limits act on usage reports, not a guaranteed ceiling on what the provider has already processed.
- **Routine** adds own_task, paused_reason, budget_until (automatic reset at local midnight for daily limits; explicitly turning it off cancels the reset), proposal_ask, next_due, next_three, last_due, last_run, consecutive_failures, alerted_streak, made, changed and optional project_folder, agents_md. **Run** {id,routine,slot_key,reason,status,stage0_skipped,coalesced_slots,task,summary,error,diff,diff_blob,tokens_in,tokens_out,cost_cents,duration_ms,resumable,checkpoint,digest_id,started,ended}. Short statuses have {routine,status,run?,error?,summary?,slot_key?}; a blocked run can return `ok` with status failed. **Digest** {id,title?,body,run_count,items,at?}; id is null if empty.
- **Eye** {id,name,title,url,site,kind (price/number/stock/status/text/area),words,value,holds,made,looked,looks,next,past:[[at,value,number?]],told:{at,text}?,fresh,lost:{since,code,why,looks,said}?,note,login?}. `fresh` until he has seen what was told. Lost codes: missing, gone, sign-in, refused, busy, down, offline, moves, blocked, locked.
- **Privacy** {paused,snapshot_mode,blocked:[],snapshot_allow:[]}. **Fact** {id,scope,project,routine,site,title,body,source,trust,state,made,updated,file}. Scope: global, project, routine or site. **Search input** {query?,kinds?[],only?,project?,site?,domain?,since?,until?,limit?=20,wrap?,pinned?=false,prefix?=false}. With prefix the last word may be unfinished. `only` takes one kind or chats. **Search result** {query,ms,hits:[{doc_id,kind,id,url,title,snippet,project,site,trust,ts,score,task?,envelope?}]}.
- **Schema** {id,name,strict,fields,made,updated}. Fields: {name,type,required?=true,non_empty?,min?,max?,values?[],unique?}. Types: string, number, integer, boolean, null, url, date (ISO date prefix), enum (needs values), array, object. Strict rejects extra fields. In `data.schema` or `record.check` use a stored id or name, inline {name,strict?,fields}, or JSON Schema {type:"array",items:{type:"object",properties:{field:{type,enum?}},required?[],additionalProperties?}} with primitive field types only. Up to 100 fields. Only stored schemas support save. An answer to `data.schema` that names a stored one is saved with its task and routine; rows that don't fit are not, and the turn fails with the first of them. **Batch** {id,schema_id,task,routine,source,row_count,made}.
- **Skill** {slug,name,description,source,path,sites,tools,approval,read_only}; full includes body and raw. **Desk** {quiet,why,theme,corners,panel,pages:{off,number},working,waiting}. Quiet reasons: away, sharing, silenced or fullscreen. **Speech** {state,index,total,speed,backend,sentence,message}.
- Errors are `{code,message}`. Fix input for `arguments`, reduce size for `large`, refresh for `missing`, `stale` or `conflict`. A policy or access check may say `forbidden`, `blocked`, `paused`, `unpaired` or `detached`. Do not retry automatically. `unknown` means unsupported operation; `leaving` means reconnect. `storage`, `import` and `failed` carry details in message. A task or run can fail after the call succeeded. Reload the record, not just its last live line.

Scopes: `tasks` (tasks, projects and far jobs), `far` (machines and power), `task:ID` (task, messages, receipts and live text), `asks` (questions, receipts, grants, site blocks and pause), `engines`, `routines`, `eyes` (watched pages), `drafts`, `threads`, `t3`, `desk`, `history`, `memory`, `skills`, `wall:KEY` and `wall-open:KEY` (pictures, only while watched). A null change removes an item from that list, not necessarily from the store. Changes can be summaries; reload for detail.

### Questions

The record every part and front end uses. A closed question also carries choice, text, closed and automatic. A browser job may include job, editable and a grant offer.

```
{"id":"q1","kind":"question|act|sign-in|secret|takeover","source":"task:t1|thread:KEY|t3:ID|claude:ID|codex:ID","task":"t1"|null,
 "title":"Send this reply to Ana?","words":"what the agent says","facts":[["To","ana@example.com"],["Amount","$84.00"]],
 "marks":[{"fact":0,"why":"not in your instructions; from shop.example"}],"choices":[{"key":"yes","label":"Send","danger":false},{"key":"no","label":"Don't"}],
 "free":false,"picture":"BLOB"|null,"default":{"choice":"a","at":1800000000}|null,"hash":"…","made":…,"state":"open|answered|withdrawn"}
```

`asks::open(ws, Ask) -> Result<String>`, `asks::wait(ws, id, over: impl Fn() -> bool) -> Option<Answer { choice, text }>`, `asks::withdraw(ws, id, why)`. `ask.answer {id, hash, choice, text?, grant?}`: a wrong hash is refused with `stale`. `act` never has a default. What a card warns of, and in which words, is in [WARNINGS.md](WARNINGS.md); `marks` hold it. When he has said yes to one card, another for the same place gets a new hash.

In the panel a letter acts only on a question: where there is no field in sight, or after Escape has left it. Everywhere else a letter is text and goes to the field of that page (`field()` of a screen). In desktop notifications there is Review and No, never Yes.

## The extension

`ext/`, plain ES modules with no build step and no framework. Manifest V3. The id is fixed by a key.

| File | Holds | Owner |
| --- | --- | --- |
| `manifest.json`, `sw.js`, `link.js` | permissions, commands, the connection to the daemon (`call(op, arg)`, `watch(scopes, onChange)`, reconnects) | panel |
| `task.html/js/css`, `panel/*` | the one page, used as side panel, tab and small window | panel |
| `groups.js` | tab groups for tasks | panel |
| `home.html/js/css`, `home-sw.js`, `page/middle.js`, `page/middle-key.js` | the new tab of the Bloodline browser, and what notices pages left halfway | first page |
| `panel/grow.js` | long answers as they are written: see [parts/panel-speed.md](parts/panel-speed.md) | panel |
| `panel/screens.js`, `panel/{routines,memory,history,skills,safety,leaving}.js` | the pages beside tasks and questions, each loaded when first opened. A file exports `open(root, id, screen)`; its own style sheet is a `link` it adds to the head. `rest: true` puts it under "Everything else" in the menu | one owner each |
| `panel/know.js`, `panel/know.css` | what the pages for memory, history, skills and permissions share: loading again on a change, rows that survive typing, differences | those pages |
| `visits.js` | records what he read, once he has turned it on in this Chrome | history page |
| `panel/screens.js`, `panel/{routines,project,memory,skills,safety}.js` | the pages beside tasks and questions, each loaded when first opened. A file exports `open(root, id, screen)`; its own style sheet is a `link` it adds to the head | one owner each |
| `eye.js`, `eye-read.js`, `eye-sw.js`, `panel/eye.js`, `panel/eyes.js` | "Tell me when": pointing at something, what can be seen of a page (also used by the daemon), the worker’s half, the list, and its rows on the first page | watched pages |
| `panel/due.js`, `panel/say.js`, `panel/routine-form.js`, `panel/records.js` | which routines need him (for the first page), the reader that turns a sentence into a routine, the fields to set one up or change it, and rows as a table | routines |
| `page/reel.js`, `panel/reel*.js` | what is said in a video: finding its captions, and the page for them ([reel](parts/reel.md)) | videos |
| `margin.js`, `margin-sw.js`, `page/{margin,reading}.js`, `panel/margin.js` | marks on pages, the reading view, and going to the words a source names ([margin](parts/margin.md)) | marks |
| `tide.js`, `panel/tide.js` | tabs he left are put away, once he has turned it on in this Chrome ([tide](parts/tide.md)) | tabs |
| `site.js`, `calm.js`, `calm-*.js`, `bend.js`, `page/bend*.js`, `rules/`, `panel/{bend,calm,bend-told}.js` | what is done to pages before he sees them: clutter hidden, ads left out, his own changes. One list says where, one screen shows it ([calm](parts/calm.md), [bend](parts/bend.md)) | this site |
| `forgot.js`, `erase.js` | every part drops its copies when he has something forgotten, then Chrome’s files are written anew | panel |
| `show.js`, `sheet.html/js/css`, `panel/{show,sheet,tape}*.js` | recorded jobs, tables, and what a task did ([SHOW](parts/SHOW.md), [SHEET](parts/SHEET.md), [TAPE](parts/TAPE.md)) | tasks |
| `page/*` | what runs in web pages: selection bar, capture, reading, tables, translation | page tools |
| `sw-page.js` | the worker's half of the page tools, imported by `sw.js` as one line | page tools |

Every page connects by itself with `chrome.runtime.connectNative("io.bloodline")`; the worker keeps one connection for groups. Colours come from CSS variables that `desk` fills from the Omarchy theme; the page has its own light and dark defaults.

## Done means

It works when used the way its user would, in a real Chrome or with real processes, and you have tried to break it. Each feature has a test that failed before. Say apart what you proved, what ran once, and what you didn't run.

### Which sign-in window?

* **Open the window**, then **Save sign-in** (or **I’m signed in** on an agent request): a temporary Chrome with extensions off. The agent waits. Confirm only if it may use the saved cookies and local storage. This is not a private form.
* **Use my manager without sharing**, or `login.handoff`: your installed Chrome, new Incognito window, no debugging connection. No sign-in goes back. At chrome://extensions choose Details → Allow in Incognito for [1Password](https://support.1password.com/getting-started-browser/) or [Bitwarden](https://bitwarden.com/help/auto-fill-browser/) only. Check the Incognito icon and address before typing. Other Incognito windows share the session. Close all of them before reconnecting pages. We cannot check your Chrome policy or what other extensions record.

A fresh Chrome data folder does not inherit your extensions. [Chrome looks for user native hosts](https://developer.chrome.com/docs/extensions/develop/concepts/native-messaging) in that folder’s NativeMessagingHosts, not your usual one. System hosts still apply. The extension can fill on its own. Desktop unlock also needs a working native host, permission and a supported browser. Use the regular Linux packages, not [sandboxed 1Password or Chrome](https://support.1password.com/connect-1password-browser-app/). Enable [Bitwarden browser integration](https://bitwarden.com/help/biometrics/) in its desktop app. Do not copy a profile or change trusted browsers.

### Local sign-ins

On a task without sign-in storage, choose **Open sign-in window**, sign in on the named site, then choose **Use once**. Only this read and its steps get the sign-in. A new read needs another sign-in. Use HTTPS, or HTTP on localhost or 127.0.0.1 for your own apps.

Run `bloodline ws login.status`, then `bloodline ws login.protect` from the signed-in desktop. Use an encrypted Secret Service collection. Install secret-tool (libsecret) and keep the bar running for lock events. `login.protect` moves the old sign-in and browser thread files in place. If interrupted, repeat it. A screen lock takes them away, and public pages still open. They come back with your screen, and after a restart when the bar says that the screen is open. Without the bar, or after `login.lock`, choose Unlock sign-ins or run `bloodline ws login.unlock`. A routine waits for you. `bloodline ws login.lock` stops protected browser sessions, not other terminals.

Passwords are in `passwords/all`, under the same key. On a page an agent calls `passwords()` and gets names and user names for exactly that origin. `fillSecret(locator, name)` types one without telling the agent, and answers never contain it. There is no question: whoever adds a password lets every agent of his use it. Where nobody is signed in yet, the one request that carries it goes to that site too, and so does one with the user name from a sign-in page. From then on the session is his: whatever else it sends needs a yes. The page itself gets what is typed, and code an agent runs in that page could read the field. A task in the panel has no `fillSecret`. It uses saved sign-ins, with **Full access** without a question when your message names the site and one account fits. Watch `logins` for changes. A workspace backup excludes these files. If moving the folder yourself, keep the original keyring and logins/.key-id together. A second machine without the matching key cannot read it. Do not remove the key or its id.

A task he starts in the panel or from the address bar has full access unless he picks less. One from a page, an agent or a routine doesn’t. A task in the panel with full access has the same browser as an agent in a terminal: `run` with his saved sign-ins (`login`) and passwords, without a question. It is told the names and sites of both. It counts for requests in his own words only, not for routines, waits or what an agent sends. What such a task sends is held and shown as always. Without full access `run` refuses and `read` and `press` are what there is. Taking full access back cancels a script under way.

Only the named sign-ins and enrolled browser thread files are encrypted. Jobs and approval pictures are counted, not moved. Chats, old backups, browser caches, swap and processes running as you are not protected by this key. Use disk encryption. In an isolated headless BLOODLINE_HOME without a desktop bus or display, legacy HTTP 127.0.0.1 test fixtures can still be plain until enrollment. Never use real accounts there.

For a password, passkey or code, use **Use my manager without sharing** or `login.secret`. Check the exact site against Chrome’s address bar and the passkey prompt. Type only in the site form. Turn off automatic code copying and automatic submission in the manager. Choose **Done** when finished. This reports your answer, not whether the site accepted it. Do not use the older `fillSecret`, takeover or a saved session for this. Those give the agent access to the page. A site can keep or repeat whatever you enter.

### Private local turn

Run `bloodline private MODEL`. Type one question, then Ctrl+D. Use a terminal without logging or saved scrollback. No task record, tools, browser, attachments or resume. An installed Ollama model runs inside bubblewrap with its own network, read-only models and a temporary home. If it cannot start, nothing is sent elsewhere. This controls application files, not OS swap, hibernation, screen recording or the calling terminal. [Claude print mode](https://code.claude.com/docs/en/cli-reference) can skip the transcript but still write session files. [Codex ephemeral mode](https://developers.openai.com/codex/noninteractive/) skips rollout files, not all persistent state. Neither is offline.

### Checkout and system checks

Give `login.checkout` a merchant cart URL, its exact origin, a draft without card details, currency and integer minor units (USD 24.50 is 2450). Press **Open checkout**. Use your manager in your Chrome. A cart must be linked to the account or shareable by URL. Cookies never cross. If the order differs, stop. The system check gates opening checkout, not what the merchant charges, or anything you do in your own browser.

To enable checks on Linux, first review and install the separate [polkit action](https://polkit.pages.freedesktop.org/polkit/polkit.8.html):

    sudo install -m 644 src/workspace/parts/logins/io.bloodline.policy /usr/share/polkit-1/actions/
    bloodline ws login.limits.set '{"currency":"USD","minor":2500,"deletions":0}'

This example checks checkout above $25 or in another currency, and forgetting even one account. Limits are off until set. Set {} to clear. Changing them needs a fresh system check too. The system chooses password or fingerprint. No agent, policy or confirmation means no release. With any limit set, **every** guarded approval is checked: an arbitrary web request cannot prove the price or deletion count. Unguarded clicks, direct scripts, personal Chrome and actions outside this approval path are not covered. The site can lie about what a request does.

After a no, the tab is offline until the agent opens or reloads a page. If the daemon or Chrome ends while a question is open, the request is lost and not sent.

Browser jobs on one saved sign-in now take turns through the cookie save. A late conflicting value cannot overwrite a newer copy. Different sign-ins still run together. This does not serialize a page’s own timers, several requests within a job, jobs already signed out that reconnect together, personal Chrome or a different machine. A crash or failed save after the site rotates a cookie may still require signing in again.

### Run it there

In **Run it there**, enter an SSH host from your config. Verify its host key yourself first. Bloodline needs batch login without a prompt, the same build on both sides, and `bloodline` on the remote non-interactive PATH. The fixed command is `bloodline far`. Connect Claude Code or Codex on that machine. The SSH agent, plan sign-in, site sign-ins, grants and CLI sessions do not move. Ready does not guarantee uptime.

Choose a checked machine and write a task. For a time routine, enter a schedule and allow unattended use. **Routines → Run it there** moves an existing time routine permanently. It must not depend on a project, another task or a local trigger. The old machine stops first, even for manual runs. During a split before delivery, neither runs it. After delivery, only the new one runs it. Its budget and the routine’s limits apply there. No timed failover. Do not copy the live database or run two restored schedules.

**Task menu → Hand over this task** stops work before showing what would go. Check the conversation and patch for private values. Only tracked text changes in supported source files go, in a new Git worktree on the same commit. Stage new files first. The review is limited to 200 messages and 100 KB. Choose **Cancel handoff** to allow new messages again, not to retry the stopped turn. **Take back** starts a fresh read-only task here. The original project and patch must still match. If they differ, reconcile them by hand. A waiting question is context, never a transferred approval.

Open a labeled row for results. Questions arrive while this desk can connect. Phone review needs the usual pairing and screen lock. An answer waits here until the connection returns. If the other workspace disappears or its run is uncertain, check there before starting anything new. A stop cannot reach a disconnected machine immediately. **Stop all** stops running work there, but a schedule on an SSH machine still runs until it is stopped in its own row. While stopped, a sandbox isn’t woken. Review receipts on the machine that sent the request.

Use a dedicated Boat ID only. Stopping affects the whole sandbox. An open question keeps it running and costs time. **Wake and read** may use paid hours. Keep this controller awake to wake a stopped sandbox on schedule. Otherwise catch-up waits until it reconnects. For unattended nights without an awake controller, use an always-on SSH host. Check the time limit and keep your own backups before Boat drops stopped data.

### Compare branches

In **Compare branches**, choose a local HTTP server in a Git worktree and give a read-only path. Compare opens that path in fresh, separate headless Chrome contexts. It matches the server folder relative to each worktree root. No query or fragment, login, other origin, sockets or writes. A site can still act on a GET. Multiple servers in a sibling folder are ambiguous; choose that branch as the starting point instead. Choose a picture to open the real page in your Chrome or **Agent** for a known terminal or T3 thread.

Pictures compare the first 704 × 480 pixels with the running main worktree, not a clean commit. Common clocks, UUIDs and ID labels are masked. Changes there or below the fold, small colour changes and pages still drawing can mislead. Open the page to check. Compare again when the build finishes.

### Undo a send

In the task, or under **What agents may do** in the receipt details, **Undo** opens another question. Inspect the method, address and request before saying yes. A page can mislabel its button. No grant applies. The new request has its own receipt. It is not sent again after a no, a timeout or a restart.

For a promptly answered, individually approved POST in our Chrome, look for a new visible Undo, a Delete on the created item (201 and Location), or an explicit same-site method in the reply (Allow: DELETE with the new item, or Link with rel=undo and method=POST). A live offer keeps that task page sealed for up to 90 seconds after the turn ends. It can end sooner if the page changes. No reopening or copying the login. Only a separate, reviewable same-site POST or DELETE can go ahead.

Receipt field `undo`: null (unknown), none (the site says it can't be undone), undo/delete (review available), review, expired, declined, refused, reported or uncertain. Reported means a successful HTTP response plus a new confirmation on the page and the control gone. This is what the site says, not independent proof. Check there if in doubt.

### Lend this tab

Beside the page, choose **Lend this tab** in the panel menu. Pick a step and press **Lend for one step**. Check visible form fields without sending values, read a short confirmation, or wait up to five minutes for one line to change. Give words that stay on that line, such as “Position”. The step uses the live top document, not a copy, reload, or another tab. Moving the mouse over the page, pressing a key there, leaving the panel or pressing **Take back** ends the wait. Replaced rows and navigation need a fresh loan.

This is a read, not remote control. No debugger, clicks, edits, cookies, frames or submissions. Even typing into a page can trigger a send. A site can lie in a label or a status. Check the result. To ask a task about it, write a question, press **Review with a task**, inspect the destination and excerpt, then **Start read-only task**. Only the reviewed excerpt and site origin go with your question, not continuing access to the tab.
