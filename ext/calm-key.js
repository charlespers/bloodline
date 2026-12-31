// Alt+Shift+C shows the page as it was, and quiet again. Also where nothing is hidden any more, so that there is a way back.
if (window === window.top) addEventListener('keydown', e => {
  if (!e.isTrusted || !e.altKey || !e.shiftKey || e.ctrlKey || e.metaKey || e.code !== 'KeyC') return
  e.preventDefault()
  chrome.runtime.sendMessage({ calm: 'flip' }).catch(() => {})
}, true)
