// A script can leave a load handler behind and remove its own tag. Only
// trust a plain document if it stayed plain through parsing.
if (self === top) {
  globalThis.plain = true;
  const edits = new MutationObserver(records => {
    if (document.scripts.length || records.some(r => r.removedNodes.length || r.type === 'attributes')) {
      globalThis.plain = false;
      edits.disconnect();
    }
  });
  edits.observe(document, {subtree:true, childList:true, attributes:true});
  document.addEventListener('DOMContentLoaded', () => edits.disconnect(), {once:true});
}
