// The panel as a column at the right side of the screen, beside his windows. GNOME gives room only to parts of its own shell, so
// this is one: a clear strip that counts as a bar, and the panel's window over it. GNOME catches a mistake in here and goes on. It
// doesn't survive a window that is moved while it draws a frame, so what a signal starts waits in `soon` until it is done.
import Gio from 'gi://Gio'
import GLib from 'gi://GLib'
import Meta from 'gi://Meta'
import Shell from 'gi://Shell'
import St from 'gi://St'
import * as Main from 'resource:///org/gnome/shell/ui/main.js'
import { Extension } from 'resource:///org/gnome/shell/extensions/extension.js'

const PANEL = 'chrome-ID__task.html'
const KEPT = 'KEPT_AT'
const BUS = '<node><interface name="io.bloodline.Dock"><method name="Toggle"/><method name="Show"/></interface></node>'

const maximized = w => w.is_maximized?.() ?? w.get_maximized() !== 0
// Since GNOME 49 these take no flags.
const flags = Meta.MaximizeFlags ? [Meta.MaximizeFlags.BOTH] : []

export default class extends Extension {
  enable() {
    this.aside = new Map()
    this.signals = []
    this.on(global.display, 'accelerator-activated', (_, action) => action === this.key && this.Toggle())
    this.on(Main.layoutManager, 'monitors-changed', () => this.soon(() => this.window && this.show()))
    this.key = global.display.grab_accelerator('<Super>KEY', Meta.KeyBindingFlags.NONE)
    if (this.key !== Meta.KeyBindingAction.NONE) Main.wm.allowKeybinding(Meta.external_binding_name_for_action(this.key), Shell.ActionMode.ALL)
    this.bus = Gio.DBusExportedObject.wrapJSObject(BUS, this)
    this.bus.export(Gio.DBus.session, '/io/bloodline/Dock')
  }
  disable() {
    if (this.later) GLib.source_remove(this.later)
    this.later = 0
    this.release()
    if (this.filling) GLib.source_remove(this.filling)
    this.filling = 0
    for (const [from, id] of this.signals) from.disconnect(id)
    if (this.key) global.display.ungrab_accelerator(this.key)
    this.bus.unexport()
    this.signals = this.key = this.bus = null
  }
  on(from, name, f) {
    this.signals.push([from, from.connect(name, f)])
  }
  soon(f) {
    if (this.later) GLib.source_remove(this.later)
    this.later = GLib.idle_add(GLib.PRIORITY_DEFAULT_IDLE, () => {
      this.later = 0
      f()
      return GLib.SOURCE_REMOVE
    })
  }
  find() {
    return global.display.list_all_windows().find(w => w.get_wm_class()?.startsWith(PANEL) && w.title !== 'New Tab')
  }
  here() {
    return global.display.focus_window?.get_monitor() ?? global.display.get_current_monitor()
  }
  Show() {
    if (!this.window) this.Toggle()
  }
  Toggle() {
    const window = this.find()
    const here = this.here()
    if (this.window && window === this.window && !window.minimized && window.get_monitor() === here) {
      this.release()
      return window.minimize()
    }
    if (window) return this.show(window, here)
    // It is there some moments after Chrome was asked.
    this.wait ??= global.display.connect('window-created', (_, w) => {
      const first = w.get_compositor_private()?.connect('first-frame', actor => {
        actor.disconnect(first)
        this.soon(() => this.wait && this.find() === w && this.show(w, here))
      })
    })
    Gio.Subprocess.new(['PROGRAM', 'open'], Gio.SubprocessFlags.NONE)
  }
  // One line for each screen: the width, and its name.
  widths() {
    try {
      const text = new TextDecoder().decode(GLib.file_get_contents(KEPT)[1])
      return new Map(text.split('\n').filter(Boolean).map(line => [line.slice(line.indexOf(' ') + 1), parseInt(line)]))
    } catch {
      return new Map()
    }
  }
  name(monitor) {
    const at = global.backend.get_monitor_manager().get_monitors?.().find(m => global.backend.get_monitor_manager().get_monitor_for_connector(m.get_connector()) === monitor)
    return at ? [at.get_vendor(), at.get_product(), at.get_serial()].filter(Boolean).join(' ') || at.get_connector() : `screen ${monitor}`
  }
  show(window = this.window, monitor = this.monitor) {
    const screen = Main.layoutManager.monitors[monitor] ?? Main.layoutManager.primaryMonitor
    const called = window !== this.window || monitor !== this.monitor
    this.release()
    this.window = window
    this.monitor = screen.index
    const kept = this.widths().get(this.name(screen.index))
    // A small screen gets a narrower one, and his windows always keep more than half.
    const wide = this.wide = Math.floor(Math.max(360, Math.min(kept ?? Math.min(480, screen.width * 0.28), screen.width * 0.45)))
    const space = global.workspace_manager.get_active_workspace()
    const area = space.get_work_area_for_monitor(screen.index)
    // One line high: GNOME gives the room at that whole side all the same, and wants 75 points of each window outside the strip itself.
    this.strip = new St.Widget({ x: screen.x + screen.width - wide, y: screen.y + Math.floor(screen.height / 2), width: wide, height: 1, reactive: false })
    Main.layoutManager.addChrome(this.strip, { affectsStruts: true })
    this.fill()
    window.unminimize()
    window.unmake_fullscreen()
    if (maximized(window)) window.unmaximize(...flags)
    window.stick()
    this.mine = [
      [window, window.connect('unmanaged', () => this.soon(() => this.window === window && this.release(true)))],
      [global.display, global.display.connect('grab-op-begin', (_, w) => { this.held = w === window })],
      [global.display, global.display.connect('grab-op-end', (_, w) => {
        this.held = false
        if (w === window) this.soon(() => this.window === window && this.moved())
      })],
    ]
    const x = screen.x + screen.width - wide
    const his = space.list_windows().filter(w => w !== window && !w.minimized && w.get_monitor() === screen.index && w.window_type === Meta.WindowType.NORMAL)
    // While its window opens Chrome may ignore the size, or take its own once more, and nothing says so. GNOME doesn't send the same
    // size twice, so another goes between. It ends when the panel has stood in its place three times in a row.
    let [asked, stood, tries] = [0, 0, 20]
    const place = () => {
      const at = window.get_frame_rect()
      if (at.x === x && at.width === wide) return ++stood < 3
      stood = 0
      asked = asked === wide ? wide - 1 : wide
      window.move_resize_frame(true, x, area.y, asked, area.height)
      return true
    }
    place()
    this.placing = GLib.timeout_add(GLib.PRIORITY_DEFAULT, 60, () => {
      if (!this.held && place() && tries--) return GLib.SOURCE_CONTINUE
      this.placing = 0
      return GLib.SOURCE_REMOVE
    })
    // A bar moves only windows that fill the screen. One that reaches under the panel steps aside.
    for (const w of his) {
      if (w.is_fullscreen()) w.unmake_fullscreen()
      const at = w.get_frame_rect()
      if (at.x + at.width <= x || !w.allows_move() || maximized(w)) continue
      const narrow = Math.min(at.width, x - area.x)
      this.aside.set(w, [at.x, at.width, x - narrow])
      w.move_resize_frame(true, x - narrow, at.y, narrow, at.height)
    }
    if (called) window.activate(global.get_current_time())
  }
  moved() {
    const { width } = this.window.get_frame_rect()
    if (Math.abs(width - this.wide) > 1) {
      const all = this.widths().set(this.name(this.monitor), width)
      GLib.mkdir_with_parents(GLib.path_get_dirname(KEPT), 0o700)
      GLib.file_set_contents(KEPT, [...all].map(([name, wide]) => `${wide} ${name}\n`).join(''))
    }
    this.show()
  }
  /** Now and then GNOME 46 forgets to give a window that fills the screen its new size when the room has changed. */
  fill() {
    if (this.filling) GLib.source_remove(this.filling)
    this.filling = GLib.timeout_add(GLib.PRIORITY_DEFAULT, 400, () => {
      this.filling = 0
      for (const w of global.display.list_all_windows()) {
        if (!maximized(w) || w.minimized || w.is_fullscreen()) continue
        const [at, room] = [w.get_frame_rect(), w.get_work_area_current_monitor()]
        if (at.width === room.width || at.x !== room.x || at.height !== room.height) continue
        w.unmaximize(...flags)
        w.maximize(...flags)
      }
      return GLib.SOURCE_REMOVE
    })
  }
  /** Gives the room back. `gone`: his closing the window is why. */
  release(gone) {
    for (const [from, id] of this.mine ?? []) if (!gone || from !== this.window) from.disconnect(id)
    this.mine = []
    if (this.placing) GLib.source_remove(this.placing)
    this.placing = 0
    if (this.wait) global.display.disconnect(this.wait)
    this.wait = null
    if (this.strip) {
      Main.layoutManager.removeChrome(this.strip)
      this.strip.destroy()
      this.fill()
    }
    this.strip = null
    const open = new Set(global.display.list_all_windows())
    for (const [w, [x, width, was]] of this.aside) {
      if (!open.has(w)) continue
      const at = w.get_frame_rect()
      // Unless he moved it since.
      if (Math.abs(at.x - was) < 2) w.move_resize_frame(true, x, at.y, width, at.height)
    }
    this.aside.clear()
    if (this.window && !gone) this.window.unstick()
    this.window = null
  }
}
