import { call } from './link.js'
import { pdfBytes } from './page/pdf-bytes.js'
import { put } from './panel/blobs.js'
import { line } from './panel/dom.js'

export async function pdf(tab, pages) {
  const blob = await put('application/pdf', 'tab.pdf', await pdfBytes(tab), pages)
  const { text_blob } = await call('page.pdf', { blob, attachment: true }, { pages })
  if ((await chrome.tabs.get(tab.id).catch(() => null))?.url !== tab.url) throw new Error('The PDF tab changed. Check it before sending.')
  // Private downloads can put the entire signed address in the title.
  const { origin, pathname } = new URL(tab.url)
  const url = origin + pathname
  return { text: text_blob, url, title: url === tab.url ? line(tab.title) : 'PDF' }
}
