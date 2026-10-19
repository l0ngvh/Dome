local sbar = require("sketchybar")

local workspace_names = { "0", "1", "2", "3", "4", "5", "6", "7", "8", "9" }

-- Colors from the Catppuccin Mocha palette.
local workspace_colors = {
	focused = { background = 0xffcba6f7, foreground = 0xff1e1e2e },
	visible = { background = 0xff45475a, foreground = 0xffcdd6f4 },
	occupied = { background = 0xff313244, foreground = 0xffbac2de },
}
local idle_border, hover_border = 0x66585b70, 0xffcdd6f4
local parked_foreground, popup_border = 0xfff9e2af, 0x66f9e2af

local workspace_style = {
	position = "left",
	drawing = false,
	padding_left = 4,
	padding_right = 4,
	label = { padding_left = 8, padding_right = 8 },
	background = {
		drawing = true,
		corner_radius = 5,
		height = 22,
		border_width = 1,
		border_color = idle_border,
	},
}
local parked_style = {
	position = "left",
	drawing = false,
	label = { string = "parked", color = parked_foreground, padding_left = 8, padding_right = 8 },
	padding_left = 4,
	padding_right = 4,
	background = {
		drawing = true,
		corner_radius = 5,
		height = 22,
		border_width = 1,
		border_color = popup_border,
	},
	popup = {
		align = "center",
		background = {
			drawing = true,
			color = 0xee1e1e2e,
			corner_radius = 5,
			border_width = 1,
			border_color = popup_border,
		},
	},
}
local heading_style = {
	drawing = false,
	label = { color = 0xff7f849c, padding_left = 8, padding_right = 8 },
	background = { drawing = false },
}
local entry_style = {
	drawing = false,
	label = { color = parked_foreground, padding_left = 24, padding_right = 8 },
	background = { drawing = false },
}

local workspace_items, parked_groups = {}, {}
local focus_workspace

local function percent_encode(value)
	return (value:gsub("[^%w%-%._~]", function(byte)
		return string.format("%%%02X", string.byte(byte))
	end))
end

local parked_item = sbar.add("item", "dome.parked", parked_style)
parked_item:subscribe("mouse.clicked", function()
	parked_item:set({ popup = { drawing = "toggle" } })
end)

local function workspace_item(monitor_name, workspace_name)
	local monitor_items = workspace_items[monitor_name]
	if monitor_items[workspace_name] then
		return monitor_items[workspace_name]
	end
	local item = sbar.add(
		"item",
		"dome.cell." .. percent_encode(monitor_name) .. ":" .. percent_encode(workspace_name),
		workspace_style
	)
	item:set({ label = { string = workspace_name } })
	item:subscribe("mouse.clicked", function()
		focus_workspace(monitor_name, workspace_name, false)
	end)
	item:subscribe("mouse.entered", function()
		item:set({ background = { border_color = hover_border } })
	end)
	item:subscribe("mouse.exited", function()
		item:set({ background = { border_color = idle_border } })
	end)
	monitor_items[workspace_name] = item
	return item
end

local function parked_group(monitor_name)
	local group = parked_groups[monitor_name]
	if not group then
		local heading = sbar.add("item", "dome.parked.heading." .. percent_encode(monitor_name), heading_style)
		heading:set({ label = { string = monitor_name } })
		group = { heading = heading, entries = {} }
		parked_groups[monitor_name] = group
	end
	return group
end

local function parked_entry(monitor_name, workspace_name, group)
	local item = group.entries[workspace_name]
	if not item then
		item = sbar.add(
			"item",
			"dome.parked.entry." .. percent_encode(monitor_name) .. ":" .. percent_encode(workspace_name),
			entry_style
		)
		item:set({ label = { string = workspace_name } })
		item:subscribe("mouse.clicked", function()
			focus_workspace(monitor_name, workspace_name, true)
		end)
		group.entries[workspace_name] = item
	end
	return item
end

local function paint_attached(workspace, displays)
	local item = workspace_item(workspace.monitor, workspace.name)
	for _, display in ipairs(displays) do
		if workspace.cg_display_id and display.DirectDisplayID == workspace.cg_display_id then
			local colors = workspace_colors.occupied
			if workspace.is_focused then
				colors = workspace_colors.focused
			elseif workspace.is_visible then
				colors = workspace_colors.visible
			end
			item:set({
				drawing = true,
				display = display["arrangement-id"],
				background = { color = colors.background },
				label = { color = colors.foreground },
			})
			return item
		end
	end
end

local function paint_parked(monitor_name, workspaces, present)
	local group = parked_group(monitor_name)
	-- Reassigning the popup position keeps newly added entries under their heading.
	group.heading:set({ drawing = true, position = "popup.dome.parked" })
	present[group.heading] = true
	for _, workspace in ipairs(workspaces) do
		local item = parked_entry(monitor_name, workspace.name, group)
		item:set({ drawing = true, position = "popup.dome.parked" })
		present[item] = true
	end
end

local function hide_absent(present)
	for _, monitor_items in pairs(workspace_items) do
		for _, item in pairs(monitor_items) do
			if not present[item] then
				item:set({ drawing = false })
			end
		end
	end
	for _, group in pairs(parked_groups) do
		if not present[group.heading] then
			group.heading:set({ drawing = false })
		end
		for _, item in pairs(group.entries) do
			if not present[item] then
				item:set({ drawing = false })
			end
		end
	end
end

local function paint(workspaces, displays)
	-- SketchyBar appends new items, so reserve configured names before discovered ones.
	for _, workspace in ipairs(workspaces) do
		if workspace.state == "attached" and not workspace_items[workspace.monitor] then
			workspace_items[workspace.monitor] = {}
			for _, workspace_name in ipairs(workspace_names) do
				workspace_item(workspace.monitor, workspace_name)
			end
		end
	end

	local present = {}
	local origins, parked_workspaces = {}, {}
	for _, workspace in ipairs(workspaces) do
		if workspace.state == "attached" then
			local item = paint_attached(workspace, displays)
			if item then
				present[item] = true
			end
		elseif workspace.state == "parked" then
			if not parked_workspaces[workspace.monitor] then
				parked_workspaces[workspace.monitor] = {}
				origins[#origins + 1] = workspace.monitor
			end
			table.insert(parked_workspaces[workspace.monitor], workspace)
		end
	end

	table.sort(origins)
	for _, monitor_name in ipairs(origins) do
		paint_parked(monitor_name, parked_workspaces[monitor_name], present)
	end
	hide_absent(present)
	parked_item:set({ drawing = #origins > 0 })
	if #origins == 0 then
		parked_item:set({ popup = { drawing = false } })
	end
end

local query_running, pending_focus_count, focus_generation = false, 0, 0

local function shell_quote(value)
	return "'" .. value:gsub("'", "'\\''") .. "'"
end

local function is_list(value)
	-- SbarLua cannot distinguish an empty JSON object from an empty array.
	return type(value) == "table" and (next(value) == nil or type(value[1]) == "table")
end

local function refresh()
	if query_running or pending_focus_count > 0 then
		return
	end
	query_running = true
	local requested_focus_generation = focus_generation
	sbar.exec("dome query workspaces", function(workspaces, status)
		query_running = false
		if requested_focus_generation ~= focus_generation then
			refresh()
			return
		end
		if status ~= 0 or not is_list(workspaces) then
			return
		end
		local displays = sbar.query("displays")
		if is_list(displays) then
			paint(workspaces, displays)
		end
	end)
end

focus_workspace = function(monitor_name, workspace_name, from_popup)
	-- A pre-click query must not repaint after focus has changed.
	focus_generation = focus_generation + 1
	pending_focus_count = pending_focus_count + 1
	sbar.exec(
		"dome focus-workspace " .. shell_quote(workspace_name) .. " --monitor " .. shell_quote(monitor_name),
		function()
			pending_focus_count = pending_focus_count - 1
			if from_popup then
				parked_item:set({ popup = { drawing = false } })
			end
			refresh()
		end
	)
end

sbar.add("event", "dome_update")
local driver = sbar.add("item", "dome.driver", { drawing = false, update_freq = 1 })
driver:subscribe({ "routine", "forced", "dome_update" }, refresh)
refresh()
sbar.event_loop()
