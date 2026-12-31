# A table that fills itself

"The ten best standing desks under 800 with weight limit and warranty" becomes a table in a page of its own. Rows are things, columns are questions, and each cell shows what a web page says, with the line that says it.

## How he reaches it

- **Tables** in Find (Ctrl+K), behind the ⋯ button, or after `/` in the box: a new one, and those he has. A message that reads like a table ("the ten best…") gets the offer **Make it one**.
- The table itself is `sheet.html`, an ordinary tab.
- He has a list already: he pastes it into the second field, one name or address per line, and says above what he wants to know.

In a table: type a name at the right end of the headings for a column, or a name or address under the last row for a row. Press a cell to see its line, Enter again or ↗ to open the page there. Arrow keys move, Delete on a name takes the row out. The box at the bottom takes sentences: "only those in stock", "five more", "cheapest first". **Refresh**, **Copy** and **Save as CSV** are at the top.

## How a cell is filled

1. The pages of a row are read by the daemon, first without their scripts. No model takes part.
2. The small model of his plan gets the pages as numbered lines and answers with a value and a line number. It has no tools.
3. The daemon looks whether all words and numbers of the value stand in that line. If not, the cell stays empty. So a quote is always the page's own text. The check can't tell whether the line is about the right thing.
4. For what is missing: links on the same site that the model points at, then the page with its scripts, then a web search by the plan's own tool. Ten rows are searched for by themselves, the others with **Look further**.

Pages that disagree both show. A cell without a source says "Not found".

**Refresh** reads the pages again. Where a line and its neighbours still stand, nothing has changed and no model is asked. The rest is looked up again, and "Was …" marks what differs. A page that can't be read keeps its value, with "As of".

## In the store

`sheet` has the columns, rules and totals, `sheet_row` a row with its cells, `sheet_page` the text of each page read, used for a day. A cell to be filled is `wait`. So a stop, a limit or a restart loses nothing, and **Go on** does the rest. Nothing starts again by itself. The text of a page goes after 30 days. Forgetting takes tables, rows and page texts too.

A cell is `{s: wait/ok/none, v: [{v, y?, from: [{url, page, title, quote}]}], was?, at, old?}`. `y` is the answer in a yes or no column.

## Limits

- 200 rows and 20 columns. Claude Code or Codex only: the others have no search here.
- A model or a page can't name an address in his own network. Only what he typed himself may be there. A public page that sends the reader on into it is thrown away, but by then it was asked for. A page's links are followed within its own site.
- Forgetting by time goes by when the table was made.
- Blocked sites stay closed. A site that refuses programs is left alone, and the row says so. PDFs aren't read.
- No sign-in is used. Pages are read as a stranger sees them, with the prices and language of his country.
- A value that a spreadsheet would take for a formula gets an apostrophe in CSV and when copied.
- 50 rows by 5 columns took 101 s, 37 questions with 10 searches, and 620,000 tokens with Haiku. It found 150 of the 250 cells. Of 200 cells read against their pages 190 were right: 142 of 150 values, 48 of 50 “Not found”. That was before the last corrections, and the big table was not measured again. The wrong ones were mostly the wrong line of the right page: a plan that isn't the cheapest, an office for a headquarters.
