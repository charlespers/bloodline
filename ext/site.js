// What holds for a site: { site: { what, at } }, with '' for all of them. "what" is hide, no (hide, and press the button that says no;
// only for all sites), ads (nothing is hidden or left out, because the site won't go on without its ads) or off: the page exactly as
// the site made it, also without his own changes to it. What was said last holds. The daemon has the list, and agents go by it too.
// Used by the worker and the panel, so nothing in here may start anything.

// What he or an agent builds: a banner there is the work, not in its way. The daemon has the same list.
export const LOCAL = ['localhost', '127.0.0.1', '[::1]', '0.0.0.0', 'local', 'test', 'internal']
export const site = url => /^https?:/.test(url || '') ? new URL(url).hostname.replace(/^www\./, '') : ''
export const kept = async () => (await chrome.storage.local.get('calm')).calm || {}
const names = s => s.split('.').map((_, i, a) => a.slice(i).join('.'))
/** The entry for the name itself or the nearest one above it counts. */
export const entry = (all, s) => names(s).find(n => n && all[n]?.what)
export const local = s => names(s).some(n => LOCAL.includes(n))
export const what = (all, s) => all[entry(all, s)]?.what || (local(s) ? 'ads' : all['']?.what === 'off' ? 'ads' : all['']?.what || 'hide')
export const loud = w => w === 'off' || w === 'ads'
/** Whether he wants pages of this host (with or without a port) as the site made them. */
export const asMade = (all, host) => all[entry(all, host.replace(/:\d+$/, '').replace(/^www\./, ''))]?.what === 'off'
