# Agents at work

Every agent that has a browser, with a small live picture of its page: who, what it does, how long, and what it waits for. One of them large: its last steps, a word to it, a stop, and the page in his own hands. Code: `parts/wall.rs`, `ext/panel/wall.js`, `ext/wall.html`.

## Where he finds it

- In the panel: **See their pages** beside Working, `Alt+V`, or Find and the menu under "Agents at work".
- As a window among the others: `Super+Alt+Shift+KEY` (KEY is the letter of the panel), or `bloodline open agents`. A newer one takes the place of the last.
- From any tab: the command "Agents at work" has no key. He can give it one at `chrome://extensions/shortcuts`. Chrome lets us suggest four, and they are taken.

Those that ask come first, then those at work in the order they began, then idle ones that still have a page. Agents at work without a page are rows below, and under them the browsers that are asleep and the tabs that tasks have in his Chrome. Arrows go about, Enter opens, Escape goes back.

## Take over

**Take over** or `Alt+V` in the large view. The agent finishes its step, then mouse and keyboard go to the page, and the agent waits. `Alt+V` hands it back. So does leaving the view or closing it. If he is only elsewhere, the agent has it back after ten minutes.

The same page opens when an agent asks him to take over (`takeOver` in its code) and he says yes. If no page of ours is open then, a window comes for it, laid among the others.

What he presses or types there needs no yes. Once he had a page of a real site in his hands, the session counts as his from then on, whatever he did there: with the mouse alone he can sign in too. The agent then asks before it sends anything from it, also from other tabs. Pages on this computer don't count.

## What isn't shown small

A page with a field for a sign-in, a password, a code or a card that can be seen, or with a card's number in any field. Frames of other sites and open shadow roots are looked into. It is checked before and after each picture. A page that can't be checked isn't shown either: Chrome lets nobody ask a page while its next one is held for his yes. The large view shows everything, because he asked for it.

## What it costs

A picture is made only for what is on the screen: not for a hidden page, one scrolled away, or a workspace on which nothing is painted. Small ones once a second at most, the large one up to four times, more in his hands. A page that stands still costs nothing. On one that moves the cast is switched off between two pictures, because Chrome copies every frame while it is on.

`node tests/wall.mjs --measure 1 10 30` with a release build gives the numbers. `node tests/wall.mjs` tests all of it with real browsers, `LOOK` makes the screenshots.

## Operations

`wall.list`, `wall.steps`, `wall.look`, `wall.take`, `wall.hand`, `wall.cancel`, in the table of `WORKSPACE.md`. An agent may use none of them.

## Limits

- A closed shadow root can't be read. It counts as private only while the cursor is in it.
- Text that shows a secret outside of a field isn't recognised.
- An agent in a terminal takes a message with its next step, through its hooks, and can't be stopped from here. **Stop this step** ends only what its browser does.
- An agent that uses a browser of another program isn't seen. It is a row without a page.
- Steps are kept in memory, the last twelve of each. They are gone when bloodline starts again.
