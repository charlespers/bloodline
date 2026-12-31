# Watched pages

He points at something on a page, chooses what he wants to hear of, and presses Watch. Bloodline looks at the page by itself and tells him when it is so.

## How he reaches it

- **On the page:** right-click the thing and choose **Tell me when this changes…**, or press **Alt+Shift+W** and click it. Marked text has **Tell me when…** in the bar above it.
- **In the panel:** **Watched pages** → **Watch something on this page**, or the same by name in the menu and in Find.
- The card says what the thing is now and offers what fits it. A price: under a limit, cheaper, changes. A number: changes, under, over. “Sold out”: in stock. Words: changes, or says what he writes. **More around it** takes the part of the page around the thing.
- **What happened** is under News on the first page of the panel, and in the bar’s count until he opens it. There is no notification.
- **Watched pages** lists each with its value, a line of its past and the last look. Opened, it has Look now, Stop watching (with Undo) and his sign-in. What he asked for in words (“tell me when this drops below 300”) stands below, and is a routine.

## How it looks

- Getting a page is `parts/read.rs`, the same for these and for the routines: one plain GET without cookies, and a Chrome without a window only when the thing isn’t there otherwise, or says something else than he sees. Some pages hold a 0 in its place until their scripts have run. A look only reads: see the gate in `src/browser.rs`. No model has a part in it.
- **Finding it** (`eye/place.rs`): by its id and marks, the words before and after, the heading above, and the words and link of its row, together. If two things fit equally, or its row is gone, it is not found. What looked like it on the day he pointed is never taken for it.
- **What seems new is looked at twice.** In a part of a page only what both looks have counts, so ads and tips that differ each time are no news. Neither are clocks, “5 minutes ago”, visitor counts, lines that only changed places, and lines that were there before.
- **How often:** an eighth of the time it usually stays the same, between 10 minutes and 12 hours by kind. Those due together share one waking of the computer, through the timer of the routines.
- **With his sign-in** only after he chose that for this watch. It uses a saved one, or brings the one of his Chrome. What the site renews goes back to it.
- **When it can’t be seen:** shown in the list at once, and told once after three looks in a row, sooner for a sign-in, later for errors of the site. A lost connection of his own is no news for a day.

## Operations

`eye.list`, `eye.propose`, `eye.put`, `eye.set`, `eye.look`, `eye.drop`, scope `eyes`, in the table of [WORKSPACE.md](../WORKSPACE.md). An agent may use none of them.

## Limits

- “Sold out” and “in stock” are known in English and a few other languages.
- Sites that check for programs are not watched. It says so and doesn’t try to get past.
- A page that shows something else to everyone who is signed out says that when the watch is set. Prices by country or account can differ in the same way.
- An ad that changes less often than every few seconds, and isn’t marked as one, counts as a change of the part it stands in. Pointing at the thing itself avoids it.
- To change a limit he stops the watch and points again.
- Pages whose address stays the same while their content depends on clicks can’t be found again.
- Of a part of a page the first 24,000 characters are watched.
- While everything is stopped, nothing is looked at.
