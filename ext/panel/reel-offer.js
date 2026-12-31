// Beside a page with a video: one line above the box that leads to its text. Whether there is a video is all it looks at.
import { page } from './commands.js'
import { $, h } from './dom.js'
import { S, listen } from './state.js'
import { looked, web } from './tabs.js'

const offer = h('button', { type: 'button', id: 'reel', hidden: true, onclick: () => page.screen('reel') }, 'What is said in this video')
$('look').after(offer)
document.head.append(h('link', { rel: 'stylesheet', href: 'panel/reel.css' }))
const there = () => {
  const big = [...document.querySelectorAll('video')].some(v => v.clientWidth >= 200 && !(v.muted && v.loop))
  return big || !!document.querySelector('meta[property="og:type"][content^="video"], iframe[src*="youtube.com/embed/"], iframe[src*="youtube-nocookie.com/embed/"], iframe[src*="player.vimeo.com/video/"]')
}
let asked = 0
async function look() {
  const mine = ++asked
  const tab = document.visibilityState === 'visible' && !S.away && (await looked())
  const ask = web(tab) && !tab.incognito && !tab.discarded && !tab.frozen
  const has = ask && (await Promise.race([chrome.scripting.executeScript({ target: { tabId: tab.id }, func: there }).then(r => r[0]?.result, () => false), new Promise(done => setTimeout(done, 1500, false))]))
  if (mine === asked) offer.hidden = !has
}
chrome.tabs.onActivated.addListener(look)
chrome.tabs.onUpdated.addListener((_, what, tab) => tab.active && (what.status === 'complete' || what.url || what.title) && look())
addEventListener('focus', look)
let away = S.away
listen(() => away !== S.away && ((away = S.away), look()))
look()
