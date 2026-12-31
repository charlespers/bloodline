// Chrome's PDF viewer has an empty body, and our own pages and worker may fetch nothing. So the original is read in that tab's
// isolated world: same site and sign-in, no cross-site fetch permission or copy of its cookies. Never another document than this one.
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

export async function pdfBytes(tab) {
  const request = chrome.scripting.executeScript({ target: { tabId: tab.id }, func: bytes, args: [tab.url] })
  const data = await Promise.race([request.then(r => r[0]?.result, () => null), new Promise(done => setTimeout(done, 16000))])
  if (data?.large) throw new Error('This PDF is over 32 MB. Attach a smaller copy.')
  if (!data || !data.startsWith('JVBERi0')) throw new Error('Could not read the PDF. Reopen it or remove it to send without it.')
  return Uint8Array.fromBase64(data)
}
