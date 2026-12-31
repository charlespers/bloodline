# Move to Bloodline

Run `bloodline browser` or choose Set up → Bloodline browser → Open it.
Pick the browser and profile. Check the counts and choose Bring it over,
or Start empty. Open Bloodline browser from the result.
Find **Move to Bloodline** in the panel menu to come back.

Firefox and Zen bring web bookmarks only, without folders. Use History and forgetting for visits.
Use Set up → Sign-ins for agent accounts.

The first page uses its own folder. The browser starts only after the
copy is in place. The source can stay open. Counts reflect what the
browser has saved to disk. A site with cookies can still ask you to sign in.
Encrypted passwords and cookies need the matching native browser and the same desktop keyring.
The count is records, not a check that a site will accept them.
Set up its panel first. With another browser, passwords and cookies stay behind.

`desk.move` lists profiles and the last result. Give action preview or bring
with a listed profile path, or skip for an empty browser. Progress is
`live.moving` on desk. `desk.browser` opens it.

**Review tabs in Bloodline browser** lists the saved web addresses.
Only **Open tabs and groups** loads them, in the background in one window.
Forget this list discards it. No private tabs, form state or back lists.
Needs a readable Chrome 159 session on disk. Recent changes can be missing.
Check the addresses. They can contain private text. A page may send on load.
`desk.move` actions tabs and forgetTabs read and clear that list.

Web storage covers localStorage and ordinary per-origin IndexedDB, not
partitioned storage, service workers or sessionStorage. A live database
can change during the copy. Chrome may not accept it. Includes local
addresses and search engines, not the default engine choice or sync.
Site exceptions include blocks and ordinary cookie, image, sound and
script settings. Device and notification grants need fresh permission.

Extensions appear below the result, pinned first, with their local icons
when available. Choose **Open store** on each one you want. Check its
publisher and permissions before adding it. Nothing installs by itself.
`desk.move` action extensions returns the inventory, not the software.

**Bring in again** updates newer, unexpired HTTP-only cookies in place.
It compares the full Chrome cookie key and last update time. An absent
cookie must also be newer than the previous move. This is an estimate:
a cookie need not be a login, and sign-outs have no timestamp.
**Undo last update** restores only cookies unchanged since that update.
When Bloodline browser is open, quit and launch it again to apply either
choice. Cancel while it waits. The old browser can stay open.

**Undo the whole move → Set aside and start over** removes the entire
profile from use. It keeps a private copy, including all later work, in
the folder shown. This does not sign you out at the sites or wipe the
disk. To recover it, quit the browser and rename it back to browser
while there is no browser folder.

`desk.move` list also returns changes (pending, last result, refresh and
undo availability). Actions again, undoAgain, undo and cancel update it.
`bloodline browser --import --yes` after a move updates sign-in cookies
only. A stale browser lock may need one more clean quit and launch.
