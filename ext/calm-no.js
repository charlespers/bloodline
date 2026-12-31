// The question is often a frame of another site. On a site he wants as it was, nothing is pressed there either.
if (window === window.top) globalThis.calmed = globalThis.calm({ no: true })
else chrome.storage.local.get('calm').then(({ calm = {} }) => {
  const host = URL.parse(location.ancestorOrigins[location.ancestorOrigins.length - 1])?.hostname || ''
  const names = host.split('.').map((_, i, a) => a.slice(i).join('.'))
  if (calm[names.find(n => calm[n]?.what)]?.what !== 'off') globalThis.calm({ no: true })
})
