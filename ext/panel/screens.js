// The pages for what goes on beside tasks and questions. Each is loaded the first time he opens it, so the panel starts as fast as before.
import { h, line } from './dom.js'

/** A screen's file exports `open(root, id, screen)` and returns { title?, draw?, key?, back?, end? }. It draws into `root` and listens for its own scopes. */
const FILES = {
  routines: { title: 'Routines', also: 'schedule timer watch every day budget limits cost tokens', load: () => import('./routines.js') },
  memory: { title: 'Memory', also: 'remember facts notes search', load: () => import('./memory.js') },
  project: { title: 'Projects', also: 'folder archived agents.md claude.md', load: () => import('./project.js') },
  skills: { title: 'Skills', also: 'instructions recipes', load: () => import('./skills.js') },
  history: { title: 'History and forgetting', also: 'forget delete chrome import record pause pin changed', load: () => import('./history.js') },
  safety: { title: 'What agents may do', also: 'permissions receipts sent sites blocked grants apps refusals', load: () => import('./safety.js') },
  leaving: { title: 'What leaves this computer', also: 'preview send check privacy goes along attachments room exactly', load: () => import('./leaving.js') },
  setup: { title: 'Set up', also: 'doctor sign-ins accounts passwords login phone pair tailscale t3 code connect plans profiles keys keyring lock mend repair settings', load: () => import('./setup.js') },
  far: { title: "Run it there", also: "machines ssh boat remote hand off", load: () => import("./far.js") },
  lend: { title: 'Lend this tab', also: 'one step live form queue receipt check', load: () => import('./lend.js') },
  branches: { title: 'Compare branches', also: 'worktrees localhost servers pages', load: () => import('./branches.js') },
  limits: { load: () => import('./limits.js') }, // opened from Routines
  where: { title: 'Where agents work', also: 'browser sessions asleep sleeping tabs sign-in owner', load: () => import('./where.js') },
  agent: { load: () => import('./agent.js') }, // opened from its row or its question
}
export const names = Object.entries(FILES).filter(([, f]) => f.title).map(([name, f]) => ({ name, title: f.title, also: f.also }))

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
