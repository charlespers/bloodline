// The tape as one page to send to somebody. What he sees here is what is saved: the file is written from the very nodes on the screen.
// Accounts, addresses of people and what fields about a person held come without from the daemon. In pictures they are painted over.
import { tip } from './composer.js'
import { h, line, span } from './dom.js'
import { steps as count } from './tape-door.js'

const STYLE = `:host, body { display: block; margin: 0; background: #fff; color: #202124; font: 14px/1.5 system-ui, sans-serif; }
main { max-width: 760px; margin: 0 auto; padding: 24px 16px 40px; }
h1 { font-size: 20px; line-height: 1.3; margin: 0 0 4px; overflow-wrap: anywhere; }
p { margin: 0; color: #5f6368; overflow-wrap: anywhere; }
ol { margin: 20px 0 0; padding: 0; list-style: none; }
li { border-top: 1px solid #dadce0; padding: 10px 0 12px; }
b { font-weight: 600; overflow-wrap: anywhere; }
.bad { color: #b3261e; }
.sent { color: #2459b3; }
div { display: flex; gap: 10px; margin-top: 8px; }
figure { margin: 0; flex: 0 1 calc(50% - 5px); }
figcaption { font-size: 12px; color: #5f6368; }
img { display: block; width: 100%; border: 1px solid #dadce0; }`

/** With what tells who he is painted over. */
async function covered(p) {
  const bitmap = await createImageBitmap(p.blob)
  const canvas = new OffscreenCanvas(bitmap.width, bitmap.height)
  const c = canvas.getContext('2d')
  c.drawImage(bitmap, 0, 0)
  c.fillStyle = '#8a8a8a'
  for (const [x, y, w, height] of p.view?.marks || []) c.fillRect(x * bitmap.width - 2, y * bitmap.height - 2, w * bitmap.width + 4, height * bitmap.height + 4)
  return canvas.convertToBlob({ type: 'image/webp', quality: 0.6 })
}

export async function save(tape, pictures) {
  const made = new Map() // the address of a picture here, and what it is in the file
  const shown = async id => {
    const p = pictures.all.get(id)
    if (!p) return null
    const blob = await covered(p)
    const url = URL.createObjectURL(blob)
    made.set(url, `data:image/webp;base64,${new Uint8Array(await blob.arrayBuffer()).toBase64()}`)
    return url
  }
  tip('Making the file.')
  const list = h('ol')
  let last = null
  let left = 0 // pictures of pages behind a sign-in
  for (const [i, s] of tape.steps.entries()) {
    const both = h('div')
    for (const [id, words] of [[s.before, 'Before'], [s.after, 'After']]) {
      // The page after a step is the page before the next. It is there once.
      if (!id || id === last) continue
      last = id
      const url = await shown(id)
      if (!url) continue
      const behind = pictures.all.get(id).signed
      left += behind
      both.append(h('figure', { hidden: behind, className: behind ? 'behind' : null }, h('figcaption', {}, words), h('img', { src: url, alt: `The page ${words.toLowerCase()} step ${i + 1}` })))
    }
    list.append(h('li', {}, h('b', {}, `${i + 1}. ${line(s.share.words)}`), s.share.error && h('p', { className: 'bad' }, line(s.share.error)),
      ...s.sent.map(x => h('p', { className: x.bad ? 'bad' : 'sent' }, line(x.share))), s.why.length > 0 && h('p', {}, s.why.join('. ') + '.'), both.hasChildNodes() && both))
  }
  const [from, to] = [tape.steps[0].at, tape.steps.at(-1).at + tape.steps.at(-1).took]
  const main = h('main', {}, h('h1', {}, line(tape.share)), h('p', {}, `${count(tape.steps.length)} on ${new Date(from * 1000).toLocaleDateString(undefined, { dateStyle: 'long' })}, in ${span(to - from)}. Fields with secrets, accounts and addresses of people are left out.`), list)
  const paper = h('div', { className: 'paper' })
  const root = paper.attachShadow({ mode: 'open' })
  const sheet = new CSSStyleSheet()
  sheet.replaceSync(STYLE + '[hidden] { display: none } main :is(h1, p, li, b, img):hover { outline: 2px solid #b3261e; cursor: pointer }')
  root.adoptedStyleSheets = [sheet]
  root.append(main)

  // ---- he looks at it, and takes out what he likes
  const gone = []
  const back = h('button', { type: 'button', className: 'btn', hidden: true, onclick: () => {
    gone.pop()?.()
    back.hidden = !gone.length
  } }, 'Put it back')
  main.addEventListener('click', e => {
    const part = e.target.closest('img')?.parentNode || (e.target.closest('b') ? e.target.closest('li') : e.target.closest('h1, p, li'))
    if (!part) return
    const mark = document.createComment('')
    part.replaceWith(mark)
    gone.push(() => mark.replaceWith(part))
    back.hidden = false
  })
  const text = () => {
    const page = main.cloneNode(true)
    const walk = document.createTreeWalker(page, NodeFilter.SHOW_COMMENT)
    const drop = [...page.querySelectorAll('[hidden]')]
    while (walk.nextNode()) drop.push(walk.currentNode)
    drop.forEach(n => n.remove())
    const body = h('div', {}, page).getHTML().replace(/blob:[^"]+/g, url => made.get(url) || '')
    // It loads nothing and runs nothing, wherever it is opened.
    return `<!doctype html><html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width"><meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src data:; style-src 'unsafe-inline'"><title>What it did</title><style>${STYLE}</style><body>${body}</body></html>`
  }
  const keep = () => {
    const url = URL.createObjectURL(new Blob([text()], { type: 'text/html' }))
    const day = new Date(from * 1000)
    h('a', { href: url, download: `what-it-did-${day.getFullYear()}-${String(day.getMonth() + 1).padStart(2, '0')}-${String(day.getDate()).padStart(2, '0')}.html` }).click()
    setTimeout(() => URL.revokeObjectURL(url), 60_000)
    box.close()
    tip('Saved with your downloads.')
  }
  const box = h('dialog', { className: 'file', 'aria-label': 'The file before it is saved', onclose: () => (box.remove(), made.forEach((_, url) => URL.revokeObjectURL(url))) },
    h('div', {}, h('p', {}, 'This is the file. Look through it first: a name in a text or a picture can still be there. What you click is left out.'),
      left > 0 && h('label', {}, h('input', { type: 'checkbox', onchange: e => root.querySelectorAll('.behind').forEach(f => (f.hidden = !e.target.checked)) }), `With ${left === 1 ? 'the picture of a page' : `the ${left} pictures of pages`} where it was signed in`),
      h('div', { className: 'acts' }, h('button', { type: 'button', className: 'btn go', onclick: keep }, 'Save it'), back, h('button', { type: 'button', className: 'btn', onclick: () => box.close() }, 'Don’t save'))),
    paper)
  document.body.append(box)
  box.showModal()
}
