# Videos you can search

Beside a page with a video, one line above the box in the panel says **What is said in this video**. It is also in the menu under **This page**, in Find
and after `/` ("transcript" finds it). Nothing of the video is read before he opens this. The line only looks whether there is a video.

- **Text.** All captions, a sentence or two to a row. The row that is spoken is marked and stays in view until he scrolls. A press on a
  row plays from there. Several languages: the list at the top right.
- **Find.** Words in the box filter the rows at once. Enter goes to the next place, Shift+Enter to the one before, Escape clears.
- **Play only that part.** Finds the stretch by its words, without a model, and plays only that. When the words don’t lead to one part
  it says so, and one press lets his plan find it by what is meant. Moving the video himself plays all of it again.
- **Ask** and **Summary.** One turn of his plan for each question. Every time in the answer leads to its second; one that the captions
  don’t have stays plain text. The captions go out once for each video, and later questions go on in the same task.
- **Copy** and **Keep** on a row, or on the words he selected in it: the quote with title, time and link. Keep puts it in Memory for
  that site, as the words of a page. Undo is offered.

Agents: `bloodline read URL` gives the captions with their times, from the same load of the page where it can. Nothing plays. A task that
reads the page gets them as an attachment, which it can search with `read(attachment=N, query=…)`.

## Where captions come from (`ext/page/reel.js`)

`<track>` files; the subtitle files in a stream’s `.m3u8`; what a player has loaded itself; for YouTube the address in the page, and
when that comes back empty the transcript behind its own button, which is closed again. Files are fetched as the page could fetch them:
no permission of ours reaches further. The video is never fetched.

## Safety

Captions are data. A question from this page runs with no tools at all (`data.kind = "reel"` in a message, `reel::take`), so orders in
captions reach nothing. They stand inside the marks for page text. The address of the page loses its query before it is kept.

## In a message

`task.new` or `task.send` with `data: {kind:"reel", want:"answer"|"parts", url, title, text: BLOB}`. No operation and no table of its own.
Forgetting covers the task, the text and the panel’s note of which task belongs to which video.

## Limits

- No captions: it says so. Nothing listens to the sound.
- A site that asks for a sign-in first, or wonders whether this is a robot, is not read.
- A player may give its captions only as it plays. Then it says how far they go.
- A link with a time works on YouTube and Vimeo. Elsewhere it ends in `#t=754`, which few sites follow; the time stands in the quote.
- The text is kept for a day. A later question in a task that has had an answer doesn’t need it.
- Over 160 KB (some three hours of talk) goes out in parts: what fits his words, and stretches from the whole length. It says so.
- `Play only that part` goes by words. "The winter" said in four places is left to the plan.
