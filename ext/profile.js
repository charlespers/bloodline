// The panel is in every profile of Chrome. `hello` says which one this is, and is the first message of every connection: until then,
// and in a profile he hasn't allowed, the daemon answers "unpaired", with words that say what to do.
// Not while everything is written anew after he had something forgotten: see erase.js.
export const hello = () => navigator.locks.request("store", { mode: "shared" }, async () => {
  let { profile } = await chrome.storage.local.get("profile");
  if (!profile) await chrome.storage.local.set({ profile: (profile = crypto.randomUUID()) });
  // Two pages that both make one: the one that was kept counts.
  ({ profile } = await chrome.storage.local.get("profile"));
  return { op: "hello", arg: { profile } };
});
