// Where to click, or why not yet. `this` is the element.
const aim = function (enabled, scroll = true) {
  if (!this.isConnected) return 'it left the page';
  if (document.readyState !== 'complete' && performance.now() < globalThis.pictureDeadline) return 'pictures are still loading';
  if (scroll) this.scrollIntoViewIfNeeded ? this.scrollIntoViewIfNeeded() : this.scrollIntoView({ block: 'center' });
  const s = getComputedStyle(this), r = [...this.getClientRects()].find(r => r.width > 0 && r.height > 0);
  if (!r || s.visibility === 'hidden') return 'it is not visible';
  if (enabled && (this.matches(':disabled') || this.closest('[aria-disabled=true]'))) return 'it is disabled';
  let x = r.x + r.width / 2, y = r.y + r.height / 2, hit = this.getRootNode().elementFromPoint?.(x, y);
  if (!hit && this.getRootNode().elementFromPoint) return 'it is outside the visible page';
  const label = hit?.closest?.('label');
  if (hit && !this.contains(hit) && label?.control !== this && !(this.shadowRoot?.contains(hit))) return `${hit.outerHTML.slice(0, 80).replace(/\s+/g, ' ')} covers it`;
  for (let w = this.ownerDocument.defaultView; w.frameElement; w = w.parent) { const f = w.frameElement.getBoundingClientRect(); x += f.x + w.frameElement.clientLeft; y += f.y + w.frameElement.clientTop; }
  // Chrome queues moves on a hidden tab until another input flushes
  // them. Don't queue one: the press must use the point we just checked.
  return enabled && document.hidden === true ? { x, y, hidden:true } : { x, y };
};

// Called only after a miss. An overlay leaving or a button appearing
// can wake the locator early. CSS-only changes still need the timer.
async function actionPause(page, pause, sleep) {
  function changed(ms) {
    return new Promise(done => {
      const finish = () => { observer.disconnect(); clearTimeout(timer); done(); };
      const observer = new MutationObserver(finish);
      const timer = setTimeout(finish, ms);
      observer.observe(document, { subtree:true, childList:true, attributes:true, characterData:true });
    });
  }
  const late = sleep(pause);
  if (pause < 40 || !page._context) return late;
  // A background tab can throttle its own clock. Never depend on that timer.
  const wake = page._value('Runtime.evaluate', {
    contextId: page._context, expression: `(${changed})(${pause})`, awaitPromise:true, returnByValue:true
  }).catch(() => late);
  await Promise.race([late, wake]);
}

// One isolated-world call, so the page can't redraw between checking
// the locator, checking what the button does and hit testing.
function beforeDown(steps, approved, guard) {
  if (!this.isConnected || (!steps[0]?.ref && bl.one(steps) !== this)) throw Error('The target changed. Check the new page first.');
  if (approved && JSON.stringify(bl.facts(this)) !== approved) throw Error('The page changed. Nothing was pressed.');
  return { risk: !approved && guard && bl.risky(this), now: bl.aim.call(this, true, false) };
}

// Let handlers (including a zero-delay timer) start a navigation. A fast
// commit may already have cleared frameStartedLoading by the time we ask.
// It is not proof that the new document has finished parsing.
async function afterInput(page, ask, blood) {
  const ready = await page._value('Runtime.evaluate', {
    contextId: page._context ?? undefined, awaitPromise:true, returnByValue:true,
    expression: "new Promise(r => setTimeout(() => r(document.readyState !== 'loading'), 0))"
  }).catch(() => false);
  const timeout = () => { throw Error('The action ran but the next page is not ready. Check it before trying again.'); };
  const moved = await ask('landing', page._target);
  if (!moved) timeout();
  if (ready && moved === 'false') return;
  if (blood) return page.waitForLoadState('domcontentloaded', { timeout:5000 });
  function parsed() {
    if (document.readyState !== 'loading') return true;
    return new Promise(done => {
      const finish = () => { clearTimeout(timer); document.removeEventListener('DOMContentLoaded', finish); done(document.readyState !== 'loading'); };
      const timer = setTimeout(finish, 5000);
      document.addEventListener('DOMContentLoaded', finish);
    });
  }
  await page._world('0');
  if (!await page._value('Runtime.evaluate', {
    contextId:page._context, expression:`(${parsed})()`, awaitPromise:true, returnByValue:true
  })) timeout();
}
