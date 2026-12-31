# Starting a browser and waking a thread

There is no switch. Start a task from the panel, or run `bloodline run '1'`.
For Chrome use `bloodline session --engine chrome`. Add `--login NAME` for a
saved sign-in. In a terminal, use the same `--thread NAME` on each command.

- First start and updates install all pending migrations in one transaction
  after the usual backup check. A competing start leaves approval pictures alone.
- Headless Chrome skips built-in extensions that start background pages.
  No browser or extra context waits for the first call.
- `bloodline session stop` saves this thread and closes its pages. The next
  run reopens the requested tab. As before, unsent input is lost.
  Local storage is restored up to 32 entries at a time. The browser has to
  answer for all of them before the next site or the first step. Other sites
  may be needed on a redirect, so their storage still comes back too.
  If that fails, check the sign-in before trying again. To discard the
  thread and its saved state, use `bloodline session --close`.
- On Linux an atomic replacement of the executable wakes the old daemon.
  It saves and leaves when work permits. The next connection starts the new
  one. If file watching fails, the regular housekeeping check still runs.

No new operations. To compare two release builds on local fixtures:

    tests/apart.sh python3 tests/speed-start.py 11 OLD NEW
    tests/apart.sh python3 tests/speed-start.py --swap 9 OLD NEW

Use two binary paths. The columns are medians in milliseconds unless marked.
The first command uses temporary homes, real browsers and mock sign-ins.
The never-ending page requests DOM readiness and checks the final script.
The second replaces a copy of each executable over itself and waits for a
saved draft through the front socket. This measures a same-version install,
not package installation, desktop service startup or a schema change.
