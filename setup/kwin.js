// Runs in KWin while the panel is shown. `given` stands before it: see src/workspace/parts/desk/dock/kde.rs.
const say = (what, more) => callDBus('io.bloodline.Dock', '/', 'io.bloodline.Dock', 'said', JSON.stringify([what, more === undefined ? null : more]))
const isPanel = w => String(w.resourceClass).startsWith(given.panel) && w.caption !== 'New Tab'
const windows = () => workspace.stackingOrder
const room = screen => workspace.clientArea(KWin.MaximizeArea, screen, workspace.currentDesktop)

function show({ screen: name, wide, strip, called }) {
  const [panel, ...others] = windows().filter(isPanel).reverse()
  if (!panel) {
    say('shown', {})
    return workspace.windowAdded.connect(w => isPanel(w) && say('came'))
  }
  const screen = workspace.screens.find(s => s.name === name) || workspace.activeScreen
  const area = room(screen)
  // The area is without the strip once KWin has counted it.
  const right = screen.geometry.x + screen.geometry.width
  const end = right - (area.x + area.width) >= strip ? area.x + area.width + strip : area.x + area.width
  const edge = end - strip
  for (const other of others) other.minimized = true
  panel.minimized = false
  panel.fullScreen = false
  panel.setMaximize(false, false)
  panel.onAllDesktops = true
  // While its window opens Chrome may take its own size back. It ends when the panel has stood in its place three times in a row.
  let [stood, tries] = [0, 20]
  const place = () => {
    if (panel.resize || panel.move) return
    const at = panel.frameGeometry
    if (at.x === end - wide && at.width === wide) return ++stood < 3
    stood = 0
    // The same size isn't sent twice, so another goes between.
    panel.frameGeometry = { x: end - wide, y: area.y, width: tries % 2 ? wide - 1 : wide, height: area.height }
    return tries-- > 0
  }
  place()
  const again = new QTimer()
  again.interval = 60
  again.timeout.connect(() => place() || again.stop())
  again.start()
  // A bar moves only windows that fill the screen or touch its side. One that reaches under the panel steps aside.
  const aside = given.aside
  for (const w of windows()) {
    if (w === panel || !w.normalWindow || w.minimized || w.output !== screen || !(w.onAllDesktops || w.desktops.includes(workspace.currentDesktop))) continue
    if (w.fullScreen) w.fullScreen = false
    const { x, y, width, height } = w.frameGeometry
    if (x + width <= edge + 1) continue
    if (w.maximizeMode) continue
    const now = Math.min(width, edge - area.x)
    if (!aside.some(a => a[0] === String(w.internalId))) aside.push([String(w.internalId), x, width])
    w.frameGeometry = { x: edge - now, y, width: now, height }
  }
  if (called) workspace.activeWindow = panel
  panel.interactiveMoveResizeFinished.connect(() => (Math.abs(panel.frameGeometry.width - wide) > 1 ? say('wide', panel.frameGeometry.width) : say('moved')))
  panel.closed.connect(() => say('gone'))
  workspace.windowAdded.connect(w => isPanel(w) && say('came'))
  workspace.screensChanged.connect(() => say('moved'))
  say('shown', { aside })
}
function hide() {
  for (const w of windows()) if (isPanel(w)) w.minimized = true
  for (const [id, x, width] of given.aside) {
    const w = windows().find(w => String(w.internalId) === id)
    // Unless he moved it since.
    if (w && !w.maximizeMode && x > w.frameGeometry.x) w.frameGeometry = { x, y: w.frameGeometry.y, width, height: w.frameGeometry.height }
  }
  say('hidden')
}
if (given.act === 'screen') {
  const s = workspace.activeScreen
  const label = [s.manufacturer, s.model, s.serialNumber].filter(Boolean).join(' ')
  say('screen', [s.name, label || s.name, s.geometry.width])
} else given.act === 'show' ? show(given.more) : hide()
