// A long answer while it is written: only its end is read and drawn again, and what is out of sight costs nothing.
import { blocks, draw } from './markdown.js'
import { h } from './dom.js'

const MANY = 25
/** Lets go of a part that isn't the last, once all of it has been drawn: from then on Chrome knows how high it is, and nothing moves. */
export const settle = node => requestAnimationFrame(() => requestAnimationFrame(() => late.some(l => node.contains(l.parent)) ? settle(node) : node.nextSibling && node.classList.add('past')))
const again = node => node?.classList.contains('past') && node.classList.remove('past')
// What stands above these has the whole space between them, so a box around them changes nothing. A heading or a list shares its own.
const apart = b => /^(text|code|table)$/.test(b.kind)

const late = [] // parts of long answers that aren't drawn yet, the last one next
let filling = 0
let filled = () => {}
/** Calls after each part that has come above what was there. */
export const onFilled = f => (filled = f)
/** A part each frame. Chrome holds in place what he sees while there comes more above it. */
function fill() {
  filling = 0
  const next = late.pop()
  if (next?.parent.isConnected) put(next), filled()
  if (late.length) filling = requestAnimationFrame(fill)
}
function put({ parent, box, list }) {
  for (const b of list) b.node = draw(b, 0)
  const nodes = list.map(b => b.node)
  const first = box === parent && parent._grown.first
  first ? first.before(...nodes) : box.append(...nodes)
  if (box !== parent) settle(box)
}

/** The same as `markdown(parent, text)`, for a text that mostly grows at its end. A long one is there from its end, unless he wants it `whole`. */
export function grow(parent, text, whole) {
  if (text.includes('\r')) text = text.replace(/\r\n?/g, '\n')
  const had = (parent._grown ??= { text: '', blocks: [], first: null })
  const all = had.blocks
  const more = text.startsWith(had.text)
  // Something else than more of it: then all of it has to be there to be compared.
  if (!more || whole) for (let i = late.length - 1; i >= 0; i--) if (late[i].parent === parent) put(late.splice(i, 1)[0])
  // Where a block ends is decided at most two lines further on, so more text can only change the last three.
  let same = more ? Math.max(0, all.length - 3) : 0
  let end = same ? all[same - 1].end : 0
  const now = blocks(text.slice(end))
  for (const b of now) b.end = end = text.indexOf(b.text, end) + b.text.length
  let i = 0
  for (; i < now.length && same < all.length && all[same].kind === now[i].kind && all[same].text === now[i].text; i++) all[same++].end = now[i].end
  for (const { node } of all.splice(same)) {
    const box = node.parentNode
    node.remove()
    if (box !== parent && !box?.firstChild) box?.remove()
  }
  if (had.first?.parentNode !== parent) had.first = null
  let box = had.first ? parent.lastChild : parent
  let n = box.childNodes.length
  let list = []
  again(box)
  const groups = [{ parent, box, list }]
  for (const b of now.slice(i)) {
    if (n >= MANY && apart(b)) {
      parent.append((box = h('div', { className: 'part' })))
      had.first ??= box
      groups.push({ parent, box, list: (list = []) })
      n = 0
    }
    list.push(b)
    all.push(b)
    n++
  }
  // The end first. What he wants to see is there.
  if (!whole) late.push(...groups.splice(0, groups.length - 2))
  groups.forEach(put)
  if (late.length) filling ||= requestAnimationFrame(fill)
  had.text = text
}
