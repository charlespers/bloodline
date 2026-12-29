local ours = "special:bloodline"
-- Chrome's Alt+A popup has a different class. A tiled question can have
-- keyboard focus behind the floating task, where the user cannot read it.
o.window("^chrome-ID-.*$", { float = true, center = true })
o.window("^chrome-ID__.*$", { float = true, center = true })
o.window("^chrome-ID__task\\.html.*$", { workspace = ours, size = { 480, 720 } })
o.window("^chrome-ID__little\\.html.*$", { size = { 820, 620 } })

-- An extension update can leave a New Tab in the old app window. Do not
-- close it (he may have used it since), but don't let it take the key.
hl.on("workspace.special_active", function(ws)
  if not ws or ws.name ~= ours then return end
  -- A task opened directly also activates the workspace. Its window is
  -- listed only on the next compositor loop.
  hl.timer(function()
    if not ws.visible then return end
    for _, window in ipairs(hl.get_workspace_windows(ours)) do
      if window.class:find("chrome-ID__task.html", 1, true) and window.title ~= "New Tab" then return end
    end
    hl.exec_cmd("PROGRAM open", { workspace = ours .. " silent" })
  end, { type = "oneshot", timeout = 1 })
end)
o.bind("SUPER + KEY", "Bloodline", hl.dsp.workspace.toggle_special("bloodline"))
o.bind("SUPER + ALT + KEY", "Save part of the screen to a task", function() hl.exec_cmd("PROGRAM screen") end)
