# Two accounts on one site

In **Set up → Sign-ins**, choose **Use browser accounts**.
Choose the profile, then a site. Enter the address under **Read the name once from**.
Use a page that shows which account is active, such as your account settings.
Choose **Let agents use 1 account**. Repeat for the other profile.
Changing profile clears the site selection. A second profile never renews the first.

This opens the page in a separate, read-only browser. A GET can still change
things, including expiring a cookie. Nothing clicks or fills a field. No model
reads the page to find a name. We accept an explicit signed-in line or a
current-account label, not a random address on the page. A site can lie.
If the name isn't clear, or you brought several sites at once, expand **Read name**.
Give the account page and, if needed, a name or address on its own line there.
Only text actually found there counts. No query or fragment. No other origin
on that read. A site that needs other origins, local storage or a menu click
may not work. Use **Sign in** instead and check the label yourself.

Give a personal task the page address. When the page asks for sign-in,
pick the account in **Questions**. Check **Remember for**: your project,
or just this task if it has no project. This allows reads on that origin
when you name the page. It doesn't approve sending. An unlabeled account,
a routine, a conflicting request or a page the user didn't name needs a new
decision. If several imports match, check their names first. A read-only task doesn't sign in. The send card shows the saved
account, not proof of who the site currently thinks you are.

In **Sign-ins**, open the last task by its title. **Ask again next time**
clears remembered choices for this account, not work already under way.
**Forget**, then confirm the sign-in name, to remove it locally and stop
its browsers. It stays signed in in your Chrome. Bringing it again requires
a new choice, even from the same profile.

Front operations: history.chrome lists profile paths. Pass profile to
login.chrome and login.bring. login.identify takes name, url and optionally
account. login.list includes lastTask and remembered when unlocked.
login.reset takes name. login.forget also needs confirm. Watch logins.
The CLI import alone doesn't visit any sites.
