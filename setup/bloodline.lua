-- The panel is a column at the right side of the workspace he is on, beside his windows and never over them. The key brings it
-- there and puts it away. While it is away it waits on a workspace that nothing shows.
local away = "special:bloodline"
bloodline = {}
-- Omarchy's helpers. Hyprland alone has none.
local o = o or {
  bind = function(keys, says, act) hl.bind(keys, act, { description = says }) end,
  window = function(class, rule)
    rule.match = { class = class }
    hl.window_rule(rule)
  end,
}

-- Chrome's Alt+A popup has a different class. A tiled question can have
-- keyboard focus behind other windows, where the user cannot read it.
o.window("^chrome-ID-.*$", { float = true, center = true })
o.window("^chrome-ID__.*$", { float = true, center = true })
-- A link from another app is a page to read beside what he does, so it takes its place among his windows.
o.window("^chrome-ID__little\\.html.*$", { float = false, group = "barred" })
o.window("^chrome-ID__wall\\.html.*$", { float = false })
o.window("^chrome-ID__task\\.html.*$", { size = { 480, 720 }, tag = "-omarchy-titlebar" })

-- An extension update can leave a New Tab in the old app window. Do not
-- close it (he may have used it since), but don't take it for the panel.
local function ours(window)
  return window and window.class:find("chrome-ID__task.html", 1, true) == 1 and window.title ~= "New Tab"
end
local function panel()
  local found
  for _, window in ipairs(hl.get_windows()) do
    if ours(window) and (not found or window.focus_history_id < found.focus_history_id) then found = window end
  end
  return found
end
local function named(window)
  return "address:" .. window.address
end

-- How wide he made it on each monitor, a line for each. A reload starts this file anew, and so does every change of the theme.
local kept = {}
pcall(function()
  for line in io.lines("KEPT_AT") do
    local wide, name = line:match("^(%d+) (.+)$")
    if name then kept[name] = tonumber(wide) end
  end
end)
local function screen(monitor)
  local name = (monitor.description or "") ~= "" and monitor.description or monitor.name
  return (name:gsub("%c", " "))
end
local function keep(monitor, width)
  kept[screen(monitor)] = math.floor(width)
  local file = io.open("KEPT_AT", "w")
  if not file then return end
  for name, wide in pairs(kept) do file:write(wide, " ", name, "\n") end
  file:close()
end
-- A small screen gets a narrower one, and his windows always keep more than half.
local function wide(monitor, width)
  return math.floor(math.max(360, math.min(kept[screen(monitor)] or math.min(480, width * 0.28), width * 0.45)))
end

-- Tiled, it would halve one of his windows and move the others. So the workspace gets a wider gap at its right side, his windows
-- keep their order, and they have their old sizes again when it goes. "r[3-3]" is workspace 3 under a name nobody else gives it.
local gap, at, set = nil, nil, nil
local function sides(name)
  local gaps = hl.get_config(name)
  return type(gaps) == "number" and { top = gaps, right = gaps, bottom = gaps, left = gaps } or gaps
end
local function place(window, x, y, width, height)
  hl.dispatch(hl.dsp.window.resize({ x = math.floor(width), y = math.floor(height), window = named(window) }))
  hl.dispatch(hl.dsp.window.move({ x = math.floor(x), y = math.floor(y), window = named(window) }))
end
-- No gap moves a window that floats. One that reaches under the column steps aside, and goes back if he left it there.
local aside = {}
local function step(space, left, edge)
  for _, window in ipairs(hl.get_windows()) do
    if window.at and window.size and window.workspace and window.workspace.id == space.id and window.floating and not window.pinned and not ours(window) and (window.fullscreen or 0) == 0 then
      local x, y, width = window.at.x, window.at.y, window.size.x
      if x + width > edge then
        local narrow = math.min(width, edge - left)
        aside[window.address] = { x, width, edge - narrow }
        place(window, edge - narrow, y, narrow, window.size.y)
      end
    end
  end
end
local function release()
  if gap then gap:set_enabled(false) end
  for _, window in ipairs(hl.get_windows()) do
    local was = aside[window.address]
    if was and window.floating and math.abs(window.at.x - was[3]) < 2 then place(window, was[1], window.at.y, was[2], window.size.y) end
  end
  aside = {}
  gap, at, set = nil, nil, nil
end
local function settle()
  local window = panel()
  local space = window and window.workspace
  if not space or space.special or not window.floating then return release() end
  if (window.fullscreen or 0) ~= 0 then return end
  local monitor, gaps, border = space.monitor, sides("general.gaps_out"), hl.get_config("general.border_size")
  if not monitor or not monitor.scale or monitor.scale <= 0 then return end
  local width, height = monitor.width / monitor.scale, monitor.height / monitor.scale
  if (monitor.transform or 0) % 2 == 1 then width, height = height, width end
  -- He may have made it wider or narrower since.
  if set and at and at:find("^" .. space.id .. ":" .. monitor.id .. ":") and math.abs(window.size.x - set) > 1 then
    keep(monitor, window.size.x)
  end
  local mine = wide(monitor, width)
  local here = space.id .. ":" .. monitor.id .. ":" .. mine
  local fresh = at ~= here
  if fresh then
    release()
    gap = hl.workspace_rule({
      workspace = "r[" .. space.id .. "-" .. space.id .. "]",
      gaps_out = { top = gaps.top, bottom = gaps.bottom, left = gaps.left, right = gaps.right + mine + 2 * border + sides("general.gaps_in").left * 2 },
    })
    at = here
  end
  set = mine
  local bars = monitor.reserved
  local x = monitor.x + width - bars.right - gaps.right - border - mine
  place(window, x, monitor.y + bars.top + gaps.top + border, mine, height - bars.top - bars.bottom - gaps.top - gaps.bottom - 2 * border)
  if fresh then step(space, monitor.x + bars.left + gaps.left + border, x - 2 * border - sides("general.gaps_in").left * 2) end
end
-- Beside a window that fills the screen there is no room.
local function shrink(window)
  if (window.fullscreen or 0) ~= 0 then hl.dispatch(hl.dsp.window.fullscreen({ mode = window.fullscreen == 1 and "maximized" or "fullscreen", action = "unset", window = named(window) })) end
end
-- A window is in its place only on the next loop of the compositor.
local function soon(f)
  hl.timer(f or settle, { type = "oneshot", timeout = 1 })
end

-- hl.get_active_workspace() is a special workspace while one is shown.
local function shown()
  return hl.get_active_monitor().active_workspace
end
local function bring(window, here)
  shrink(window)
  if not window.floating then hl.dispatch(hl.dsp.window.float({ action = "on", window = named(window) })) end
  for _, other in ipairs(hl.get_windows()) do
    if other.workspace and other.workspace.id == here.id then shrink(other) end
  end
  hl.dispatch(hl.dsp.window.move({ workspace = here.id, follow = false, window = named(window) }))
  soon(function()
    settle()
    hl.dispatch(hl.dsp.focus({ window = named(window) }))
  end)
end
-- Back to the window he used before the panel.
local function back(space, tiled)
  local last
  for _, other in ipairs(hl.get_windows()) do
    if other.workspace and other.workspace.id == space.id and not ours(other) and not (tiled and other.floating) and (not last or other.focus_history_id < last.focus_history_id) then last = other end
  end
  if last then hl.dispatch(hl.dsp.focus({ window = named(last) })) end
end
local asked = false
function bloodline.toggle()
  local window, here = panel(), shown()
  if not window then
    -- An update of the extension leaves an empty tab where the panel waited. Nobody has seen that one.
    for _, other in ipairs(hl.get_windows()) do
      if other.class:find("chrome-ID__task.html", 1, true) == 1 and other.workspace and other.workspace.name == away then
        hl.dispatch(hl.dsp.window.close({ window = named(other) }))
      end
    end
    asked = true
    return hl.exec_cmd("PROGRAM open")
  end
  if not window.workspace or window.workspace.id ~= here.id then return bring(window, here) end
  settle()
  if ours(hl.get_active_window()) then back(here) end
  for _, other in ipairs(hl.get_windows()) do
    if ours(other) and other.workspace and other.workspace.id == here.id then
      shrink(other)
      hl.dispatch(hl.dsp.window.move({ workspace = away, follow = false, window = named(other) }))
    end
  end
  soon()
end
-- The same, where it may be there already.
function bloodline.show()
  local window = panel()
  if not window or not window.workspace or window.workspace.id ~= shown().id then bloodline.toggle() end
end
-- Chrome can ask for the focus itself, as for a question he clicked. Hyprland would show the hidden workspace over everything.
hl.on("workspace.special_active", function(space)
  local window = space and space.name == away and panel()
  if window and window.workspace and window.workspace.name == away then soon(function() bring(window, shown()) end) end
end)
for _, event in ipairs({ "window.open", "window.close", "window.move_to_workspace", "window.update_state", "window.fullscreen" }) do
  hl.on(event, function(window)
    if ours(window) then soon() end
  end)
end
-- He pressed the key to write in it. Chrome's new window doesn't always get the keyboard by itself.
hl.on("window.open", function(window)
  if not asked or not ours(window) then return end
  asked = false
  soon(function() hl.dispatch(hl.dsp.focus({ window = named(window) })) end)
end)
-- Every link would halve a window again. So those of one workspace share a tile, with their names above it, and none is lost.
-- The group is locked, or the next terminal would open in it too.
local function link(window)
  return window.class:find("chrome-ID__little.html", 1, true) == 1
end
hl.on("window.open", function(window)
  if not link(window) then return end
  soon(function()
    local here, tile = window.workspace, nil
    if not here then return end
    for _, other in ipairs(hl.get_windows()) do
      if other.workspace and other.workspace.id == here.id then
        -- It would take the whole screen over from a window that fills it.
        shrink(other)
        if link(other) and other.address ~= window.address and not other.floating then tile = other end
      end
    end
    if tile and not window.floating then
      if not tile.group then hl.dispatch(hl.dsp.group.toggle({ window = named(tile) })) end
      -- Hyprland 0.57 turns the lock over, whichever action it is given.
      local turn = hl.dsp.group.lock({ window = named(tile) })
      if tile.group.locked then hl.dispatch(turn) end
      tile.group:add(window)
      if not tile.group.locked then hl.dispatch(turn) end
      hl.dispatch(hl.dsp.focus({ window = named(window) }))
    end
  end)
end)
for _, event in ipairs({ "monitor.layout_changed", "workspace.move_to_monitor" }) do
  hl.on(event, function() soon() end)
end
-- A bar that comes or goes leaves another height.
for _, event in ipairs({ "layer.opened", "layer.closed" }) do
  hl.on(event, function()
    if at then soon() end
  end)
end
-- Hyprland says nothing when a window gets another size. It happens with the mouse, or with Omarchy's keys for it.
local function resized()
  if at then soon() end
end
for _, button in ipairs({ "mouse:272", "mouse:273" }) do
  hl.bind(button, resized, { release = true, ignore_mods = true, non_consuming = true, transparent = true })
end
for _, keys in ipairs({ "SUPER + ", "SUPER + ALT + ", "SUPER + CTRL + " }) do
  for _, key in ipairs({ "code:20", "code:21" }) do hl.bind(keys .. key, resized, { non_consuming = true }) end
end
soon()
o.bind("SUPER + KEY", "Bloodline", bloodline.toggle)
-- Hyprland's own key for the window at the left looks only at floating windows from a floating one, and would stay in the panel.
-- Both run, this one last.
hl.bind("SUPER + LEFT", function()
  local window = hl.get_active_window()
  if ours(window) and window.floating then back(window.workspace, true) end
end)
o.bind("SUPER + ALT + SHIFT + KEY", "Agents at work", function() hl.exec_cmd("PROGRAM open agents") end)
o.bind("SUPER + ALT + KEY", "Save part of the screen to a task", function() hl.exec_cmd("PROGRAM screen") end)
-- Chrome gives an extension its keys only in windows with tabs. In a web app and in the window of a link they did nothing, so there
-- they are for the column. Everywhere else they stay what they are: Alt+B is "one word back" in a terminal.
local function bare()
  local window = hl.get_active_window()
  return window and window.class:find("chrome-", 1, true) == 1
end
hl.bind("ALT + B", function()
  if bare() then bloodline.toggle() end
end, { non_consuming = true })
hl.bind("ALT + K", function()
  if not bare() then return end
  local window, here = panel(), shown()
  if not window then return bloodline.toggle() end
  if not window.workspace or window.workspace.id ~= here.id then bring(window, here) else hl.dispatch(hl.dsp.focus({ window = named(window) })) end
  -- After the column has the keyboard, which is a loop later.
  soon(function() soon(function() hl.dispatch(hl.dsp.send_shortcut({ mods = "CTRL", key = "K", window = named(window) })) end) end)
end, { non_consuming = true })
