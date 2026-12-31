# The panel at the side of the screen

The panel is a column beside his windows, never over them. One key shows it and puts it away. `bloodline setup` finds the desktop, takes a key that is free, asks the desktop whether it took it, and `--remove` puts everything back as it was.

| Desktop | How it gets its place | Away | Limits |
|---|---|---|---|
| Hyprland, with Omarchy or without | a wider gap at the right of the workspace, `setup/bloodline.lua` | on a workspace nothing shows | On the workspace where he showed it |
| Sway | a strip, as a bar asks for | in Sway's scratchpad | `scratchpad show` can bring it up too. Sway doesn't say when a window is resized, so his windows follow at the next key or when the mouse moves to them |
| niri 26.04 or newer | its setting `struts`, in a file of the session | closed, and opened where he was | A window that fills the screen covers it |
| KDE Plasma 6, Wayland | a strip, and a script that KWin runs only meanwhile | minimized | No key to capture an area |
| GNOME 46 to 51, Wayland | an extension, `setup/gnome` | minimized | He has to sign out and in once. No key to capture an area |
| Others, and X11 on KDE and GNOME | none | | Chrome's own side panel, Alt+B in Chrome |

On all but Hyprland it stays when he goes to another workspace. Pressed on another screen, it comes there.

**Width.** 480 points, less on a small screen (360 at 1280), and never more than 45 %. He changes it as with any window. It is kept for each monitor in `~/.local/state/bloodline/dock`: a line with the width and the monitor's name.

**Windows that float** and reach under the column step aside, and go back when it goes, unless he has moved them (Hyprland, KDE, GNOME).

**`bloodline dock`** is what the key runs. On Sway, niri and KDE the first call stays as long as the panel is shown: it holds the strip and sleeps until something happens. However it ends, the room is his again. `--show` leaves a shown panel where it is, `--wait` waits for a window that is about to open, `--ready` is for the start of niri.

**A file of ours that is broken stops no desktop.** Hyprland loads it inside `pcall`, Sway passes over it, KDE and GNOME ignore it. niri would drop all his settings for one mistake, so nothing of ours lies on the disk for it: his file starts `bloodline dock --ready`, which writes ours into the folder of the session once niri runs. For Sway and niri setup asks the desktop itself to read the settings, and puts his back when it can't.

## In Omarchy's launcher

Super+Space, then `tabs`, `history`, `tasks` or `new task`; or all four under Bloodline. They are five lines in `~/.config/omarchy/extensions/omarchy-menu.jsonc`, and Omarchy's own menu shows the lists.

- **Tabs** and **History** come from the open pages of the panel, 300 at most, and go through the daemon without being kept. A pick goes to the Chrome it came from. With `bloodline pages off` they stay empty and say so. When Chrome is closed the panel opens first.
- **Tasks** come from the daemon. A pick shows the task in the panel.
- **New task** starts as if he had written it in the panel, with the plan he uses there. What he had begun to write or attach there stays and doesn't go along.

Operations: `launcher.ask`, `launcher.here`. Files: `src/setup/desk.rs`, `src/setup/menu.rs`, `src/workspace/parts/desk/dock.rs` and `dock/`, `launcher.rs`, `ext/panel/launcher.js`, `setup/`. Tests: `tests/setup.rs`, and `tests/dock.rs` on a real Sway where there is one.
