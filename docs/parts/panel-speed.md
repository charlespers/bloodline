# The panel at the speed of the hand

Nothing here is new to look at. It is how the panel stays quick with 2,000 tasks, talks of 1,000 messages and answers of 100 KB.

## How it works

- **Parts.** Messages, the blocks of a long answer and the rows under "Earlier" stand in boxes of 25 to 50 (`.part`). Once a box has been drawn and isn't the last, it gets `past`: Chrome remembers how high it is and neither lays it out nor paints it while it is out of sight. A part begins only where nothing above it shares its space, so the page looks the same with it.
- **The end first.** A task opens with its last 12 messages, a long answer with its last two parts. What is above comes in the frames after, and what he sees stays where it is.
- **Only what changed.** `touch('talk')` draws the open task alone. `touch()` draws everything. A part in which nothing changed isn't looked at.
- **A growing answer** (`panel/grow.js`) is read again from its last three blocks on. More text can't change an earlier one.
- **The copy for the first picture** is written 0.2 s after a change, then at most every five seconds, and once when the panel goes out of sight. A hidden panel writes nothing.
- **Find** looks again only at what matched the letters before.
- **Scripts in his pages** don't listen to `chrome.storage`. If one does, every letter he writes in the panel goes to every tab.

## For who changes it

- Give `.part` boxes to anything with hundreds of rows. Call `settle(node)` once it is filled, never before: Chrome would remember an empty box.
- `#talk`'s children are parts now. Look for a message with `[data-message]`, not among the children.
- The heights in `.row { contain-intrinsic-size }` are those of its lines without the padding. Change them with the font, or the list jumps as it opens.

## Its limits

- After a crash of Chrome the first picture can be five seconds old. It is replaced as soon as the daemon answers.
- The first 50 ms or so after the page is there, before its script runs, a shortcut goes nowhere. Letters stay.
- Asking for all 36 files at once made the panel slower to start, and so did asking for none.

## Measuring

    DISPLAY=:7 node tests/speed-panel.mjs [--rounds 9] [--against OTHER_CHECKOUT] [--profile] [part of a name]
    DISPLAY=:7 node tests/panel-speed.mjs

The first gives times on a processor slowed four times, from Chrome's trace, and with `--profile` what each long frame was spent on. It has no limits, because a busy machine would fail them. The second tests that nothing is missed or moved.
