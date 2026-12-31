// Which entries of chrome.storage.local are copies of his words, and taking them off the disk.
export const OURS = /^(kept$|talk:|draft:|out:|home:|mark:|place:|reel:|bend[:-])/
/** What is only removed can still be read in Chrome's files. So all is cleared, which deletes them, and what `keep(name, copy)` wants
 *  is written anew, with everything that is no copy. */
export const erase = keep => navigator.locks.request('store', async () => {
  const all = await chrome.storage.local.get()
  const rest = Object.fromEntries(Object.entries(all).filter(([k, v]) => !k.startsWith('bl_snap:') && (!OURS.test(k) || keep(k, v.is))))
  // One right behind the other: which profile this is must not be missing for longer than it takes.
  await Promise.all([chrome.storage.local.clear(), chrome.storage.local.set(rest)])
})

// A write between the snapshot and clear would be lost or replaced.
export const store = f => navigator.locks.request('store', { mode: 'shared' }, f)
