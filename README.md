# bloodline

Background browser sessions for coding agents, one per thread, on [Blood Browser](https://bloodbrowser.context.dev/). One small Rust program: a daemon that owns the browsers, and an MCP server and command line that talk to it. The command-line browser runs separately. The optional panel works in your own Chrome.

An agent's MCP server takes 0.9 MB and starts in a millisecond. Twenty threads can each open a local page, read it and click in 0.13 seconds together.

## Install

[One-line install and packages](docs/parts/ship.md) after the first release. To build from source:

Needs Linux or macOS, [Rust](https://rustup.rs), `blood-browser` on the PATH, and ideally Chrome, Chromium or Brave for the pages Blood gets wrong. On Windows, use it in WSL.

```sh
cargo install --path .
bloodline doctor
```

Run [`bloodline setup agents`](docs/parts/PLUG.md) and review the changes. Or add `bloodline mcp` by hand:

```sh
claude mcp add --scope user bloodline -- bloodline mcp
codex mcp add bloodline -- bloodline mcp
```

In T3 Code, one MCP server entry covers every provider. Agents without MCP can use the command line: `bloodline help`.

## What agents get

| Tool | Use |
| --- | --- |
| `read` | [Pages to Markdown](docs/parts/S-READ.md), up to 200 at once, printed as each arrives. Falls back to [public browsers](docs/parts/LIGHT.md) and remembers which worked. See `bloodline status` → `reads`. |
| `run` | JavaScript with a page like Playwright's, in the thread's own browser: several steps in one call, returning only what matters. |
| `job` | Wait for, list or cancel work that goes on in the background. |
| `session` | Switch engine, use a saved login, go read-only, or close. |

```js
await open("news.ycombinator.com")
return snap({ find: "comments" })   // an outline with refs; after a plain snap(), the next one shows only what changed
```

- **Threads stay apart.** Each has its own cookies, storage, tabs and `state`. The thread comes from Codex's call data, or `T3CODE_THREAD_ID`, or `CLAUDE_CODE_SESSION_ID`. Set `BLOODLINE_THREAD` to choose it yourself. Subagents that share a thread share its session, so give each its own `tab`.
- **Work goes on.** `background: true` returns at once. Anything slower than 45 seconds becomes a job rather than failing. `bloodline job wait ID` exits when the job ends (or after a day), so an agent can run it as a background command and be told.
- **Idle threads cost nothing.** After 15 minutes, or sooner when memory is tight, a thread's cookies, storage, addresses and `state` go to disk and its pages close. The next call brings them back. `localStorage` is kept for sites a run ended on. Unsent form input and `sessionStorage` are lost.
- **Runaway code hurts only itself.** Each run has a JavaScript engine of its own, with limits on time, memory and output. The time limit starts when a job does, not while it waits for a free place.

**Already have a browser script?** Run `bloodline cdp --thread work` and give the private address to [your client](docs/parts/CDP.md). It uses a separate headless Chrome. Check writes in the panel under **Needs you**, even without a saved sign-in. Disconnect to return the thread.

## The panel

`bloodline setup` adds a side panel to [your browser](docs/parts/KIN.md) on Linux. It is made for [Omarchy](https://omarchy.org), where it also adds an item in the bar, and your tabs, history and tasks in the launcher. One key shows it as a column beside your windows, on Hyprland, Sway, niri, KDE Plasma and GNOME: [docs/parts/DOCK.md](docs/parts/DOCK.md). `bloodline setup --plan` shows every file first, and `bloodline setup --remove` takes all of it back.

- **Tasks on plans you already pay for.** Claude Code, Codex, Grok and Antigravity, each through its own signed-in program. Several accounts of one tool are separate plans. bloodline never reads or copies their tokens. A task that hits a plan's limit waits for the reset or moves to another plan when you say so.
- **The page beside it.** Ask about the open page, a selection, a table or several tabs. Hand it over, or let a task fill in a form that you then check.
- **Questions in one place.** What tasks, routines and agents in your terminal want to know, answered from the panel, a notification, the terminal or a paired phone.
- **What it did.** Each step of a task on web pages, with the page before and after. From there you have it done again, or never again.
- **Tables.** "The ten best desks under 800 with weight limit": filled from web pages, each cell with the line that says it.
- **Recorded jobs.** Do it once in a tab, and it runs by its name, for one row or ten. It asks before it sends.
- **Routines.** On a schedule, when a page changes, or from a webhook. They ask before they act.
- **Memory you can read.** Notes and history on your disk, searched locally. You see and approve what is kept.

**A browser of its own.** `bloodline browser`, or Bloodline in the launcher, opens a second browser with the panel in it. Choose a profile in [Move to Bloodline](docs/parts/MOVE.md) or start empty. Its tabs stand at the side. Right-click them for the top. Preview with `bloodline browser --import --from chrome --profile Work`. Repeat with `--yes` to move. After a move this only updates sign-in cookies.

**Passwords.** `bloodline password --from-chrome` copies the passwords your Chrome has saved, `bloodline password add ADDRESS USER` adds one. See and forget them under **Set up → Sign-ins**. Agents can submit a simple sign-in form on the exact site without asking you. As with a [password manager](docs/parts/KEYS.md), the live page never receives the password. For scripts or codes use a sign-in window. What they send once signed in, you are asked about. They are encrypted with a key in your keyring.

Alt+B opens the panel, Alt+K searches everything. On Hyprland they also work in web apps and link
windows, where Chrome gives an extension no keys. Super+B works everywhere. How it works, and every operation: [docs/WORKSPACE.md](docs/WORKSPACE.md).

## Your yes

`await approve(button, "Publishes the campaign")` is for steps that act in your name. The agent fills everything in first. You then see its words, and apart from them what the page itself shows: the button, the address, what the fields hold, the amounts, and a picture with the button outlined. Bloodline presses the button if you say yes and the button, address, fields and amounts are still the same. The page waits for up to 12 hours.

In Chrome it usually goes further: bloodline presses the button, stops the request before it leaves, and shows you that request. Yes sends it as it is, once. No drops it, and nothing else leaves that page until the agent opens another. The page itself has already seen the press, so it may look as if something was sent. Links, searches and pages with an open live connection are asked about before the press instead.

You can answer in three places, and the first answer counts:

- **On the desktop** (Linux, with `notify-send`), in a notification with buttons. It never takes the focus.
- **In the chat**, for Claude Code, also inside T3 Code, where it is an approval card. Not for Codex: with full access, T3 Code says yes for it without asking you.
- **In a terminal**, with `bloodline approve`, for example over SSH.

`"ask": ["my-command"]` in the config replaces the notification, for example to reach your phone. It gets the question as JSON on its standard input, and prints `yes` or `no`.

A session that acts in nobody's name works like any browser: its pages may search, filter and send. That ends for good once a saved login, one of your secrets or a no from you is in it, and it never applies to the panel's tasks and routines. From then on what a page sends by itself is refused, and the agent is told to use `approve`.

In a session with a saved login, buttons called Post, Send, Pay, Delete and the like work only this way. It goes by their English names, so it catches a hasty agent and not a determined one. `"guard": false` turns it off.

## Sign-ins and secrets

When a page wants you to sign in, the agent calls `await signIn("github")`. You are asked first, then a window opens for you to sign in. `bloodline login github https://github.com/login` does the same from a terminal. Other threads use it with `session({login: "github"})`.

**Accounts you already have in a browser** need no new sign-in. When an agent needs one, you are asked "Use your browser account for this task?", and one yes is enough: no window opens and Chrome stays as it is. Or choose them yourself under Set up → Sign-ins, or with `bloodline login --from chrome --profile Work github.com`. Without a site the command lists them. See [browsers](docs/parts/KIN.md), [Firefox and Zen](docs/parts/FOX.md) and [using two accounts](docs/parts/WHO.md). Sign-ins of AI plans are never copied. Some sites keep a sign-in outside cookies, and some end one copy when the other renews it. Those need a sign-in of their own.

Sites renew their cookies as they are used. What one thread is given goes back to the saved login, and the others take it over on their next run, so it lasts as long as the site allows. A thread that ends up on a sign-in page keeps that to itself and tells the agent to ask you.

Before the first one, run `bloodline ws login.protect`. It makes a key in your keyring, and sign-ins are encrypted with it from then on. Without it, the cookies of ordinary sessions stay in memory and last as long as the daemon. After a restart or a screen lock, `bloodline ws login.unlock` opens them. Any agent of yours can use a saved sign-in, on its own site. The values of its long cookies are taken out of what the agent gets back.

A site can look signed out and prompt a renewal after you let a task use the account. Check the site and who is waiting. Only the names on the final card can continue from that answer. Replacing the account elsewhere does not answer it. This does not restrict separate agents that can already use your saved logins.

For a command-backed sign-in, fill the user name on the sign-in page first. `fillSecret` asks before submitting a simple form privately on that exact site. Configure them in `~/.config/bloodline/config.json`:

```json
{
  "secrets": {
    "SHOP_PASSWORD": { "origin": "https://shop.example", "command": ["secret-tool", "lookup", "service", "shop"] }
  }
}
```

The other settings, with their defaults, are at the top of [src/paths.rs](src/paths.rs). `"access": "read"` makes every session read-only.

## Built for Blood Browser

- Blood keeps the memory of every page a tab leaves ([#506](https://github.com/context-dot-dev/blood-browser/issues/506)), so `open` gives each address a new tab.
- Outlines come from its own accessibility tree. Building them with a script in the page, as Playwright does, could grow it by over 100 MB each time.
- Decimals typed into number fields arrive whole ([#411](https://github.com/context-dot-dev/blood-browser/issues/411)), and `fill` fails if the field stays empty ([#444](https://github.com/context-dot-dev/blood-browser/issues/444)).
- All threads on Blood share one browser process, each in a context of its own, over a private pipe with no open port. Threads on Chrome share another, except while borrowed by a browser script. Optional Lightpanda sessions only read public pages, each in its own process. `read` tries HTTP first, then a browser. `md` uses a short-lived `blood-browser`.

## Limits

- **What can't be promised.** Any other program that runs as you can read your files, answer a question in your place with `bloodline ws`, and use the sign-ins while they are unlocked. So can an agent with a shell. The questions guard against mistakes and against pages, not against a program you started.
- **Use Run it there only between machines you trust.** Update both ends together. Earlier versions of `bloodline far` gave the whole front socket. The pipe now accepts only receiver operations, including staging files, using your plan, scheduling work and answering questions on received jobs. It is not an account boundary. Normal SSH also gives a shell. Check the SSH host key. A remote machine can lie about its identity, results, pictures, requests and whether it stopped. Verify important work separately. Restoring a backup disconnects old jobs. A live database copy can duplicate a machine and its schedules.
- **A site decides what a request does.** You see the request as it leaves. A page can still say something to its own server by loading a script, or by a GET before any press. For a link you see where it leads, not where the site sends you on from there. A session that isn't signed in may send without a question.
- A page can learn something from which of its controls a task uses. So only the first four choices per message (a click, a value filled in, an option picked from a list, a page read again) may cause traffic, and the first twenty scrolls down a list. After that the page works offline, and only a lone link or button still leads on. A hostile page you named could still learn a few letters of what the task knows. Typing words that aren't in your message closes the page at once, and so does any step under a saved sign-in. Live pickers may stop then. Finish those in Chrome. Sites can tell which pages load, when and in what order. Site access allows other addresses there. Full access allows other sites too. Keep private work separate.
- Find searches open tabs locally after three characters. Disconnect pages to stop text scans. Tab names, Chrome history and saved pages are separate. To start work from a search miss, choose New task explicitly.
- Forget cancels pending panel retries and clears copies when Chrome reconnects. Unsaved drafts stay. It cannot recall a message already delivered, erase other programs’ files, or guarantee deletion from browser sessions, disk remnants or backups.
- When you take a page over, what it sends in the five seconds after your click or key goes out without a question.
- Headless Chrome has no WebRTC, WebTransport or background fetch, because nothing could hold what they send. Calls don't work in it.
- While a notification is up, other users of the computer can read its one line in the list of programs.
- When you hand a page to an idle Codex in a terminal, your sentence passes through `codex queue`, so for a moment other users of the computer can read it in the list of programs. The page isn’t in it. The text of a long page is a file for up to a day.
- **This is not a sandbox.** It keeps honest agents out of each other's way. An agent with a shell can read these files, and page code could be hostile: Blood Browser is pre-alpha, unaudited, and says its processes are not a security boundary. Use Chrome for accounts that matter.
- `page` has the common part of Playwright, not all of it. A missing method says what there is instead. There is no `route`, download or frame API.
- An outline gives refs to links, buttons and fields. Click plain text that acts as a button with `page.getByText()`.
- Read-only blocks requests other than GET, HEAD and OPTIONS. It doesn't cover WebSockets, or sites that change things on a GET.
- An agent with a shell could also press a button with `page.evaluate`, or answer its own question. `approve` keeps honest agents from acting on a guess, and shows you facts they didn't write.
- Two threads that renew the same login at the same moment can still sign each other out, on sites that accept only the newest token.
- An agent can still get a secret out if it tries, for example by having the page encode it.
- Without a conversation ID (as with Cursor MCP), the browser belongs to the connection, not the chat. Don't use a saved login on a shared connection. See [agent setup](docs/parts/PLUG.md).
- Built and used on Linux, and the workspace with its panel is for Linux only. On macOS only the tests of pages, jobs, approvals and sessions run. There, a request that waits for your answer can go out if the daemon is killed at that moment. On Linux Chrome ends with the daemon and nothing goes.

## Development

`cargo test` takes a few minutes and uses its own daemons, not yours. On Linux with `bwrap` it can't reach your desktop, so it raises no notifications. `cargo bench` measures what an agent waits for and what the machine pays. After installing a new build of the same version, run `bloodline stop`; the next call starts it.

### Old (`workspace` at `845bbac9`) against this branch, release builds, local Chrome

Memory is PSS of the daemon-and-browser tree except for "50 threads", which is the increment per added thread. Not every row has a memory reading.

| What | Command | Old ms | New ms | Old MiB | New MiB |
| --- | --- | --- | --- | --- | --- |
| open (small page) | `tests/speed-open.py OLD NEW --pages small --runs 5 --engine chrome` | 39.8 | 41.4 | 340.8 | 240.9 |
| snap (1,100 rows) | `tests/speed-snap.py OLD NEW` | 222.7 | 218.1 | — | — |
| click | `N=3 tests/speed-S-ACT.py OLD NEW` | 30 | 26 | — | — |
| read (1 page) | `RUNS=1 tests/speed-read.py OLD NEW` | 9.3 | 6.9 | 12.0 | 15.3 |
| read (20 pages) | same | 31.2 | 11.3 | 62.6 | 16.0 |
| read (200 pages) | same | 323.4 | 45.0 | 77.5 | 15.6 |
| cold start | `tests/speed-start.py 3 OLD NEW` | 70.2 | 37.9 | — | — |
| cold Chrome launch + first page | same | 341.8 | 300.8 | 424.0 | 353.0 |
| wake (1 saved address) | same | 179.3 | 146.6 | — | — |
| wake (1,500 saved addresses) | same | 370.9 | 201.0 | — | — |
| 50 Chrome threads, open each | `RUNS=1 ENGINES=chrome tests/speed-MANY.py OLD NEW` | 6065.6 | 4348.3 | 57.5 | 28.1 |

Found by alternating these pairs rather than assumed: a script that only sets the page title, never touching the body again, made every `open()` wait out a 1,500 ms "the page might still be filling in" timeout, the one real regression this round turned up (fixed in `src/browser/ready.js`; see its commit for the reproduction). Click correctness also changed, not just speed: in the "held move" case the old binary clicked the wrong, moved target 4 times in this run; the new one refused and reported "the target moved" each time.

| File | Holds |
| --- | --- |
| `src/client.rs`, `src/main.rs` | The two ways in |
| `src/daemon.rs`, `src/mcp.rs`, `src/jobs.rs` | The daemon: tools, limits, sleep |
| `src/session.rs`, `src/browser.rs` | A thread's cookies and tabs, and the browsers |
| `src/script.rs`, `src/page.js` | Running an agent's code, and the `page` it sees |
| `src/outline.rs`, `src/markdown.rs` | Pages as text |
