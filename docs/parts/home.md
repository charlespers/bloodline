# The first page

What a new tab of `bloodline browser` shows. His own Chrome keeps its own new tab.

**How he gets there:** `bloodline browser`, then Ctrl+T, Ctrl+N or +. The cursor is in the line.

## The line

It says what Enter does before he presses it.

- An address or a site he knows: **Go to**. The first letters of a site he has been to twice are enough.
- Anything else: **Search the web**, with the search engine set in Chrome.
- **Give an agent**: the row below, or Ctrl+Enter from anywhere in the line. It names the plan that gets the words. Words go to a plan only this way, or when there is more than one line of them (Shift+Enter).
- Below these are open tabs and pages of his history. ↓ and ↑ choose, Escape empties the line.

## The lists

- **Waits for you**: open questions, then what is stuck or failed. A question opens in place and is answered there, under the same rules as in the panel.
- **Finished**: what tasks and other agents ended in the last seven days and he hasn't read. Enter shows the whole result in place and marks it read. It stays until he leaves the page.
- **Left halfway**: an article read past the first screen, a form with two fields filled in, a video past 20 seconds. Enter goes to the open tab, brings back the closed one, or opens the address at the place where he was.
- **Projects**: the ones used last. Each opens its tasks.

↓ from the empty line goes into the lists. Delete takes a row of Finished or Left halfway off the list, and Undo brings it back. Escape goes back to the line.

## How it works

- `home.get` gives all lists in one answer, `home.seen` marks them read. The page draws its copy (`home:kept` in `chrome.storage.local`) first and asks the daemon after that.
- Chrome takes a new-tab page from an extension for every profile or for none. So `home-sw.js` puts this page in place of the empty tab, only where the native host says it is the browser of `bloodline browser`. It opens a new one and closes the empty one, because otherwise the cursor stays in the address bar.
- Chrome counts this page among the closed tabs. Ctrl+Shift+T therefore skips it.
- `page/middle.js` runs only in this browser. It keeps the address, the title and how far he was, never what he typed. This stays in the browser and goes to no agent and not to the daemon. It goes when he deletes the page from Chrome's history, when he has anything forgotten, or after 14 days.

## Limits

- What he typed in a form is kept by Chrome, not by us. It comes back while the tab is open or among the last 25 closed ones. Chrome writes it down a second or two after the last letter, and never for fields the page excludes. A form that can't come back isn't listed.
- Videos inside a frame of another page aren't noticed. A page that loads more while he scrolls isn't an article.
- Of an agent in a terminal or in T3 Code there is only its last line, not the whole answer.
- Incognito windows have Chrome's own page.
