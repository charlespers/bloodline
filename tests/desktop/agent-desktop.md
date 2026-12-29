# A private app desktop (NAT-21)

**Not shipped.** The Omarchy v4.6.3 tree has no `omarchy-agent-computer`.
`bin/omarchy-agent` runs a coding tool. `bin/omarchy-agent-look-app` can
photograph an app made with its template offscreen. With other programs it
opens a floating window on the current desktop. Do not use it as an
invisible desktop or send keys to that display.

## What to build first

* Start with one disposable text editor, not arbitrary commands. The user
  chooses a task, an app and a copy of one document. Show what will be
  shared. Use a separate, unprivileged user or a small offline VM as in
  this test directory. A compositor and a throwaway HOME alone do not
  isolate anything running as the same user. Do not inherit host sockets,
  account files, clipboard, accessibility bus or browser profiles.
* The lifecycle in Omarchy's `test/headless` is a useful reference:
  start Hyprland, create a headless output, remove the parent-backed
  output, wait for the private socket and verify the monitor list. Its
  fallback to the current session is for tests only. If a separate
  display cannot be verified, stop. Here a QEMU virtio GPU worked where
  Sway with no DRM device did not.
* Give a task-scoped helper access to only that guest's accessibility
  tree. Address controls by a short-lived id and recheck window and
  control before each action. Treat app text as untrusted. Keep files
  and network isolated. To bring back an edit, show a diff and require
  a fresh user decision. Never emulate approval by typing into a prompt.
* In the task, Watch shows the private display. Take over first cancels
  pending input and revokes the helper's lease; only then forward the
  user's keys while that view has focus. Pause, lock, crash and Stop all
  revoke the lease. Destroy the guest and its scratch files on close.

## Release test

Type different sentences at once into two editors, one in the guest and
one on the main desktop. Verify the full texts and focus, including while
opening Watch, taking over, locking and killing the helper. Repeat with
the guest socket missing. Nothing should reach the main display.
