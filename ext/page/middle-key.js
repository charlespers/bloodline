// The pages he left halfway, by address. One entry for each, so that two tabs never write over each other.
export const KEPT = 'home:page:'
/** What comes after # is a place in the page, except where an app keeps its address in it. The same is in middle.js, which can't import. */
export const key = url => KEPT + (/#[/!]/.test(url || '') ? url : (url || '').split('#')[0])
/** The closed tabs Chrome can still bring back, by the same name: that also brings back what he typed. */
export async function live() {
  const closed = await chrome.sessions.getRecentlyClosed({ maxResults: 25 })
  const tabs = closed.flatMap(c => (c.tab ? [c.tab] : c.window?.tabs || [])).filter(t => t.url && t.sessionId && !t.incognito)
  // The first is the one closed last.
  return new Map(tabs.reverse().map(t => [key(t.url), t.sessionId]))
}
