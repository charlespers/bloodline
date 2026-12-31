// MAIN world. Only a short, document-local buffer on loopback. Nothing is
// sent from here. Avoid inspecting bodies, headers, or logging whole objects.
(() => {
  const key = Symbol.for('bloodline.localErrors')
  if (window[key] || !['localhost', '127.0.0.1', '[::1]'].includes(location.hostname)) return
  const buf = []
  Object.defineProperty(window, key, { value: buf })
  const push = (kind, message, source = '') => {
    const item = { kind, message: message.slice(0, 400), source, at: Math.floor(Date.now() / 1000) }
    if (buf.push(item) > 40) buf.shift()
  }
  const address = raw => {
    if (typeof raw !== 'string' && !(raw instanceof URL)) return 'unknown address'
    const u = URL.parse(raw, location.href)
    if (!u || u.origin !== location.origin) return 'another site'
    return u.pathname.replace(/\b[\w-]{25,}\b/g, '…').slice(0,200)
  }
  const clean = text => String(text).split(/\r?\n/).filter(s =>
    !/authorization|cookie|bearer|password|token|secret|api[-_]?key|headers?:/i.test(s)
  ).map(s => s.replace(/https?:\/\/\S+/gi, raw => {
    const at = raw.match(/:\d+:\d+(?=\)?$)/)?.[0] || ''
    return address(raw.replace(/:\d+:\d+\)?$/, '')) + at
  }).replace(/[?#]\S+/g, '')).join('\n')
  const error = console.error
  console.error = function (...args) {
    try {
      const message = clean(args.map(a => a instanceof Error ? a.stack : typeof a === 'string' ? a : '').join(' '))
      if (message.trim()) push('console.error', message, clean(new Error().stack.split('\n')[2] || ''))
    } catch {}
    return error.apply(this, args)
  }
  addEventListener('error', e => {
    if (e.filename) push('error', clean(e.message), address(e.filename) + ':' + e.lineno + ':' + e.colno)
    else if (e.target?.src) push('load failed', address(e.target.src))
  }, true)
  addEventListener('unhandledrejection', e => {
    const r = e.reason
    push('unhandledrejection', clean(r instanceof Error ? r.stack || r.message : r))
  })

  // Resource Timing only gets an entry when a request ends.
  // Don't evict an exception for each successful request. Nor should
  // Point at it pick up the traffic when it reads the console.
  const pending = new Set(), failures = []
  Object.defineProperty(window, Symbol.for('bloodline.localRequests'), {
    get: () => [...failures, ...pending].slice(0, 40)
  })
  const begin = message => {
    const item = { kind: 'pending', message, at: Math.floor(Date.now() / 1000) }
    if (pending.size < 100) pending.add(item)
    return status => {
      pending.delete(item)
      if (!status || status >= 400) {
        item.kind = status ? 'HTTP ' + status : 'no response'
        if (failures.push(item) > 15) failures.shift()
      }
    }
  }
  const fetch = window.fetch
  window.fetch = function (...args) {
    const result = fetch.apply(this, args)
    try {
      const url = args[0]
      const end = begin(address(url instanceof Request ? url.url : url))
      return result.then(r => { end(r.status); return r }, e => { end(0); throw e })
    } catch { return result }
  }
  const xhr = XMLHttpRequest.prototype, open = xhr.open, send = xhr.send
  const urls = new WeakMap()
  xhr.open = function (...args) {
    const result = open.apply(this, args)
    try { urls.set(this, address(args[1])) } catch {}
    return result
  }
  xhr.send = function (...args) {
    const end = begin(urls.get(this))
    this.addEventListener('loadend', () => end(this.status), { once: true })
    try { return send.apply(this, args) } catch (e) { end(0); throw e }
  }
})()
