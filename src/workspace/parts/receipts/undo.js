// Private to an isolated world of this exact document. Remember *nodes*, not a selector
// the page can rebind or a label that was already there before the send.
(() => {
  const present = e => e.checkVisibility({visibilityProperty:true,opacityProperty:true}) &&
    e.getClientRects().length && !e.closest(':disabled,[aria-disabled=true],[inert]')
  const actions = () => [...document.querySelectorAll('button,[role=button],input[type=submit]')].filter(present)
  const label = e => (e.innerText || e.value || e.getAttribute('aria-label') || '').trim().toLowerCase()
  const before = new Set(actions()), at = location.href
  const final = () => /\b(?:cannot be undone|can’t be undone|can't be undone)\b/i.test(document.body?.innerText)
  const permanent = final()
  let button, name, endpoint, previous, still
  const says = () => [...document.querySelectorAll('[role=status],[role=alert],output')].filter(present)
    .some(e => /^(?:message |post |item )?(undone|deleted|removed|recalled|unsent)[.!]?$/i.test(e.innerText.trim()))
  return {
    async offer({created, allow, location: item, undo, link}, original, replaced) {
      if (location.origin !== new URL(original).origin) return false
      if (undo === 'none') return 'none'
      const resource = item && created && URL.parse(item, original)
      const path = resource?.origin === location.origin && resource.pathname
      const id = path && path.split('/').filter(Boolean).pop()
      // An unscoped Delete might apply to an older post or to the account.
      const pinned = e => id && [...e.closest('article,li,tr,[data-id]')?.querySelectorAll('a[href]') || []]
        .some(a => a.href === resource.href)
      const changed = () => actions().filter(e => (replaced || !before.has(e)) && (label(e) === 'undo' ||
        (label(e) === 'delete' && (pinned(e) || (id && e.closest('[data-id]')?.dataset.id === id)))))
      if (!changed().length) await new Promise(done => {
        const obs = new MutationObserver(() => { if (changed().length) finish() })
        const finish = () => { obs.disconnect(); clearTimeout(timer); done() }
        const timer = setTimeout(finish, 180)
        obs.observe(document,{subtree:true,childList:true,attributes:true})
      })
      if ((replaced || !permanent) && final()) return 'none'
      const found = changed()
      if (found.length === 1) {
        button = found[0]
        still = () => {
          const same = changed()
          return same.length === 1 && same[0] === button && label(button) === name
        }
        return name = label(button)
      }
      // Require an explicit method. A 201 by itself doesn't advertise deletion.
      const rel = /^<([^>]+)>;\s*rel="?undo"?;\s*method="?POST"?$/i.exec(link)
      if (rel) endpoint = URL.parse(rel[1], original)
      else if (path && allow?.split(',').some(m => m.trim() === 'DELETE') &&
        path.startsWith(new URL(original).pathname.replace(/\/$/,'') + '/') && id) endpoint = resource
      if (!endpoint || endpoint.origin !== location.origin || endpoint.search || endpoint.hash ||
        endpoint.username || endpoint.password || endpoint.href === original) return false
      return name = rel ? 'undo' : 'delete'
    },
    act() {
      if (at !== location.href) return
      previous = says()
      if (button) {
        if (!button.isConnected || !still()) return false
        button.click()
      } else if (endpoint) fetch(endpoint, {method:name === 'delete' ? 'DELETE' : 'POST',redirect:'error'}).catch(()=>{})
      return true
    },
    async result() {
      if (!button || previous) return false
      await new Promise(done => requestAnimationFrame(() => requestAnimationFrame(done)))
      return says() && (!button.isConnected || !present(button))
    }
  }
})()
