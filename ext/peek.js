// Shift+click on a link opens it in the other half of the window. Runs in every page, and leaves alone what the page handles itself.
addEventListener('click', e => {
  if (!e.isTrusted || e.defaultPrevented || !e.shiftKey || e.ctrlKey || e.metaKey || e.altKey || e.button) return
  const a = e.composedPath().find(n => n instanceof HTMLAnchorElement && n.href)
  if (!a || !/^https?:$/.test(a.protocol) || a.href.split('#')[0] === location.href.split('#')[0]) return
  e.preventDefault()
  chrome.runtime.sendMessage({ peek: a.href })
})

// Before page handlers can stop propagation. The isolated world only installs
// the one-step reader on request. Never take the event away from the page.
if (self === top) for (const type of ['pointerdown', 'keydown', 'wheel', 'touchstart']) {
  addEventListener(type, e => e.isTrusted && globalThis.__blReclaim?.(), { capture: true, passive: true })
}

// A trusted chord can open a review window, never send a page.
if (self === top) addEventListener('keydown', e => {
  if (!e.isTrusted || e.repeat || !e.altKey || !e.shiftKey || e.ctrlKey || e.metaKey || e.code !== 'KeyH') return
  e.preventDefault()
  chrome.runtime.sendMessage({ sharePage: true })
}, true)
