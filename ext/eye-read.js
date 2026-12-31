// What can be seen of a page, as short HTML: no scripts, no styles, nothing hidden, none of what he typed. The daemon finds a watched
// thing in it, so the same reader runs where he points and in the Chrome without a window that looks later.
globalThis.__blEyeRead = (picked = null, most = 3_000_000) => {
  const SKIP = /^(SCRIPT|STYLE|NOSCRIPT|TEMPLATE|IFRAME|LINK|META|HEAD|VIDEO|AUDIO|CANVAS|OBJECT|SVG|TEXTAREA)$/i
  const KEEP = ['id', 'class', 'itemprop', 'name', 'type', 'headers', 'href', 'aria-label', 'data-testid', 'data-test', 'data-test-id', 'data-qa', 'data-cy', 'data-hook', 'data-field', 'data-key', 'data-symbol', 'data-component', 'data-sku', 'data-component-uptime']
  const safe = t => t.replace(/[&<>"]/g, c => `&#${c.charCodeAt(0)};`)
  const out = []
  let size = 0
  const put = t => ((size += t.length), out.push(t))
  const walk = n => {
    if (size > most) return
    if (n.nodeType === 3) return put(safe(n.data))
    if (n.nodeType !== 1 || SKIP.test(n.tagName)) return
    const s = getComputedStyle(n)
    const bare = s.display === 'contents'
    if (s.display === 'none' || (!bare && !n.checkVisibility({ visibilityProperty: true }))) return
    const tag = n.localName.replace(/[^a-z0-9-]/g, '') || 'div'
    if (tag === 'option' && !n.selected) return
    const marks = KEEP.map(k => [k, n.getAttribute(k)]).filter(([, v]) => v && v.length < 400).map(([k, v]) => ` ${k}="${safe(v)}"`).join('')
    // A word in a row of boxes stands apart from the next, whatever its tag.
    const apart = !bare && !s.display.startsWith('inline') ? ' data-b=""' : ''
    const struck = s.textDecorationLine.includes('line-through') ? ' hidden=""' : ''
    put(`<${tag}${marks}${apart}${struck}${tag === 'option' ? ' selected=""' : ''}${n === picked ? ' data-eye=""' : ''}>`)
    if (tag === 'input') return /^(submit|button)$/.test(n.type) ? put(`</${tag}><span>${safe(n.value)}</span>`) : undefined
    const inside = n.shadowRoot || n
    for (const c of tag === 'slot' && n.assignedNodes().length ? n.assignedNodes() : inside.childNodes) walk(c)
    if (!/^(br|hr|img|input|wbr)$/.test(tag)) put(`</${tag}>`)
  }
  walk(document.body)
  return `<!doctype html><html><head><title>${safe(document.title)}</title></head>${out.join('')}</html>`
}
