// Only these small stills cross the socket. Compare the decoded pictures here, never page code.
import { call, onChange, unwatch, watch } from '../link.js'
import { h, keyed, line, steady } from './dom.js'
import { touch } from './state.js'
import { show } from './agent.js'
import { visit } from './tabs.js'

document.head.append(h('link', { rel: 'stylesheet', href: 'panel/branches.css' }))
let current
onChange(m => { if (current && m.scope === current.scope && m.live) current.take(m.live) })

// Trace the outside of each patch of changed tiles. Ignore small JPEG ripples.
function outline(row, main) {
  const { width: w } = row.canvas
  const a = row.pixels, b = main.pixels, tiles = new Set(), step = 24
  for (let i = 0; i < a.length; i += 4) {
    if (Math.abs(a[i] - b[i]) + Math.abs(a[i+1] - b[i+1]) + Math.abs(a[i+2] - b[i+2]) > 60)
      tiles.add(Math.floor(i / 4 / w / step) * 100 + Math.floor(i / 4 % w / step))
  }
  if (!tiles.size) return false
  const ctx = row.canvas.getContext('2d')
  ctx.beginPath()
  for (const t of tiles) {
    const x = t % 100 * step, y = Math.floor(t / 100) * step
    for (const [offset, l, top, r, bottom] of [[-1,0,0,0,1],[1,1,0,1,1],[-100,0,0,1,0],[100,0,1,1,1]]) {
      if (tiles.has(t + offset)) continue
      ctx.moveTo(x + l*step, y + top*step)
      ctx.lineTo(x + r*step, y + bottom*step)
    }
  }
  ctx.strokeStyle = 'white'
  ctx.lineWidth = 9
  ctx.stroke()
  ctx.strokeStyle = '#cf2467'
  ctx.lineWidth = 5
  ctx.stroke()
  return true
}

export function open(root) {
  const servers = h('select', { 'aria-label': 'Local server' })
  const path = h('input', { value: '/', 'aria-label': 'Page path', placeholder: '/orders', autocomplete: 'off' })
  const compare = h('button', { className: 'btn go', disabled: true }, 'Compare')
  const note = h('p', { className: 'now', role: 'status' }, 'Looking for local servers…')
  const refresh = h('button', { onclick: load, className: 'now' }, 'Look again')
  const grid = h('div'), same = h('div'), summary = h('summary')
  const folded = h('details', { hidden: true }, summary, same)
  const form = h('form', { onsubmit: e => { e.preventDefault(); start() } }, servers, path, compare)
  root.replaceChildren(h('section', { className: 'branches' }, form, note, grid, folded, refresh))
  let rows = [], dirty = false
  async function load() {
    stop()
    rows = []
    dirty = true
    touch()
    try {
      const ports = (await call('port.list', {}, { soon: true })).filter(p => p.root && p.pid)
      form.hidden = !ports.length
      servers.replaceChildren(...ports.map(p => h('option', { value: p.pid + ':' + p.port }, line(p.branch || p.folder) + ' · ' + p.port + ' · ' + line(p.folder.split('/').at(-1)))))
      compare.disabled = !ports.length
      note.textContent = ports.length ? 'Use a read-only path. Each server gets a fresh browser visit, without your sign-in.' : 'No server is running. Start one in a Git worktree, then look again.'
    } catch (e) { note.textContent = line(e.message) }
  }
  load()
  const card = steady(r => [r.state, r.why, !!r.canvas].join(), r => {
    const name = line(r.branch)
    const agent = r.agent && /^(t3|codex|claude):/.test(r.agent)
    return h('article', { title: line(r.folder) },
      r.url ? h('button', { onclick: () => visit(r.url), title: 'Open ' + r.url }, h('b', {}, name), r.canvas) : h('b', {}, name),
      h('small', { className: r.why ? 'problem' : 'dim' }, r.why || r.state || 'Loading…'),
      agent && h('button', { onclick: () => show(r.agent) }, 'Agent'))
  })
  function draw() {
    if (!dirty) return
    dirty = false
    const matches = rows.filter(r => r.state === 'Same')
    keyed(grid, rows.filter(r => r.state !== 'Same'), r => r, card)
    folded.hidden = !matches.length
    summary.textContent = 'Same as main · ' + matches.length
    keyed(same, matches, r => r, card)
  }
  function stop() {
    if (!current) return
    unwatch(current.scope)
    current = null
    for (const r of rows) { delete r.pixels; r.state ||= 'Stopped' }
    dirty = true
    touch()
    note.textContent = 'Stopped. Compare again for fresh pictures.'
  }
  async function start() {
    if (!servers.value || document.hidden) return
    stop()
    rows = []
    dirty = true
    touch()
    const [pid, port] = servers.value.split(':').map(Number)
    const id = crypto.randomUUID(), scope = 'branch:' + id
    const jobs = []
    const scan = current = { scope, take(m) {
      if (m.rows) rows = m.rows
      else {
        const r = rows[m.index]
        jobs.push(paint(r, m).catch(() => { r.why = 'No picture' }))
      }
      dirty = true
      touch()
    } }
    async function paint(r, { picture, why }) {
      r.why = why
      if (!picture) return
      const image = await createImageBitmap(new Blob([Uint8Array.fromBase64(picture)], { type: 'image/jpeg' }))
      if (scan !== current) return image.close()
      r.canvas = h('canvas', { width: image.width, height: image.height })
      const ctx = r.canvas.getContext('2d')
      ctx.drawImage(image, 0, 0)
      image.close()
      if (!why) r.pixels = ctx.getImageData(0, 0, r.canvas.width, r.canvas.height).data
      const main = rows.find(r => r.branch === 'main')
      for (const item of rows) if (item.pixels && !item.state && main?.pixels)
        item.state = item === main ? 'Reference' : outline(item, main) ? 'Changed' : 'Same'
      dirty = true
      touch()
    }
    const route = path.value
    note.textContent = 'Loading ' + route + '…'
    try {
      await watch(scope)
      if (scan !== current) return
      await call('branch.compare', { id, pid, port, path: route })
      await Promise.all(jobs)
      if (scan !== current) return
      note.textContent = route + ' · ' + (rows.some(r => r.state === 'Reference') ? 'Pink outlines show changes in the first screen. Common clocks and IDs are masked.' : 'No picture of main to compare against.')
    } catch (e) {
      if (scan === current) note.textContent = line(e.message)
    } finally {
      if (scan === current) {
        for (const r of rows) { delete r.pixels; r.state ||= 'Not compared' }
        dirty = true
        touch()
        unwatch(scope)
        current = null
      }
    }
  }
  const hidden = () => document.hidden && stop()
  document.addEventListener('visibilitychange', hidden)
  return { draw, end() { stop(); document.removeEventListener('visibilitychange', hidden) } }
}
