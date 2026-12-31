// Pictures and page texts, which are too long for one message. The daemon keeps them, in parts.
import { call } from '../link.js'

const PART = 128 * 1024

/** `pages` is given for the text of a page: see pages.js. */
export async function put(type, name, text, pages) {
  const all = text instanceof Uint8Array ? text : new TextEncoder().encode(text)
  let id
  for (let at = 0; at === 0 || at < all.length; at += PART) {
    const got = await call('blob.put', { ...(id ? { id } : { type, name: name.slice(0, 200) }), at, data: all.slice(at, at + PART).toBase64(), last: at + PART >= all.length }, { pages })
    id = got.id
  }
  return id
}
async function whole(id, type) {
  const parts = []
  let at = 0
  for (;;) {
    const got = await call('blob.get', { id, at })
    if (!type.test(got.type)) return null
    const part = Uint8Array.fromBase64(got.data)
    parts.push(part)
    at += part.length
    if (got.last || !part.length) return new Blob(parts, { type: got.type })
  }
}
/** A picture the daemon keeps, as an address for an <img>. */
export const load = id => whole(id, /^image\/(png|jpeg|webp|gif)$/).then(b => b && URL.createObjectURL(b), () => null)
export const read = id => whole(id, /^text\/plain/).then(b => b?.text())
