// A fresh, read-only task page. Wait for the requested text, not adverts and frames.
await page._task(url.split('#')[0])
const r = await page.goto(url, { waitUntil: 'domcontentloaded', timeout: 12000 })
const content = await page._callOn(await page._world('document', false), function (selector) {
  return new Promise((resolve) => {
    const finish = () => {
      observer.disconnect()
      clearTimeout(stop)
      clearTimeout(quiet)
      const html = document.documentElement.cloneNode(true)
      for (const el of html.querySelectorAll('script,style,noscript,template')) el.remove()
      resolve(html.outerHTML)
    }
    let quiet, last
    const check = () => {
      const node = document.querySelector(selector || 'main,[role=main],#app,#root') || (!selector && document.body)
      const text = node && !node.closest('[aria-busy=true]') && !node.querySelector('[aria-busy=true]') && node.innerText?.trim()
      if (last === text) return
      last = text
      clearTimeout(quiet)
      // Silence between two updates to a live region isn't necessarily the final state.
      const live = document.querySelector('[role=status],[aria-live]:not([aria-live=off]),progress')
      if (text && !/\bloading\b/i.test(text)) quiet = setTimeout(finish, live ? 1000 : 300)
    }
    const stop = setTimeout(finish, 4000)
    const observer = new MutationObserver(check)
    observer.observe(document, { subtree: true, childList: true, characterData: true, attributeFilter: ['aria-busy', 'hidden', 'class'] })
    check()
  })
}, [selector])
// What is said in its video. An engine without such a world gives the page alone.
const data = selector ? null : await (async () => CAPTIONS)().catch(() => null)
return JSON.stringify({ url: page.url(), status: r.status(), content, data })
