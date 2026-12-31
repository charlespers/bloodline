// Shift+click on a link opens it in the other half of the window. Runs in every page, and leaves alone what the page handles itself.
addEventListener('click', e => {
  // Without an id the panel was updated under this page, and the link is Chrome's again.
  if (!chrome.runtime?.id || !e.isTrusted || e.defaultPrevented || !e.shiftKey || e.ctrlKey || e.metaKey || e.altKey || e.button) return
  const a = e.composedPath().find(n => n instanceof HTMLAnchorElement && n.href)
  // Without an id the panel was updated under this page, and Chrome opens the link as it does without us.
  if (!a || !chrome.runtime.id || !/^https?:$/.test(a.protocol) || a.href.split('#')[0] === location.href.split('#')[0]) return
  e.preventDefault()
  chrome.runtime.sendMessage({ peek: a.href })
})

// Before page handlers can stop propagation. The isolated world only installs
// the one-step reader on request. Never take the event away from the page.
if (self === top) for (const type of ['pointerdown', 'keydown', 'wheel', 'touchstart']) {
  addEventListener(type, e => { if (e.isTrusted) { globalThis.__blUsed = true; globalThis.__blReclaim?.() } }, { capture: true, passive: true })
}

// A trusted chord can open a review window, never send a page.
if (self === top) addEventListener('keydown', e => {
  if (!e.isTrusted || e.repeat || !e.altKey || !e.shiftKey || e.ctrlKey || e.metaKey || e.code !== 'KeyH') return
  e.preventDefault()
  chrome.runtime.sendMessage({ sharePage: true })
}, true)

// In the isolated world, from document start. Keep a tab even if a site hides or removes the editor after a change.
if (self === top) {
  globalThis.__blQuiet = Date.now()
  addEventListener('visibilitychange', () => { if (__blQuiet) globalThis.__blQuiet = Date.now() }, true)
  for (const type of ['beforeinput', 'input', 'change', 'paste', 'drop']) addEventListener(type, () => { globalThis.__blQuiet = 0 }, true)
}
