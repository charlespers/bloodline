# SAFE-05 · Sign in without showing a password to the task

Open **Set up → Sign-ins → Use a password manager**. Give the full sign-in
page, not the home page. Enter the exact user name and choose the manager.
Never put the password here. Press **Review sign-in**. Check the site, account
and destination, then **Sign in and save**. Agents can use this account.

Use an unlocked command line tool on the daemon’s PATH. Include the exact
HTTPS site in the entry. A related host or different port won’t do.

- Bitwarden: bw, item ID. A shell unlock does not reach a daemon started
  separately. Use an already unlocked CLI environment for bw only, such as a
  local bw launcher backed by your keyring. Don’t put keys in config.json.
- 1Password: op, item ID. Enable desktop integration and unlock it first.
- Proton Pass: pass-cli, pass://SHARE_ID/ITEM_ID.
- KeePassXC: keepassxc-cli, full database path and entry path. The database
  password must already be in Secret Service under the attribute
  bloodline-keepassxc with that full path as its value.
- pass or gopass: entry path. Put the password on line one, then login: and
  url: on separate lines. Unlock the GPG key first.

For a passkey or a page that needs scripts, choose **Bloodline browser** in
that browser’s panel, then **Open sign-in tab**. Pages disconnect. Switch tabs,
check the address and choose the saved account in the password field.
For a passkey check the prompt and confirm on your device. Check the account
on the site, then confirm in the panel. This uses the browser’s own filling.
Only new secure HttpOnly cookies from that host and port are taken. This can
take half a minute. If already signed in, sign out and back in on that page.
Close the tab before reconnecting pages. A live site can copy or show
what you enter. Only use this with a site you trust.

Automatic sign-in uses curl to fill an inert copy of a simple HTML form
and send the password once. No page code runs. No redirects are followed. It needs
a new HttpOnly cookie and a sign of success. This is not proof of identity.
The site itself receives the password and can lie or repeat it on later visits.
The manager and the operating system must be trusted too.

Front only: login.keys {name,url,account,manager,item?,database?}. Use the
command name or browser as manager. Answer the returned question id.
Watch logins for saved or error. A restart loses the request, never retries it.

When a sign-in ends, the question names who is waiting. Check the account,
site and destination again. Choose **Sign in with my manager** to renew it
without a window. **Sign in again** under Sign-ins also uses the same entry.
Changing the saved entry’s account or site, or changing the form, stops it.

For a one-time code on the form, or a code form in the answer, the manager
gets the first try (pass needs pass-otp and oathtool). If it has no code,
enter just the digits on the panel card and press Enter. The card expires
after three minutes. login.code takes {id,hash,code} without a retry key.
The answer record keeps only yes or no. Never put codes in chat.

Two unconfirmed sends for the same site and user stop manager sign-in,
even after a restart or under a different name. Use the browser instead.
An interrupted send counts. The saved page must still match, apart from
rotating form security fields. No script-only, multi-site or framed forms.
