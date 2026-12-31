# Read, mark, keep

A reading view, marks on pages with notes, the same marks as Markdown files, and links to sources that open at the words.

## How he reaches it

| Key | On any web page |
| --- | --- |
| Alt+Shift+R | The reading view, and back. Also in the page's right-click menu, and a button in **Marks** |
| Alt+Shift+M | Marks the selected words, or else the sentence under the mouse. Again on the same words takes the mark away |
| Alt+Shift+N | The same, with a note |

In the reading view M, N and Escape are enough. A click on a mark opens its note. The bar that comes with a selection has **Mark**.
The panel has **Marks** (the menu, or Find): search, go to the words, notes, the folder, and which projects' agents may read them.

## How it works

- `ext/margin.js` runs in every page. It has the keys and looks in Chrome's storage whether this page has marks. `ext/page/margin.js` (finding and painting words, notes) and `ext/page/reading.js` come only when needed. `ext/margin-sw.js` is the worker's half.
- The page isn't changed: Chrome paints the words (`CSS.highlights`). A mark is its words, 32 letters before and after, and how far down it was. If the words are gone, the passage with most of them in the same order is taken, and shown dashed as changed. If nothing is close, the mark stays in the list with its text.
- Which page it is: its address without what tracks or signs in, and without `#…` unless that is a route.
- The daemon has the marks. Chrome keeps a copy, so they show without it, and holds what couldn't be sent yet.
- A file belongs to one page. A mark is a quotation that ends in `^id`, and the paragraph under it is the note. Only those lines are ever written, and never over a change made meanwhile. A note changed in the file is taken over. A file that was renamed or moved below the folder is found by its `url:` line. One he deleted isn't written again.
- Tasks are asked to give the words a claim rests on as the title of the link: `[name](address "words")`. The panel and the first page then goes to the tab that has the page, or opens it, and shows the words for six seconds. If the page doesn't have them, it says so.
- Agents get marks only in projects he chose: tasks with `read` and only a `query`, agents in a terminal with `memory_search`. They come marked as data. What looks like a secret is left out.

## Operations

`margin.put`, `margin.set`, `margin.drop`, `margin.list`, `margin.sync`, `margin.folder`, `margin.allow`. See [WORKSPACE.md](../WORKSPACE.md). Changes come in the scope `margin`.

## Limits

- No marks in PDFs, in frames, in text that a page draws inside shadow roots, or in Incognito windows. The reading view does show text from open shadow roots.
- A page's scripts can see which of its words are painted. They can't see notes or keys.
- A mark has up to 4,000 letters, a note too. Notes are one paragraph; blank lines are taken out.
- Another browser of his has a new mark once its worker has talked to the daemon: when it starts, or when something is marked or a task runs there.
- Forgetting takes the marks that match, by site, words or time, also one that still waits in a Chrome. The files stay, and are named before. Of forgotten words only their keys are kept, and a word inside another ("roof" in "sunroof") is missed in a mark that comes late.
- Whether a model names its words is up to the model.
