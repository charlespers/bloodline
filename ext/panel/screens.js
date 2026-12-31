// The pages for what goes on beside tasks and questions. Each is loaded the first time he opens it, so the panel starts as fast as before.
import { h, line } from './dom.js'

/** `rest`: not needed every day, so it stands under "Everything else". A screen's file exports `open(root, id, screen)` and returns { title?, draw?, key?, back?, end? }. It draws into `root` and listens for its own scopes. */
const FILES = {
  wall: { title: 'Agents at work', also: 'watch live pictures browsers sessions asleep sleeping tabs take over where', load: () => import('./wall.js') },
  eye: { title: 'Watched pages', also: 'tell me when price stock sold out changes eye', load: () => import('./eye.js') },
  qa: { rest: true, title: 'Check app', also: 'try test localhost errors keyboard layout', load: () => import('./qa.js') },
  routines: { title: 'Routines', also: 'schedule timer watch every day budget limits cost tokens', load: () => import('./routines.js') },
  sheet: { title: 'Tables', also: 'new table spreadsheet compare research best list csv fill rows columns', load: () => import('./sheet.js') },
  memory: { title: 'Memory', also: 'remember facts notes search', load: () => import('./memory.js') },
  margin: { title: 'Marks', also: 'highlights notes quotes annotations reading view reader obsidian markdown', load: () => import('./margin.js') },
  project: { rest: true, title: 'Projects', also: 'folder archived agents.md claude.md', load: () => import('./project.js') },
  show: { rest: true, title: 'Record a job', also: 'show steps repeat again macro automation form recorded jobs', load: () => import('./show.js') },
  skills: { rest: true, title: 'Skills', also: 'instructions recipes', load: () => import('./skills.js') },
  tide: { rest: true, title: 'Tabs put away', also: 'shelf close old tabs restore duplicates sleep', load: () => import('./tide.js') },
  history: { rest: true, title: 'History and forgetting', also: 'forget delete chrome import record pause pin changed', load: () => import('./history.js') },
  safety: { rest: true, title: 'What agents may do', also: 'permissions receipts sent sites blocked grants apps refusals', load: () => import('./safety.js') },
  leaving: { rest: true, title: 'What leaves this computer', also: 'preview send check privacy goes along attachments room exactly', load: () => import('./leaving.js') },
  setup: { rest: true, title: 'Set up', also: 'doctor sign-ins accounts passwords login phone pair tailscale t3 code connect plans profiles keys keyring lock mend repair settings', load: () => import('./setup.js') },
  move: { rest: true, title: "Move to Bloodline", also: "browser import chrome profile bookmarks passwords sign-ins extensions", load: () => import("./move.js") },
  far: { rest: true, title: "Run it there", also: "machines ssh boat remote hand off", load: () => import("./far.js") },
  lend: { rest: true, title: 'Lend this tab', also: 'one step live form queue receipt check', load: () => import('./lend.js') },
  site: { title: 'This site', also: 'change hide sidebar wider text css style look restyle userscript clutter ads trackers cookie banner consent newsletter popup reject block as it was broken page quiet', load: () => import('./bend.js') },
  branches: { rest: true, title: 'Compare branches', also: 'worktrees localhost servers pages', load: () => import('./branches.js') },
  limits: { load: () => import('./limits.js') }, // opened from Routines
  where: { load: () => import('./where.js') }, // a job, found by its number
  reel: { rest: true, title: 'What is said in this video', also: 'transcript captions subtitles youtube vimeo talk course summary moments quote', load: () => import('./reel.js') },
  tape: { load: () => import('./tape.js') }, // opened from its task
  agent: { load: () => import('./agent.js') }, // opened from its row or its question
}
export const names = Object.entries(FILES).filter(([, f]) => f.title).map(([name, f]) => ({ name, title: f.title, also: f.also, rest: f.rest }))

let now = null
export const screen = () => now
/** Shows a screen. What he left before it was loaded is not drawn any more. */
export async function enter(name, id, root) {
  leave()
  const file = FILES[name]
  const me = (now = { root, name, id, title: file ? file.title || '' : 'Not here' })
  root.replaceChildren()
  try {
    if (!file) throw new Error('This page isn’t in this version.')
    const { open } = await file.load()
    if (now !== me) return
    Object.assign(me, open(root, id, me))
  } catch (e) {
    if (now === me) root.replaceChildren(h('p', { className: 'nothing' }, line(e.message)))
  }
}
export function leave() {
  const had = now
  now = null
  had?.end?.()
  // A task is drawn into the same place, and takes away only what is its own.
  had?.root.replaceChildren()
}
