// Isolated world. Send a new snapshot only after the DOM changes. Rust tests
// readiness with the very same extractor that reads the offer on static pages.
(async () => {
  const state = globalThis[Symbol.for('watch')] ??= { changed: true, end: performance.now() + 5000 }
  if (!state.observer) {
    state.observer = new MutationObserver(() => {
      state.changed = true
      state.wake?.()
    })
    state.observer.observe(document, { subtree: true, childList: true, characterData: true, attributes: true })
  }
  if (!state.changed) await new Promise(done => {
    state.wake = done
    setTimeout(done, state.end - performance.now())
  })
  // Coalesce a burst of edits.
  await new Promise(done => setTimeout(done, 100))
  state.changed = false
  const html = document.documentElement?.outerHTML || ''
  return { url: location.href, status: performance.getEntriesByType('navigation')[0]?.responseStatus,
    html: html.length <= 2097152 ? html : null, last: performance.now() >= state.end }
})()
