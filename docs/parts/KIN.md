# Choose a browser

Run `bloodline setup --plan`. The first time it looks for Omarchy’s default
browser, then the desktop default. Without either it looks for a native package.
To choose, run `bloodline setup --browser brave,edge --plan`, then repeat
without `--plan`. Names: chrome, chromium, brave, edge, vivaldi, opera,
helium, ungoogled-chromium. The first is used by `bloodline open`.
Setup remembers that list. Adding a browser does not uninstall earlier ones.
Use `bloodline setup --remove` to remove them all.

One signed panel, a system policy for each browser and a link in your own
browser folder. Chromium and ungoogled-chromium can share the same folder;
Helium can share their policy. A policy applies to all profiles on the
computer. Only the first profile sees your tasks until you allow another
in Set up or with `bloodline profiles allow`. Try Alt+B or `bloodline open`.

Use native packages. [Flatpak](https://docs.flatpak.org/en/latest/sandbox-permissions.html)
and Snap can hide the system policy, the package or the program that
connects the panel. Setup doesn't change sandbox permissions.

## Import

In Set up → Sign-ins choose **Use browser accounts**. Choose a browser profile, check sites and press
**Let agents use…**. The counts are likely sign-ins: visited sites with
secure HTTP-only cookies, excluding blocked sites and AI plans. They
are not live checks. Different profiles get separate saved accounts.

`bloodline login --from brave --profile Work` lists those sites.
Add site names to import them. The old `--from-chrome` means `--from chrome`. Use a profile name, folder name or full path from
`bloodline ws history.chrome`. With several matches, name the profile.
The panel passes the chosen path to `login.chrome` and `login.bring`.

For the separate browser use Set up → Bloodline browser → **Move to Bloodline**.
Or preview with `bloodline browser --import --from edge --profile Default`.
Repeat with `--yes` to move. See [Moving in](MOVE.md) for limits and undo.

## Programs

Run `bloodline doctor`. The `chrome` line gives the program for agents.
An explicit `chrome` path in config.json wins, then your setup choice,
then an installed native browser, preferring the desktop default.
The `browser program` line shows what opens the separate profile. It
keeps the original program even when you change the default.
Opera looks for the native host in Chrome’s folder, not its own.
