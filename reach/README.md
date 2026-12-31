# The phone

Off by default. The computer must be awake and connected. The Omarchy bar tells bloodline when the screen locks. Do Not Disturb, screen sharing and fullscreen alone don't send questions to your phone.

1. Install current Tailscale on both devices. Join your own private network. Use a user account on the phone, not a tagged device. Turn on MagicDNS and HTTPS. Use a machine name you can make public: it goes into certificate logs. Restrict access to port 8443 to your phone. Keep this origin for bloodline alone. Never use Funnel.
2. Run `bloodline phone pair`. The first time, check `tailscale serve status` for conflicts and run the printed Serve command. It needs sudo to reach the private Unix socket. It does not open a LAN port. Use a version with Unix proxy support (see the [Serve CLI](https://tailscale.com/docs/reference/tailscale-cli/serve) and [proxy headers](https://github.com/tailscale/tailscale/blob/v1.98.0/ipn/ipnlocal/serve.go)).
3. Scan the QR. In Safari on [iOS 16.4 or newer](https://webkit.org/blog/13878/web-push-for-web-apps-on-ios-and-ipados/), choose Share → Add to Home Screen, then open the app there. In Chrome on Android, open the page. Enter the eight digits from the terminal. Tap **Pair phone**, then **Turn on alerts**. Lock the desk with a question open to test.
4. Open an alert. Read the card down to the buttons. Tap a choice. To approve a send, type yes and tap **Confirm**. Nothing in an alert can answer.
5. Check with `bloodline phone`. Pairing again replaces the previous phone. Keep the app and enter a new code after a day, a change of Tailscale address or a loss of browser storage. Turn alerts on again. Run `bloodline phone off` to revoke. Remove the mapping with `sudo tailscale serve --https=8443 off` before reusing this address. Remove the app and clear its site data too.

The daemon sends an [empty Web Push](https://developer.apple.com/documentation/usernotifications/sending-web-push-notifications-in-web-apps-and-browsers) with curl. The service sees timing, subscription, network addresses, public signing key and the desk's HTTPS name. No title, text, picture, link, phone key or answer. “Open bloodline to check” comes from the phone itself. Alerts may arrive late or not at all. Open the app to check. The desk remains the source of truth.

Why this route: the LAN alone doesn't reach outside or give us trusted HTTPS for push. [Self-hosted ntfy](https://docs.ntfy.sh/known-issues/) adds a server and iOS forwarding; even encrypted notices need a private return path. [T3 mobile alerts](https://t3.codes/docs/mobile-notifications) require Connect and don't provide a general bloodline card and answer channel. [Serve](https://tailscale.com/docs/features/tailscale-serve) covers both directions without a public server or a private CA on the phone.

## What to trust

- A Wi-Fi neighbor can't connect to the Unix socket. A peer allowed through Serve can see setup, deny service or use up five guesses per five-minute code. Keep the terminal private. The QR contains only the address. Serve must supply the HTTPS origin, user and client address. We trust the local daemon, Tailscale and this Linux account. Other programs running as you can bypass these checks.
- A hostile web page can navigate to setup. DNS rebinding cannot address the socket. We check the proxy Host and forwarded name, reject frames and cross-origin writes, issue no cookies or CORS permissions, and require JSON, an exact Origin and a custom header. A page at this exact origin could read the key. Never share it, including with another path or a previous service worker.
- A paired browser stores a random key in origin storage, not a URL. The desk keeps its hash and binds it to one Tailscale address for 24 hours. Keys and subscriptions are excluded from backups. An app on the phone shares its network, not the browser's storage. An unlocked stolen phone, compromised browser, keyboard, accessibility service or app with control of the screen can act as you. Revoke at the desk and remove the device in Tailscale. A request already accepted may finish. Revocation can't erase what was seen.

## Morning and evening

Choose digest delivery on quiet routines. Set a time routine with a digest trigger. For example:

```
bloodline ws routine.put '{"name":"Morning brief","instructions":"Collect quiet runs","trigger":{"digest":true},"schedule":"0 8 * * *","engine":"none"}'
```

Open the app and tap a brief under the questions. It keeps the two latest in view. A new brief since pairing rings when the screen is locked, or on the next lock. An empty brief doesn't ring. No second schedule, summary or model call.

## Tasks

Tap **Tasks**, then a task title. Check the plan and access before using **Send line**. It adds a user message with the task's existing permissions, even full access. A stolen unlocked phone can do that too. The list shows up to 1,000 recent unarchived tasks, not conversations. Use **Stop task** on active work, or **Stop everything** to pause all agents and browsers. Resume only from the desk. These controls are available even if the screen is unlocked.

## Start a routine from another program

Choose an enabled routine. Its plan, unattended consent, change checks, budget and access still apply. Anyone with the key and network access can spend that budget. This is a signal only. Nothing in its body goes to a task, file, model or shell.

```sh
umask 077
bloodline ws reach.hook '{"id":"ROUTINE"}' > trigger.json
```

That creates a key, replacing any previous one. Keep the file private and out of Git. By default only a program here can call it, through the returned Unix socket. To also accept calls on the private network, include `"host":"desk.example.ts.net:8443"` with your own Serve name. Point Serve at the returned socket exactly as for the phone. A phone pairing is not needed. Never enable Funnel. The key stays active until revoked, replaced or disabled. Reissue after changing the routine.

Sign the raw bytes with HMAC-SHA256 using the secret as ASCII, **not** hex-decoded. Send a fixed Content-Length, up to 256 KiB. Use Unix seconds within two minutes of the desk. Use a fresh event id, 16–64 ASCII letters, digits, hyphens or underscores. Example from the same machine:

```python
import hashlib, hmac, http.client, json, secrets, socket, time
with open("trigger.json") as f:
    hook = json.load(f)
path, body = hook["path"], b""
now, nonce = str(int(time.time())), secrets.token_hex(16)
signed = f"POST\n{path}\n{now}\n{nonce}\n".encode() + body
signature = hmac.new(hook["secret"].encode(), signed, hashlib.sha256).hexdigest()
c = http.client.HTTPConnection("localhost", timeout=30)
c.sock = socket.socket(socket.AF_UNIX)
c.sock.settimeout(30)
c.sock.connect(hook["socket"])
c.request("POST", path, body, {"Content-Type": "text/plain", "X-Bloodline-Time": now,
    "X-Bloodline-Nonce": nonce, "X-Bloodline-Signature": signature})
reply = c.getresponse()
print(reply.status, reply.read())
```

For the private address, replace the connection block with `c = http.client.HTTPSConnection("desk.example.ts.net", 8443, timeout=30)`. A 202 means the event was accepted, not that the job succeeded. A 409 can mean it already ran. A crash or pause may spend an event without a run. Check `bloodline ws run.list` before sending a new event. Revoke with `bloodline ws reach.hook '{"id":"ROUTINE","off":true}'`. Turning off a phone does not revoke a trigger.
