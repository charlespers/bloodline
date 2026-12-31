# When the panel is open

Open the panel with Alt+B. Open a task to mark it read, type to save a
draft or use Alt+K to search. There is no new switch or operation.

- Repeating the same draft, clearing an absent draft and marking an
  already read task read don't make events. A fresh request key still
  needs a durable reply. Reading a task no longer reindexes the chat.
- The daemon shares each watch line among interested connections. The
  2,000-line cut-off still applies to each of them.
- One read-only SQLite connection lets a panel search rank and fetch
  a single snapshot while saves continue. Searches still queue behind
  one another. A very common word can take much longer than 10 ms.
  Forget and log truncation wait for the reader. Agent searches keep
  the main connection for scope checks. No change to FULL sync.
- The daily retention check still expires snapshots. Only an explicit
  `history.gc` needs the count of pinned snapshots. Routine recovery
  and checks for a replaced program or missing socket still run.
  The shortest housekeeping interval is one second.

## Measure

From the repository root on Linux with Python 3 and SQLite 3.43+:
build each revision with `cargo build --release`, saving each binary
outside target. Set OLD and NEW to those paths. Use your own isolated
X display for the Chrome run. No signed-in profile or system timer is used.

```
tests/apart.sh python3 tests/speed-idle.py "$OLD" "$NEW"
ALT=1 tests/apart.sh python3 tests/speed-idle.py "$OLD" "$NEW"
PANEL=:7 N=0 IDLE=65 tests/apart.sh python3 tests/speed-idle.py "$OLD" "$NEW"
IDLE_MINUTES=0 N=0 IDLE=2 tests/apart.sh python3 tests/speed-idle.py "$OLD" "$NEW"
```

Each uses nine alternating pairs. A fresh copy of the same synthetic
database starts each run. Startup includes the first front reply with
a warm file cache. Times include the socket, not client JSON parsing.
The writer sends changing drafts as fast as it gets answers. ALT adds
snapshots, changes query and payload sizes and uploads before marking
tasks read: the first real index edit can inherit a deferred merge.
Idle figures are for the daemon alone. Voluntary thread switches are a
proxy for wakes, not hardware wake events. PSS includes mapped pages.
