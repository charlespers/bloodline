# Tabs put away

Tabs he left alone go away by themselves, with their text and his place in them, and come back with one press.

**How he reaches it:** the menu, **This Chrome**, **Tabs put away**. Or type "put away" in Find. Nothing happens before he turns it on there.

- **Put away tabs left alone for** 1 hour to 30 days, 12 hours at first. It looks every 15 minutes. **Check now** does it at once, with the same limit.
- **When you open a page twice, go to the tab that has it.** Separate, and off as well. Only a new tab in front, in the same window, with the same address, title and text, that he hasn't touched.
- **Bring back** opens the address and goes to where he was. **Saved text** shows what was on it, also when the site is gone.
- Words from the page find it: here, in Find and in Memory. "Last week" and a word he remembers is enough.

## What stays open

Pinned tabs, groups, splits, tabs with sound or a film he began, pages where he wrote or a field isn't as it was, pages with a password field, a frame or an editor, Incognito, sleeping tabs, tabs from before the panel started, and addresses with something private in them. When in doubt a tab stays.

## How it works

`ext/tide.js` reads the page, sends it with `tide.save`, looks at the page once more, and only then closes it. If it is stopped in between there is a copy and an open tab, never neither. `tide.get` reads one copy. The switch is in `chrome.storage.local`, as that for recording what he reads. While it is off there is no timer, and the daemon isn't asked.

A page he leaves every day doesn't fill the disk: the same words are kept once, other versions three times. Agents don't get these copies.

## Limits

- Copies have up to 60,000 letters, no pictures and nothing he typed. They stay until he removes them in **History and forgetting**.
- The place can be off on a page that changed, or that scrolls inside a part of itself.
- Chrome can't check and close in one step, so a page that changes itself in that moment is closed all the same.
- The search is by words, not by what is meant. "Last week" covers 14 days.
- Memory is Chrome's business: its Memory Saver puts tabs to sleep, and its task manager shows what they take.
