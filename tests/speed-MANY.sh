#!/bin/bash
# Optional Linux harness for speed-MANY.py. Requires sudo to create and remove
# one disposable cgroup. The test itself and all browsers run as you.
set -eu
group=/sys/fs/cgroup/bloodline-bench-$$
sudo mkdir "$group"
trap 'sudo rmdir "$group"' EXIT
echo 4294967296 | sudo tee "$group/memory.max" >/dev/null
(
    pid=$BASHPID
    echo "$pid" | sudo tee "$group/cgroup.procs" >/dev/null
    export MANY_GROUP=$group
    exec tests/apart.sh python3 tests/speed-MANY.py "$@"
)
cat "$group/memory.events"
