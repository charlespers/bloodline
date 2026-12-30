-- The panel is a column at the right side of the workspace he is on, beside his windows and never over them. The key brings it
-- there and puts it away. While it is away it waits on a workspace that nothing shows.
local away = "special:bloodline"
local wide = 480
bloodline = {}

-- Chrome's Alt+A popup has a different class. A tiled question can have
-- keyboard focus behind other windows, where the user cannot read it.
o.window("^chrome-ID-.*$", { float = true, center = true })
o.window("^chrome-ID__.*$", { float = true, center = true })
-- A link from another app is a page to read beside what he does, so it takes its place among his windows.
o.window("^chrome-ID__little\\.html.*$", { float = false, group = "barred" })
o.window("^chrome-ID__task\\.html.*$", { size = { wide, 720 }, tag = "-omarchy-titlebar" })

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

-- Tiled, it would halve one of his windows and move the others. So the workspace gets a wider gap at its right side, his windows
-- keep their order, and they have their old sizes again when it goes. "r[3-3]" is workspace 3 under a name nobody else gives it.
local gap, at = nil, nil
local function sides(name)
  local gaps = hl.get_config(name)
  return type(gaps) == "number" and { top = gaps, right = gaps, bottom = gaps, left = gaps } or gaps
end
local function release()
  if gap then gap:set_enabled(false) end
  gap, at = nil, nil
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
  local mine = math.floor(math.min(wide, width * 0.45))
  local place = space.id .. ":" .. mine
  if at ~= place then
    release()
    gap = hl.workspace_rule({
      workspace = "r[" .. space.id .. "-" .. space.id .. "]",
      gaps_out = { top = gaps.top, bottom = gaps.bottom, left = gaps.left, right = gaps.right + mine + 2 * border + sides("general.gaps_in").left * 2 },
    })
    at = place
  end
  local kept = monitor.reserved
  hl.dispatch(hl.dsp.window.resize({ x = mine, y = math.floor(height - kept.top - kept.bottom - gaps.top - gaps.bottom - 2 * border), window = named(window) }))
  hl.dispatch(hl.dsp.window.move({
    x = math.floor(monitor.x + width - kept.right - gaps.right - border - mine),
    y = math.floor(monitor.y + kept.top + gaps.top + border),
    window = named(window),
  }))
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
function bloodline.toggle()
  local window, here = panel(), shown()
  if not window then return hl.exec_cmd("PROGRAM open") end
  if not window.workspace or window.workspace.id ~= here.id then return bring(window, here) end
  -- He may have made it wider or narrower.
  if window.floating and (window.fullscreen or 0) == 0 then wide = window.size.x end
  if ours(hl.get_active_window()) then back(here) end
  for _, other in ipairs(hl.get_windows()) do
    if ours(other) and other.workspace and other.workspace.id == here.id then
      shrink(other)
      hl.dispatch(hl.dsp.window.move({ workspace = away, follow = false, window = named(other) }))
    end
  end
  soon()
end
-- Chrome can ask for the focus itself, as for a question he clicked. Hyprland would show the hidden workspace over everything.
hl.on("workspace.special_active", function(space)
  local window = space and space.name == away and panel()
  if window and window.workspace and window.workspace.name == away then soon(function() bring(window, shown()) end) end
end)
for _, event in ipairs({ "window.open", "window.close", "window.move_to_workspace" }) do
  hl.on(event, function(window)
    if ours(window) then soon() end
  end)
end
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
hl.on("monitor.layout_changed", function() soon() end)
soon()
o.bind("SUPER + KEY", "Bloodline", bloodline.toggle)
-- Hyprland's own key for the window at the left looks only at floating windows from a floating one, and would stay in the panel.
-- Both run, this one last.
hl.bind("SUPER + LEFT", function()
  local window = hl.get_active_window()
  if ours(window) and window.floating then back(window.workspace, true) end
end)
o.bind("SUPER + ALT + KEY", "Save part of the screen to a task", function() hl.exec_cmd("PROGRAM screen") end)
