# Chrome release checklist

**Policy (Linux, default).** Use `bloodline setup`. The release binary contains the panel.
Setup signs a CRX3 with a root-only key made once on that machine. It installs
the CRX, updates.xml and a separate ExtensionInstallForcelist. The native host
allows just that ID. Keep /etc/bloodline/panel.pem in place. Do not share it.
Run setup again to update, not setup --remove. Removal deletes the key.

**Store (separate channel).** Upload the release's store.zip to a **draft**.
[Chrome assigns its ID](https://developer.chrome.com/docs/extensions/reference/manifest/key).
Use the same item for every version. Pin the item ID in packaging/store-host.py
and rebuild before offering this channel. After installing the store extension
and binary on Linux, run `python3 store-host.py` instead of setup. This registers
the native host for that one origin. Don't mix channels. No desktop shortcuts,
bar or policy on this route. The unpacked development ID from ext/manifest.json
is opocjdfdcklncfmgjejejadimdfigcac. It is not a store reservation.

## [Privacy form](https://developer.chrome.com/docs/webstore/cws-dashboard-privacy)

Single purpose: work with local agents beside the pages a task uses. Send page
context to a task, follow work and review questions without leaving the browser.

| Permission | Why |
| --- | --- |
| `alarms` | Revisit task tabs after a delay to close untouched agent tabs. |
| `contextMenus` | Start a task or attach tabs and page material from the right-click menu. |
| `declarativeNetRequest` | Block listed ads and trackers with bundled rules. This runs across sites even outside tasks. |
| `history` | Find previously visited addresses and remove extension pages from browser history when forgetting. |
| `nativeMessaging` | Connect to the separately installed local program for tasks, context, questions and actions. |
| `scripting` | Run packaged readers, selection and form tools and insert styles into chosen pages and frames. |
| `sessions` | Find recently closed tabs and reopen a closed tab or window. |
| `sidePanel` | Keep the task and its questions beside the current page. |
| `storage` | Keep the profile ID, preferences, drafts, retries and cached workspace views across disconnects. |
| `tabGroups` | Name, colour and collapse the tabs for a task. |
| `tabs` | Read tab addresses and titles for search, grouping and attachments. |
| `<all_urls>` | Tasks can span sites, frames and background tabs. Content scripts handle selection and shortcuts, readers extract text, and capture can take pictures. Optional visit memory reads pages after five seconds. |
| `activeTab` | Present in development and policy builds. Omitted from the store ZIP because all-sites access already covers normal web captures. |

Remote code: no downloaded extension scripts. The native program runs separate
tools. Page and model replies are data, not code loaded into the extension.

Disclose web history, activity, website content, personal identifiers and
communications. Pages, forms, messages and pictures may also contain health,
payment, location or authentication data. Do not claim these cannot leave the
machine. Data goes to the local program. Tasks can share context with the
selected plan, connected services, paired phone or remote machine. Routines can
run unattended. Local history, drafts and memory may outlive the browser.
Forgetting cannot recall copies sent to other services.

Before submitting, publish a matching privacy policy with retention, deletion,
recipients and a support address. Review limited-use certifications yourself.
Flag the always-on blocking rules and broad access for single-purpose review.
Do not promise approval. Give reviewers Linux setup steps and a fresh profile,
never an account or credentials.

Test before submission: on a private DISPLAY with BLOODLINE set to the built
binary, run `node tests/ship.mjs dist/*-store.zip`. This unpacks the ZIP in
Chrome and pins the temporary ID in a test home. It isn't store approval.
