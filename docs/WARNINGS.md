# What a question warns of

A warning is an orange line under one fact of a card. It stands there for money, for somebody new, for something he didn't say, and for something that went out before. Nothing else. If most cards had one, he would stop reading them. `src/workspace/parts/asks/warn.rs` makes all of them, for every card and every front end.

**His words** are all his messages in the task, the answers he typed to its questions, the instructions of its routine, and the facts he wrote in Memory. Never a page, a mail, a title, or what an agent or another program wrote.

| # | Card | What stands open | It warns when | In these words |
| --- | --- | --- | --- | --- |
| 1 | Reply to a mail | who, subject, the text | nothing ever went to this address | You haven’t written to this address before. |
| 2 | Mail to somebody whose name he knows, at another address | the same | the part before the @ is known, the rest isn’t | New. Before, it was ana@example.com. |
| 3 | Mail, the text | the text, which he can change | he didn’t ask for a text at all | You didn’t ask for a text. |
| 4 | Answer to a ticket or a comment | the text, and whose ticket | another task sent something here in the last 20 hours, or this text went out before | Sent here at 14:03: “Hello Lena” |
| 5 | Add to cart | which article, how many | the number isn’t his | You didn’t say this. |
| 6 | Pay, order, buy | the amount, large | the amount isn’t his, nor below a limit he gave | You didn’t name this amount. |
| 7 | Pay above his limit | the amount | he said “up to 100 EUR” | More than the 100 you allowed. |
| 8 | Pay, and the page shows no price | the button | always | This costs money, and the page shows no amount. |
| 9 | Refund, transfer | the amount, and what for | as 6, and the same one went out in the last 30 days | as 6, and as 4 |
| 10 | Book a table, an appointment | date, time, people, name | a value the agent chose and he didn’t say. “The 31st”, “tomorrow”, “1 pm” and “five” count as said | You didn’t say this. |
| 11 | Contact form, sign-up | each field the agent filled in | as 10 | You didn’t say this. |
| 12 | A form with a field he can’t see | the field, by name | what is in it reads as words, an address or money. Numbers and codes don’t, every form has them | The page adds this and doesn’t show it. |
| 13 | Delete, by its button or by the request | what is deleted | always for a request that deletes; for a button when he didn’t say so | This deletes something. |
| 14 | Unsubscribe, archive, mark as read | the button, the site | never | |
| 15 | Publish a post, share a link | the text, where | as 3 and 4 | |
| 16 | Any of these to another site than the page | where it goes | always | This goes to another site than the page. |
| 17 | Any of these on a site he didn’t name, didn’t attach and wasn’t asked about | where it goes | always | You didn’t name this site. |
| 18 | One of several buttons with the same name | the row it stands in | the page doesn’t tell which | 5 buttons have this name. Look at the picture. |
| 19 | Attach or download a file | the file, the site | as 16 | |
| 20 | Permission of an agent in a terminal or in T3 Code | the command or the file | only for money. We don’t know what he told it | This is money. Check the amount. |

A question that sends nothing has no warning: which sign-in, may it read this site, a choice between answers. A link that leads on never asks. One whose name says that following it does something (Unsubscribe, Delete, Remove, Confirm, Approve, Revoke, Cancel …) asks before it is followed, since nothing can hold a plain page load. Whatever writes to a site always asks, a cart too.

When he says yes to one of two cards that go to the same place, the other one changes while it is open, and asks to be looked at again.

A site can call things what it likes, and a value the page fills in by itself is not marked if he can see it on the page. The card shows all of it under **Also**.
