// The line on the first page that says a change of his no longer fits its site. From this Chrome's own copy, so it asks nobody.
import { page } from './commands.js'
import { line } from './dom.js'
import { touch } from './state.js'

let all = []
const take = is => ((all = is || []), touch())
chrome.storage.local.get('bend-broken').then(got => take(got['bend-broken']))
chrome.storage.local.onChanged.addListener(c => c['bend-broken'] && take(c['bend-broken'].newValue))
export const stopped = () => all.length && { title: all.length > 1 ? `${all.length} no longer fit their sites` : `No longer fits ${all[0].site}: ${line(all[0].name)}`, right: 'Mend', run: () => page.screen('site') }
