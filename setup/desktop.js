// Installed desktop panel. Pictures are local notes, not agent instructions.
import { call, onChange, onState } from './link.js'
import { $, h, line } from './panel/dom.js'
import { load } from './panel/blobs.js'

// When no group is active the worker disconnects. Wake it for its usual
// update check only if setup has installed a newer version.
const mine = chrome.runtime.getManifest().version
let requested
function check(desk) {
  const next = desk?.panel
  if (next && next !== requested && next.localeCompare(mine, 'en', { numeric: true }) > 0) {
    requested = next
    chrome.runtime.sendMessage({ need: true }).catch(() => { requested = null })
  }
}
onChange(m => { if (m.scope === 'desk') check(m.live) })
onState(({ on }) => { if (on) call('desk.state').then(check, () => {}) })

const capture = new URLSearchParams(location.search).get('capture')
if (capture) {
  const hint = h('p', { className: 'hint', role: 'status' }, 'Loading the picture…')
  const rows = h('div', { className: 'found' })
  const filter = h('input', { placeholder: 'Find a task', 'aria-label': 'Find a task' })
  const picker = h('dialog', { 'aria-label': 'Save screen capture', oncancel: e => {
    e.preventDefault()
    if (!saving) call('screen.attach', { blob: capture, discard: true }).catch(() => {}).finally(() => window.close())
  } }, filter, rows, hint)
  document.body.append(picker)
  let started = false, saving = false
  async function pick(task) {
    if (saving) return
    saving = true
    try {
      if (!task) task = (await call('task.new', { title: 'Screen capture', key: 'new:' + capture })).id
      await call('screen.attach', { task, blob: capture, key: 'screen:' + capture })
      location.replace('task.html?id=' + encodeURIComponent(task))
    } catch (e) {
      hint.textContent = e.message
      saving = false
    }
  }
  async function choose() {
    const url = await load(capture)
    if (!url) throw Error('Could not load the picture. Press Escape and try again.')
    const preview = h('img', { alt: 'Selected area', src: url })
    preview.style.cssText = 'object-fit:contain;width:100%;height:28%;padding:12px'
    picker.prepend(preview)
    const tasks = await call('task.list', { limit: 1000 })
    const button = ({ id, title }) => h('button', { type: 'button', className: 'row one', onclick: () => pick(id) },
      h('span', { 'aria-hidden': 'true' }, id ? '·' : '+'), h('b', {}, line(title) || 'Untitled'))
    const draw = () => {
      const match = filter.value.trim().toLowerCase()
      const found = tasks.filter(t => t.title.toLowerCase().includes(match))
      rows.replaceChildren(...found.map(button))
      const add = button({ title: 'New task' })
      if (match) rows.append(add)
      else rows.prepend(add)
    }
    filter.oninput = draw
    filter.onkeydown = e => { if (e.key === 'Enter' && !e.isComposing) rows.firstChild.click() }
    picker.onkeydown = e => e.stopPropagation()
    hint.textContent = 'Save in a task. Nothing will be sent. Escape cancels.'
    draw()
    filter.focus()
  }
  onState(({ on, why }) => {
    if (why) hint.textContent = why.message
    if (on && !started) {
      started = true
      choose().catch(e => { hint.textContent = e.message })
    }
  })
  // After task.js has opened its initial view.
  queueMicrotask(() => picker.showModal())
}

// talk.js keeps the message on its keyed article. Load only new pictures,
// even while a neighbouring answer is streaming. Release them when removed.
let online = false
function draw(node) {
  if (node._m?.role !== 'note' || !node.isConnected) return
  if (!node.dataset.pictured) {
    node.dataset.pictured = '1'
    for (const { label, blob } of node._m.data?.pictures || []) {
      const img = h('img', { alt: label, 'data-local': blob })
      img.style.cssText = 'width:100%;max-height:34vh;object-fit:contain'
      const view = h('button', { type: 'button', title: 'View at full size', onclick: () => {
        const large = h('dialog', { onclick: () => large.close(), onclose: () => large.remove() }, h('img', { src: img.src, alt: label }))
        large.style.cssText = 'overflow:auto;display:block'
        document.body.append(large)
        large.showModal()
      } }, label, img)
      view.style.cssText = 'display:block;width:100%;height:auto'
      node.append(view)
    }
  }
  for (const img of node.querySelectorAll('img[data-local]')) {
    if (!online || img.src || img.dataset.loading) continue
    img.dataset.loading = '1'
    load(img.dataset.local).then(url => {
      delete img.dataset.loading
      if (!url) img.alt = 'Picture unavailable.'
      else if (img.isConnected) img.src = url
      else URL.revokeObjectURL(url)
    })
  }
}

// A cached conversation can paint before the native host is connected.
onState(({ on }) => {
  online = on
  if (on) for (const node of $('talk').children) draw(node)
})
new MutationObserver(changes => {
  for (const change of changes) {
    for (const node of change.removedNodes) {
      if (node.isConnected) continue
      for (const img of node.querySelectorAll?.('img[data-local]') || []) URL.revokeObjectURL(img.src)
    }
    for (const node of change.addedNodes) draw(node)
  }
}).observe($('talk'), { childList: true })

// These are profile settings. A suggestion in a managed extension is not a
// binding, and the user may have changed either shortcut in Chrome.
const shortcuts = h('button', { type: 'button', title: 'Change Chrome shortcuts',
  onclick: () => chrome.windows.create({ url: 'chrome://extensions/shortcuts', type: 'popup', width: 850, height: 680 }) })
shortcuts.style.cssText = 'display:block;width:100%;padding:5px var(--side);border-bottom:1px solid var(--line);font-size:12px;color:var(--dim)'
const header = document.querySelector('header')
const top = h('div')
top.style.gridArea = 'head'
header.before(top)
top.append(header, shortcuts)
async function keys() {
  const commands = await chrome.commands.getAll()
  const key = name => commands.find(c => c.name === name)?.shortcut || 'not set'
  shortcuts.textContent = 'Panel: ' + key('_execute_action') + '  ·  Find: ' + key('find') + '  ·  Change keys'
  $('find').title = 'Find a tab, a task or a command (' + key('find') + ')'
}
addEventListener('focus', keys)
keys()
