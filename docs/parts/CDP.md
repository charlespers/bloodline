# Use a browser script

Run `bloodline cdp --thread work`. Keep the printed address private.
Pass it straight to the client. For example, with Playwright:

    const browser = await chromium.connectOverCDP(address)
    const [context] = browser.contexts()
    const [page] = context.pages()
    await page.goto(yourUrl)
    await browser.close()

For Puppeteer use `puppeteer.connect({browserWSEndpoint: address})`.
For browser-use use `Browser(cdp_url=address)` and `await browser.start()`.
The default context is this thread. Extra contexts start empty, only read and are discarded.

The front operation is `cdp.open {thread, engine?, login?}`. It returns `{url}`.
Only Chrome. No visible window. The daemon saves and reopens
the thread in a separate process, as after sleep. Unsent form input and
session storage do not move. Other jobs on the thread wait.
Only one connection, on IPv4 loopback, with the exact path and Host and
no Origin header. No discovery page. Disconnect to save the thread.
Use `bloodline session stop --thread work` to end it early.
The usual idle and memory limits apply. Get a fresh address next time.

This is a subset of CDP, not a way to administer Chrome. Use flattened sessions.
No local files, downloads, uploads, request interception or proxy settings.

## Use a sign-in

Add `--login NAME` to choose a saved sign-in. Omit it to keep the thread's
current one. Sign in only with scripts you trust. Use the default context,
not a new one. The sign-in is busy until you disconnect.
Even without a saved sign-in, a write waits in **Needs you** in the panel.
Click the waiting count to open **Questions**.
Check the method, address and data. Choose **Send** or **Don't send**.
Allow time in the script to answer. Close the connection to cancel.
A no stops traffic from that tab. Reload or use a fresh tab. Check receipts
before trying again. Background sends such as beacons, sockets,
unreadable bodies and competing writes can fail without a question.
Read-only threads cannot send. A Lightpanda thread stays read-only when
moved to Chrome. Use `session --no-read-only` after disconnecting to change
that. A site can act on a GET.

`Network.getCookies` (even for one URL),
`Network.getAllCookies` and `Storage.getCookies` return `{cookies:[]}`.
The client can't set or clear the jar through CDP. Network events omit
cookie headers and lists. Scripts can still see what a page can see,
including local storage and cookies available to JavaScript.
This is not a sandbox against the script or programs running as you.

## Local checks

`cargo test --test cdp` runs the protocol and isolation tests.
For `tests/apart.sh node tests/cdp.mjs`, set NODE_PATH to a folder
with playwright-core and puppeteer-core. Put a Python environment
with browser-use on PATH. Tested with 1.66.1, 26.3.0 and 1.0.12
respectively. This uses local fixtures and no models.
