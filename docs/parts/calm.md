# Pages without clutter

Cookie questions, newsletter boxes, "open in app" bars, headers that eat the page, films that start by themselves, a page that no
longer scrolls after all that, ads and trackers. The same for his Chrome and for the pages of agents.

## How he reaches it

- It is on from the start. Nothing to set up.
- **One press shows the page exactly as the site made it**, also without his own changes to it: Alt+Shift+C on the page, the
  right-click menu, or the button in **This site** (⋯ or Find). It stays that way until the same press. The page loads anew, unless he has
  written something there. `chrome://extensions/shortcuts` can give it another key.
- **This site** also has what was hidden on this page, the switch for all sites, and the sites he wants as they were made.
- "Hide it, and say no to cookies" also presses the button that refuses, where a page has one. It is off until he chooses it. Nothing
  here ever presses "accept". For agents it only hides, because a press sends something.

## How it works

- `ext/calm-page.js` runs in each page from the first moment, in a world of its own. Common banners are hidden by name. Others are found
  by looking at a dozen spots of the window for what lies over the page, and by what it says. The daemon puts the same file into the
  pages of agents (`parts/calm.rs`).
- `ext/rules/noise.json` is made by `node ext/rules/make.mjs` from EasyList and EasyPrivacy: 100,000 hosts and their exceptions. Chrome
  keeps to it by itself. For agents the daemon reads the same file and refuses the request. Run make.mjs before a release: nothing
  fetches the list later.
- It looks when something is added to the page or the page is locked, a few times after loading, and after scrolling, and for no more
  than a fiftieth of the time. In the light browser of agents it uses no style sheet: one breaks pages there (Blood 0.1.11).
- What holds where is in `ext/site.js`. `ext/calm.js` tells Chrome which scripts go into which pages, also `page/bend.js` with his own
  changes ([bend](bend.md)). "ads" is a site that gets its ads, "off" one that is left as it was made.
- `calm.sync` keeps the choices in the daemon. Each has a time, and the last one holds, whether he made it here or in another Chrome.
  Without a daemon the panel goes by its own copy.

## Left alone

- Sign-ins, requests to pay for reading, boxes he opened himself, and cookie settings he asks for by pressing their link.
- Services that check whether he is a person, or whether a payment is his. EasyPrivacy blocks some. We don't: he would be shut out,
  and an agent would dodge a check.
- A site that won't go on without its ads. It gets them, and is kept in the list of sites as they are. The same press takes that back.
- localhost and other local names. A banner there is somebody's work. The same press turns it on.
- A page that is nothing but the question. It has to be answered.

## Limits

- An agent's light browser leaves out only scripts and pictures. That covers what they would load in turn.
- A tab an agent has open already keeps to the choices from when it was opened.
- Banners in languages other than English, German, French, Spanish, Italian, Dutch, Swedish, Danish and Polish are found only by name.
- Offers with a price and sign-in offers stay (booking.com, independent.co.uk): they may be his to answer.
- A banner can show for a moment on a site it isn't known on by name.
- Films inside a frame of another site play on.
- Ads that a site serves itself, from its own address, stay.

## Licence of the list

`noise.json` is adapted from EasyList and EasyPrivacy, by The EasyList authors (https://easylist.to), and is under CC BY-SA 3.0
(https://creativecommons.org/licenses/by-sa/3.0/). That holds for this one file. The program stays under its own licence.
