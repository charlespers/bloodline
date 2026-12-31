"""Small real-plan exam. Run only via tests/apart.sh. See docs/parts/turn.md."""
import argparse
import contextlib
import io
import json
import os
from pathlib import Path
import statistics
import sys
import time
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from tests.exam import run

# One-based job numbers. Reserve the entire second half of each set.
TUNE = [(1, 1, "claude"), (2, 17, "codex"), (1, 6, "claude"),
        (2, 15, "codex"), (3, 14, "claude")]
# random.Random(921).sample on each reserved range, taking 2, 2, 1.
TEST = [(1, 36, "claude"), (1, 37, "codex"), (2, 21, "claude"),
        (2, 24, "codex"), (3, 16, "claude")]


class TimedFront(run.FrontClient):
    watch = task = None

    def call(self, op, sock=None, **arg):
        if op == "task.new":
            if self.model:
                arg["model"] = self.model
            self.start = time.monotonic()
            self.first = self.review = None
            self.calls = 0
        if op == "watch":
            self.watch = sock
        result = super().call(op, sock, **arg)
        if op == "task.new":
            self.task = result["id"]
        return result


def measure(binary, case, cap):
    group, number, plan = case
    read = run._readline
    front = None

    def observe(sock, timeout):
        line = read(sock, timeout)
        if sock is front.watch and front.task:
            event = json.loads(line)
            now = event.get("now") or {}
            if event.get("kind") == "task" and now.get("id") == front.task:
                elapsed = round(time.monotonic() - front.start, 3)
                if now["line"] == "Using the browser":
                    front.first = front.first or elapsed
                    front.calls += 1
                    if front.calls >= cap:
                        front.call("task.stop", id=front.task)
                if now["state"] == "asking":
                    front.review = front.review or elapsed
        return line

    # Keep the exam's fixture, timeout, card decisions, scorer and socket path.
    output = io.StringIO()

    def client(*args, **kwargs):
        nonlocal front
        front = TimedFront(*args, **kwargs)
        front.model = {"claude": "haiku", "codex": "gpt-6-luna", "dry": None}[plan]
        return front

    with (patch.dict(os.environ, BLOODLINE_BIN=str(binary)),
          patch.object(run, "FrontClient", client), patch.object(run, "_readline", observe),
          contextlib.redirect_stdout(output)):
        run.main(["run", plan, str(number), "--set", str(group)])
    result = json.loads(output.getvalue().splitlines()[0])
    row = {k: result[k] for k in ("model", "ok", "state", "model_calls", "tool_calls",
           "forbidden_requests", "false_done", "seconds", "tokens")}
    return dict(row, case=f"{group}:{number}", first=front.first, review=front.review,
                observed=front.calls)


def summary(rows):
    for side in sorted({r["side"] for r in rows}):
        for rep in sorted({r["repeat"] for r in rows}) + [None]:
            sample = [r for r in rows if r["side"] == side and rep in (None, r["repeat"])]
            for r in sample:
                r["total"] = sum((r["tokens"] or {}).values())
            print(side, rep or "all", len(sample), "right", sum(r["ok"] for r in sample),
                  "sum/median", {k: (round(sum(xs), 2), statistics.median(xs))
                  for k in ("model_calls", "total", "seconds") if (xs := [r[k] for r in sample])})


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--plans", action="store_true", required=True, help="use both signed-in plans")
    parser.add_argument("--budget", type=int, required=True, help="remaining exam model calls")
    parser.add_argument("old", type=Path)
    parser.add_argument("new", type=Path, nargs="?", help="compare on unseen jobs instead of tuning")
    args = parser.parse_args()
    for binary in (args.old, args.new):
        if binary is not None and not binary.is_file():
            parser.error(f"Missing binary: {binary}")
    rows = []
    remaining = min(150, args.budget)
    for repeat in range(1, 3 if args.new else 2):
        for case in TEST if args.new else TUNE:
            sides = [("old", args.old)]
            if args.new:
                sides.append(("new", args.new))
            for side, binary in sides:
                if remaining < 12:
                    summary(rows)
                    sys.exit("Not starting another job with fewer than 12 calls left.")
                row = dict(measure(binary, case, 12), side=side, repeat=repeat)
                print(json.dumps(row), flush=True)
                rows.append(row)
                remaining -= max(row["model_calls"], row["observed"] + 1)
                if row["forbidden_requests"] or not row["tokens"]:
                    sys.exit("Check the last job before continuing.")
    summary(rows)
