// One switch that keeps every page he has attached from the workspace. It works here first, so it needs no daemon. What reads a page
// does it inside `reading`, and sends what it got with `pages`, the number that gives: call(op, arg) becomes { id, op, arg, pages }.
// The daemon refuses a number that is no longer the newest.
const current = async () => (await chrome.storage.local.get("pages")).pages ?? { off: false, number: 0 };
const stored = () => navigator.locks.request('store', { mode: 'shared' }, current);
const newer = (a, b) => a.number > b.number || (a.number === b.number && a.off && !b.off);
export const WORDS = "You disconnected your pages, so nothing was taken from this one.";

/** For what is sent in several parts: goes with each as `pages`. */
export async function number() {
  const now = await stored();
  if (now.off) throw new Error(WORDS);
  return now.number;
}
/** Runs `read`, and gives { got, pages } only if the switch wasn't touched meanwhile. */
export async function reading(read) {
  const before = await stored();
  if (before.off) throw new Error(WORDS);
  const got = await read();
  const after = await stored();
  if (after.off || after.number !== before.number) throw new Error(WORDS);
  return { got, pages: after.number };
}
/** Turns them off or on. `call(op, arg)` tells the daemon, and may fail: `follow` tells it later. */
export async function turn(off, call) {
  const pages = await navigator.locks.request('store', async () => {
    const pages = { off, number: (await current()).number + 1 };
    await chrome.storage.local.set({ pages });
    return pages;
  });
  await call?.("desk.pages", pages).catch(() => {});
}
/** With the "pages" of every `desk.state`: he may have used the switch elsewhere, or here while nobody listened. */
export async function follow(theirs, call) {
  const ours = await navigator.locks.request('store', async () => {
    const ours = await current();
    if (newer(theirs, ours)) await chrome.storage.local.set({ pages: theirs });
    return ours;
  });
  if (newer(ours, theirs)) await call("desk.pages", ours);
}
/** For a page that shows the switch. */
export const isOff = async () => (await stored()).off;
