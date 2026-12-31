# Check app

Choose **Check app** beside the local tab name in the panel, or find it in
the menu. Check the address and press **Check app**. Choose **Steps and
picture** to see a problem. Or run `bloodline check localhost:3000`.
It prints picture paths and exits with a nonzero status on problems or failure.

On any address that isn’t this computer it only looks: a GET can order
something. Pressing and typing there needs his yes, one site at a time, in
the panel. A port that `ssh` listens on counts as somebody else’s. Other
tunnels can’t be told from an app of his own.

Give HTTP or HTTPS, without a sign-in, query or fragment. Only the named
origin can load. A GET can still change server state. Use throwaway data. Writes, sockets and other sites are blocked,
which can break an app that needs them. Never use a production account.

`qa.check` runs two scripts in headless Chrome without your cookies or
a model. At 1,200 px one presses Tab, enters test text in empty fields and
tries buttons. At 400 px the other looks for sideways scrolling and tries
buttons without filling anything in. Up to ten actions each. No links, form
submissions, other documents or attempts to get past sign-in.

The check looks for console errors, exceptions, HTTP errors, buttons with
no click handler or visible response, fields emptied on blur, controls out
of Tab order and missing names in Chrome’s accessibility tree. Locations
are browser source lines or selectors, not a diagnosis. Pictures last about
a day. A finding must repeat after the same steps in a fresh context.
This resets the browser, not the server. Slow responses, delegated handlers
and changes beyond the first screen can be missed. Intentional behaviour
can repeat too. A clean run is not proof the whole app works.

## Ask for a fix

Under **Steps and picture**, choose **Give to a thread**. Check the
destination, words and picture before **Send and check again**. Local
threads are ranked by the listening server and folder, not commit history.
The thread gets the finding as untrusted page data via `thread.page`.
**Take it back** can cancel a waiting delivery, not a received one.

Keep this screen open. After the same receipt is read and that turn ends,
the panel retries the original address once. A changed local server, lost
receipt, closed screen or restart can prevent it. Use **Check again**
for a new report. No answer from a model counts as proof of a fix.

## Keep the paths

**Paths tried** shows the actions even on a clean run. **Save Playwright
test** downloads the paths from that run. Or export a fresh run:

    bloodline check localhost:3000 --playwright > check.spec.mjs
    npx playwright test check.spec.mjs

Use a project with Playwright Test and Chromium installed. Review the
address and selectors before committing. The test uses new contexts, blocks
service workers, sockets, redirects and requests other than same-origin
GETs. It checks the recorded actions, console, HTTP responses, layout and
specific control findings. It does not discover new paths or repeat failures.
Run only against trusted test apps. This is not a network sandbox.
