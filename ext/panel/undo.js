import { call, onChange } from '../link.js'
import { page } from './commands.js'
import { h, line } from './dom.js'
import { tip } from './composer.js'

const state = {
  none: 'The site says there is no undo.',
  review: 'Checking the undo request. Look in Questions.',
  declined: 'No undo request was sent.',
  expired: 'Undo is no longer available here. Check the site.',
  refused: 'The site refused the undo request. Check there.',
  reported: 'The page now reports a reversal. Check on the site.',
  uncertain: 'Undo is unconfirmed. Check the site before trying again.',
}
const offered = r => r.state === 'sent' && ['undo', 'delete'].includes(r.undo)
let latest, reviewing
// A short-lived offer shouldn't take a trip through the list of receipts.
export function justSent(r) {
  latest = r.id
  if (offered(r)) {
    latest = null
    tip(r.undo === 'delete' ? 'The site offers deletion.' : 'The site offers undo.', 'Review undo', () => review(r))
  }
}
onChange(({ scope, kind, now: r }) => {
  if (scope !== 'asks' || kind !== 'receipt' || !r || document.body.dataset.view !== 'deck') return
  if (latest === r.id && offered(r)) justSent(r)
  if (reviewing === r.id && r.undo !== 'review' && state[r.undo]) {
    reviewing = null
    tip(state[r.undo])
  }
})
async function review(r, button) {
  if (button) button.disabled = true
  try {
    const { id } = await call('receipt.undo', { id: r.id })
    reviewing = r.id
    page.deck(id)
  } catch (e) {
    if (button) button.disabled = false
    tip(line(e.message))
  }
}
export function undo(r) {
  if (r.state !== 'sent' || r.source === 'forgotten' || r.source?.startsWith('undo:')) return null
  if (!offered(r)) return state[r.undo] ? h('p', { className: 'dim' }, state[r.undo]) : null
  return h('p', {}, h('button', { className: 'btn', type: 'button', onclick: e => review(r, e.currentTarget) }, 'Undo'),
    r.undo === 'delete' ? ' Review deleting the new item first.' : ' Review what the site will send first.')
}
