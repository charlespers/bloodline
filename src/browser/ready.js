// The default open() wait. Run in the same isolated world as locators, not
// through the site's own Promise, event handlers or document overrides.
async function ready(page, poll, timeout, loader) {
  function check() {
    // An illustration can still be coming in after the outline is complete.
    // Don't take this shortcut with scripts, event handlers, frames or CSS.
    function illustrated() {
      if (globalThis.plain !== true || !document.images.length || document.querySelector('script,style,link,iframe,frame,embed,object,svg,video,audio,template,meta[http-equiv]')) return false;
      for (const e of document.querySelectorAll('*')) {
        if (e.shadowRoot || Element.prototype.getAttributeNames.call(e).some(a => a.startsWith('on'))) return false;
      }
      return true;
    }
    function parsed() {
      if (document.readyState === 'complete') return true;
      if (illustrated()) {
        globalThis.pictureDeadline = performance.now() + 4000;
        return true;
      }
      // A broken resource must not hold up the whole page.
      return new Promise(resolve => {
        const finish = () => { clearTimeout(timer); removeEventListener('load', finish); resolve(true); };
        const timer = setTimeout(finish, 4000);
        addEventListener('load', finish);
      });
    }
    function busy() {
      if (document.querySelector('[aria-busy="true" i]')) return true;
      if (!document.scripts.length) return false;
      const text = document.body?.innerText.trim();
      if (!text) {
        // An empty shell is worth a wait. A script that can only set the title or similar,
        // never touching the page later, would just time this out for no reason.
        if (document.querySelector('input,button,textarea,select,iframe,canvas,video,img,svg,[contenteditable]')) return true;
        return [...document.scripts].some(s => s.src || /fetch|XMLHttp|then\(|setTimeout|setInterval|addEventListener|\.innerHTML|\.textContent|document\.write|replaceChildren/.test(s.textContent));
      }
      return /\bloading(?:[^\n]{0,40}(?:…|\.\.\.)|[. ]*$)/im.test(text);
    }
    function filled() {
      if (!busy()) return true;
      return new Promise(resolve => {
        const finish = () => { observer.disconnect(); clearTimeout(timer); resolve(true); };
        const observer = new MutationObserver(() => { if (!busy()) finish(); });
        const timer = setTimeout(finish, 1500);
        observer.observe(document, {subtree:true, childList:true, characterData:true, attributeFilter:['aria-busy','hidden']});
      });
    }
    // Blood can miss readystatechange on plain responses. Don't leave
    // an outstanding evaluation waiting for the parser.
    if (document.readyState === 'loading') return false;
    const status = performance.getEntriesByType('navigation')[0]?.responseStatus ?? 0;
    const loaded = parsed();
    if (loaded === true && !document.scripts.length && !busy()) return {status};
    // Let the load handlers run and their requests reach the network listener.
    globalThis.pageFilled = Promise.resolve(loaded).then(() => new Promise(r => setTimeout(r, 0))).then(filled);
    return {status, waiting:true};
  }
  let contextId;
  const evaluate = expression => page._value('Runtime.evaluate', {contextId, expression, awaitPromise:true, returnByValue:true});
  // One trip for parsing, status and the usual case where nothing more is needed.
  const {status, waiting} = await poll(async () => {
    contextId = (await page._cdp('Page.createIsolatedWorld', {frameId:page._target, worldName:'bloodline'})).executionContextId;
    return evaluate(`(${check})()`);
  }, timeout, 'the page to load');
  // On Blood the previous tab closes now, before any wait for images or data.
  return {status, async finish() {
    if (waiting) {
      try { await evaluate('globalThis.pageFilled'); }
      catch (e) {
        if (!/context|navigat|detached/i.test(e.message)) throw e;
        await page.waitForLoadState('load', {timeout:4000});
      }
    }
    if (loader && __pending(loader)) {
      await poll(() => !__pending(loader), 1500, 'page data').catch(() => {});
    }
  }};
}

// A later run in this tab can still need the picture. The deadline belongs
// to the document, not the run. No extra wait after a stalled download.
async function pictures(page) {
  const ms = await page._world("document.readyState !== 'complete' && globalThis.pictureDeadline - performance.now()");
  if (ms > 0) await page.waitForLoadState('load', {timeout:ms}).catch(() => {});
}
