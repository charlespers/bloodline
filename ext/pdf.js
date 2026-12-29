// Chrome's PDF viewer has an empty body. Read the original in that tab's
// isolated world: same site and sign-in, no cross-site fetch permission or
// copy of its cookies. Never follow the tab to a different document.
import { call } from './link.js'
import { put } from './panel/blobs.js'
import { line } from './panel/dom.js'

async function bytes(url) {
  if (location.href !== url || document.contentType !== 'application/pdf') return
  const response = await fetch(url, { mode: 'same-origin', redirect: 'error', signal: AbortSignal.timeout(15000) })
  if (!response.ok) return
  const parts = []
  let size = 0
  for await (const part of response.body) {
    size += part.length
    if (size > 32 * 1024 * 1024) return { large: true }
    parts.push(part)
  }
  return (await new Blob(parts).bytes()).toBase64()
}

export async function pdf(tab, pages) {
  const request = chrome.scripting.executeScript({ target: { tabId: tab.id }, func: bytes, args: [tab.url] })
  const data = await Promise.race([request.then(r => r[0]?.result, () => null), new Promise(done => setTimeout(done, 16000))])
  if (data?.large) throw new Error('This PDF is over 32 MB. Attach a smaller copy.')
  if (!data || !data.startsWith('JVBERi0')) throw new Error('Could not read the PDF. Reopen it or remove it to send without it.')
  const blob = await put('application/pdf', 'tab.pdf', Uint8Array.fromBase64(data), pages)
  const { text_blob } = await call('page.pdf', { blob, attachment: true }, { pages })
  if ((await chrome.tabs.get(tab.id).catch(() => null))?.url !== tab.url) throw new Error('The PDF tab changed. Check it before sending.')
  // Private downloads can put the entire signed address in the title.
  const { origin, pathname } = new URL(tab.url)
  const url = origin + pathname
  return { text: text_blob, url, title: url === tab.url ? line(tab.title) : 'PDF' }
}
