// In an isolated world, after navigation. Avoid mistaking a build or an error for a match.
(async () => {
  const start = performance.now()
  let text, busy
  do {
    await new Promise(done => setTimeout(done, 60))
    text = document.body?.innerText.trim() || ''
    busy = document.readyState !== 'complete' || /^(building|compiling|loading|starting)(\b|…)/i.test(text) ||
      (!text && !document.querySelector('img,svg,canvas,input,video'))
  } while (busy && performance.now() - start < 3200)
  const status = performance.getEntriesByType('navigation')[0]?.responseStatus
  const error = /^(error\b|internal server error|failed to (compile|build)|build failed|runtime error|404\b)/i.test(text) || document.querySelector('vite-error-overlay,nextjs-portal [data-nextjs-dialog]')
  for (const a of document.getAnimations()) a.pause()
  // Keep the surrounding layout, not the width of a particular clock reading.
  const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT)
  for (let node; (node = walker.nextNode()); ) {
    if (node.parentElement?.closest('script,style,noscript,textarea')) continue
    const value = node.data.replace(/\b(?:[01]?\d|2[0-3]):[0-5]\d(?::[0-5]\d(?:\.\d+)?)?(?:\s?[ap]m)?\b/gi, '––:––')
      .replace(/\b[\da-f]{8}-(?:[\da-f]{4}-){3}[\da-f]{12}\b|\b((?:random[ -]?)?id[:=# ]+)(?:0\.\d+|[\w-]{5,})\b/gi, '$1…')
      .replace(/\b((?:clock|time|timestamp)[:= ]+)\d{10,13}\b/gi, '$1…')
    if (value !== node.data) node.data = value
  }
  return { why: status >= 400 ? 'HTTP ' + status : error ? 'Page shows an error' : busy ? 'Still loading' : null }
})()
