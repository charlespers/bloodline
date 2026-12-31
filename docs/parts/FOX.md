# Firefox sessions

Install Firefox on your PATH. Run `bloodline session --engine firefox --thread work`
in the agent's thread, or use `session({engine:"firefox"})` from MCP.
Then use `bloodline run --thread work` or `read --thread work`. For example:

    await open("http://localhost:3000")
    await page.getByLabel("Name").fill("Lee")
    return snap()

Use `ref('e…').click()` with the number from the outline.
`page.screenshot()` takes a picture. To save a file, use
`approve('a#file', 'Save the report', {download:true})`.
Check the address and choose Download. Use the returned path.
`read` opens public pages separately, without the thread's account.
It fetches a page directly and opens Firefox only if the page needs its scripts.
Markdown conversion still needs blood-browser.

Tested with Firefox 162 on Linux. No window or extension. One temporary
profile, a separate Firefox container per thread, and a random loopback
WebDriver BiDi port. Other local programs aren't isolated from that port.
Outlines use the top document's visible text and locator roles, not
Firefox's accessibility tree. No takeover, embedded frame review or
user file upload. Panel tasks continue to use Chrome.

Use `await approve('button', 'What this sends')`. Answer in the panel
or with `bloodline approve`. Links and GET forms ask before the click.
For other buttons the click happens first. The review holds one request,
not the page. A site can act on a GET and see the click even after No.
Firefox blocks unattended writes even in a signed-out thread. WebSocket
upgrades are refused. SharedWorkers, service workers, WebRTC and
WebTransport are off. Sites that require them may not work. Use Chrome
instead. If Firefox cannot set up interception the session won't start.

## Bring a sign-in

In Set up → Sign-ins choose Use browser accounts. Or list profiles with
`bloodline ws history.chrome`. Use the name, folder or full path:

    bloodline login --from firefox --profile Work shop.example
    bloodline session --engine firefox --thread work --login shop

For Zen use `--from zen`. With one profile you can omit `--profile Work`.
Without site names, this lists likely sites. This uses login.chrome and login.bring.
It saves cookies for each named site and its subdomains in the same
encrypted vault as Chrome imports. It skips containers, partitions,
expired cookies, blocked sites and AI plans. Only cookies saved on disk
can come over. Some sites need more. No passwords or extensions.

## Bookmarks and history

    bloodline ws history.import_firefox '{"profile":"/full/profile/path"}'
    bloodline history search WORDS

Or choose History and forgetting → Bring in from a browser. This imports addresses and titles once,
not page contents or future visits. It uses history privacy rules and
skips forgotten pages. Firefox does not record a reliable password-form
flag. Sign-in addresses are filtered by name. Block private sites first.
