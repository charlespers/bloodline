# The tape: what did it do?

A task that works on web pages in its own browser leaves a line for each step: what it opened, typed, pressed, asked, and what went out with whose yes. Beside it the page before and after, small.

## Where he finds it

Open a task. Below the answer stands **What it did: 23 steps, 1 went wrong**. Or press Alt+S, or choose "What it did, step by step" behind ⋯.

| Key | |
| --- | --- |
| ↑ ↓, PageUp, PageDown, Home, End | from step to step |
| Shift+↑ Shift+↓ | to the next step that stands out |
| ← → | the page before, the page after |
| Escape | back to the task |

It opens at the last step that went wrong, or at the last step. Red went wrong. Dark was done before in the same turn, or took ten seconds or more without him. Blue sent something. The line above the steps shows all of them at once.

* **Do it again from here** sends the task a message. He can add what should be different. What is sent is asked again.
* **Never do this step again** keeps a rule in his words for the project, or for tasks without a project. The rule is a fact in Memory. Every later task is told it, and this step (same site, same control or address) is refused before it is done. **Allow it again** stands below the steps.
* **Save as a file** shows one HTML page first. A click takes a line or a picture out. The file loads nothing and runs nothing.
* **Forget** takes the steps and pictures of this task away. So does "forget" in History for a site, a word or a time. Where a word is found, every picture of that task goes, because nobody can search a picture.

## What is kept

* Steps and pictures stay for 14 days. Pictures are 640 dots wide, at most 4 MB an hour for a task, in `tape/` of the state folder. They are not in backups. The steps are.
* Before a picture is made, these are covered on the page: fields for passwords, codes and cards, fields whose name says that they hold a secret, text that looks like a key, a card number or an IBAN, every embedded frame, and parts that can't be looked into.
* Values in such fields are not written down. An address loses its query if there is a secret in it.
* In the file, saved accounts, e-mail addresses, phone numbers, and what was typed into fields about a person are left out, also in the pictures. Pictures of pages behind a sign-in are out until he puts them in.

## Limits

* Only pages in the browser of a task or routine. Commands in a terminal, other agents and his own Chrome are not on it.
* A name that a page shows, and that was not typed before and is not a saved account, can be in a picture. So he looks at the file first.
* Secrets that are part of an image or a canvas are not found.
* Steps in one batch that only fill in share one picture before and one after.
* A rule holds for a control by its name. Where a site gives the same thing another name, only his words, which the agent is told, are left.
* While a request for a new page is held for his yes, Chrome lets nobody look at the page. So the picture is made just before the press.
* Pictures are made while the model thinks. The agent waits only when it goes on before the last one is made, half a second at most. Measured as a whole a call that fills in and presses takes up to 40 ms longer.

Operations: `tape.get`, `tape.pictures`, `tape.again`, `tape.never`, `tape.forget`. Code: `src/workspace/parts/tape.rs`, `ext/panel/tape*.js`. Tests: `tests/tape.rs`, `tests/tape.mjs`.
