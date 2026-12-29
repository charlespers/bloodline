-- The small window. It lives on a special workspace of its own: the first press starts it, and later ones only show and hide it.
local ours = "special:bloodline"

-- Anything of the panel's floats. Its links open the same way.
o.window("^chrome-ID__.*$", { float = true, center = true })
o.window("^chrome-ID__task\\.html.*$", { workspace = ours, size = { 480, 720 } })

hl.on("workspace.created", function(ws)
  if ws and ws.name == ours and ws.is_empty then
    hl.exec_cmd("PROGRAM open", { workspace = ours .. " silent" })
  end
end)
o.bind("SUPER + KEY", "Bloodline", hl.dsp.workspace.toggle_special("bloodline"))
