# Browser turns

In the panel, press **Ctrl+K**, paste the job number and press Enter.
The job can say **Queued for a browser turn** before its first page.
The view refreshes while you watch. **Agents at work** shows open pages, not every queued job.
On the command line, use `bloodline job list --all`, then `bloodline job wait ID`
or `bloodline job cancel ID`. Cancelling a queued job stops it before it opens a page.

The daemon gives the oldest eligible run the next place. Waiting doesn't
use up the run's time limit. Background runs still have their own first
queue (`maxJobs`). Both kinds share a second limit: two runs per processor
(between four and sixteen), at most one per 256 MiB of `memoryMb`, at least
one before system pressure. With three or more places one thread can't
take the last one. A slow page holds its place, not the queue lock.
If all places are busy or waiting for answers, others wait too.
`read` still has its own queue. These aren't limits on model processes.

On Linux, low available memory, sustained memory stalls and cgroup memory
and process limits can cut the number further, even to zero. A queued
job checks again automatically. If there is still no room after three
minutes at the head, it fails and says why. Idle pages can sleep after
`spareSeconds` under pressure. Save form drafts first. Waking a page loads
its address again, not its form inputs or session storage.

Run workers and headless browsers yield CPU time. When the user service
gets a delegated cgroup, headless browsers also get their own group.
It starts reclaiming at three eighths of RAM, with a hard limit of half.
A runaway page can still lose its renderer or the shared browser. Without
delegation there is no hard group limit. Admission estimates are not a
guarantee: running pages can grow or open more tabs.

As before, one browser per engine shares its process and DevTools pipe.
Chrome shares network and graphics services, not the thread's context,
tabs, cookies or storage. We skip the invisible address bar popup and
built-in extension workers in headless Chrome only. No renderer merging.
Tabs within a thread share its context. Choosing the same saved sign-in
still shares that sign-in.

Front: `look.list` marks waiting threads with `queued:true`. A new one has
no tab details yet. `look.job` can return state `queued`.
