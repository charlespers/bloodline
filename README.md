# bloodline

Background browser sessions for coding agents, one per thread, on [Blood Browser](https://bloodbrowser.context.dev/). One small Rust program: a daemon that owns the browsers, and an MCP server and command line that talk to it. It never touches your own browser, screen or mouse.

An agent's MCP server takes 0.9 MB and starts in a millisecond. Twenty threads can each open a local page, read it and click in 0.13 seconds together.

## Install

Needs Linux or macOS, [Rust](https://rustup.rs), `blood-browser` on the PATH, and ideally Chrome, Chromium or Brave for the pages Blood gets wrong. On Windows, use it in WSL.

```sh
cargo install --path .
bloodline doctor
```

Then add the command `bloodline mcp` to your agents:

```sh
claude mcp add --scope user bloodline -- bloodline mcp
codex mcp add bloodline -- bloodline mcp
```

In T3 Code, one MCP server entry covers every provider. Agents without MCP can use the command line: `bloodline help`.

## What agents get

| Tool | Use |
| --- | --- |
| `read` | Pages to Markdown, up to 20 at once. If Blood is refused or finds almost no text, it tries Chrome. |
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

## Your yes

`await approve(button, "Publishes the campaign")` is for steps that act in your name. The agent fills everything in first. You then see its words, and apart from them what the page itself shows: the button, the address, what the fields hold, the amounts, and a picture with the button outlined. Bloodline presses the button if you say yes and the button, address, fields and amounts are still the same. The page waits for up to 12 hours.

You can answer in three places, and the first answer counts:

- **On the desktop** (Linux, with `notify-send`), in a notification with buttons. It never takes the focus.
- **In the chat**, for Claude Code, also inside T3 Code, where it is an approval card. Not for Codex: with full access, T3 Code says yes for it without asking you.
- **In a terminal**, with `bloodline approve`, for example over SSH.

`"ask": ["my-command"]` in the config replaces the notification, for example to reach your phone. It gets the question as JSON in its last argument, and prints `yes` or `no`.

In a session with a saved login, buttons called Post, Send, Pay, Delete and the like work only this way. It goes by their English names, so it catches a hasty agent and not a determined one. `"guard": false` turns it off.

## Sign-ins and secrets

When a page wants you to sign in, the agent calls `await signIn("github")`. You are asked first, then a window opens for you to sign in. `bloodline login github https://github.com/login` does the same from a terminal. Other threads use it with `session({login: "github"})`.

Sites renew their cookies as they are used. What one thread is given goes back to the saved login, and the others take it over on their next run, so it lasts as long as the site allows. A thread that ends up on a sign-in page keeps that to itself and tells the agent to ask you.

The cookies are kept in a file only your user can read. They are not encrypted, and any agent running as you can use them.

Secrets are filled in on one exact site and removed from output. Configure them in `~/.config/bloodline/config.json`:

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
- All threads on Blood share one browser process, each in a context of its own, over a private pipe with no open port. Threads on Chrome share another. `read` and `md` start a short-lived `blood-browser` for each page.

## Limits

- **This is not a sandbox.** It keeps honest agents out of each other's way. An agent with a shell can read these files, and page code could be hostile: Blood Browser is pre-alpha, unaudited, and says its processes are not a security boundary. Use Chrome for accounts that matter.
- `page` has the common part of Playwright, not all of it. A missing method says what there is instead. There is no `route`, download or frame API.
- An outline gives refs to links, buttons and fields. Click plain text that acts as a button with `page.getByText()`.
- Read-only blocks requests other than GET, HEAD and OPTIONS. It doesn't cover WebSockets, or sites that change things on a GET.
- An agent with a shell could also press a button with `page.evaluate`, or answer its own question. `approve` keeps honest agents from acting on a guess, and shows you facts they didn't write.
- Two threads that renew the same login at the same moment can still sign each other out, on sites that accept only the newest token.
- An agent can still get a secret out if it tries, for example by having the page encode it.
- Cursor and Grok don't tell MCP servers which thread is calling. Their sessions are still separate, but last only as long as the MCP connection, and aren't shared with `bloodline` in their shell. Job ids work in both.
- Built and used on Linux. On macOS only the test suite has run.

## Development

`cargo test` takes about five seconds and uses its own daemons, not yours. `cargo bench` measures what an agent waits for and what the machine pays. After installing a new build of the same version, run `bloodline stop`; the next call starts it.

| File | Holds |
| --- | --- |
| `src/client.rs`, `src/main.rs` | The two ways in |
| `src/daemon.rs`, `src/mcp.rs`, `src/jobs.rs` | The daemon: tools, limits, sleep |
| `src/session.rs`, `src/browser.rs` | A thread's cookies and tabs, and the browsers |
| `src/script.rs`, `src/page.js` | Running an agent's code, and the `page` it sees |
| `src/outline.rs`, `src/markdown.rs` | Pages as text |
