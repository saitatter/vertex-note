-- SPDX-License-Identifier: AGPL-3.0-or-later

local function align(place)
	local elements = vertex.selection()
	if #elements < 2 then
		vertex.message("Select at least two elements")
		return
	end
	local all = elements[1].bounds
	all = { left = all.left, top = all.top, right = all.right, bottom = all.bottom }
	for _, element in elements do
		all.left = math.min(all.left, element.bounds.left)
		all.top = math.min(all.top, element.bounds.top)
		all.right = math.max(all.right, element.bounds.right)
		all.bottom = math.max(all.bottom, element.bounds.bottom)
	end
	for _, element in elements do
		vertex.move(element, place(all, element.bounds))
	end
	vertex.replace(elements)
end

local function distribute(from, to, axis)
	local elements = vertex.selection()
	if #elements < 3 then
		vertex.message("Select at least three elements")
		return
	end
	local order = table.clone(elements)
	table.sort(order, function(a, b)
		return a.bounds[from] < b.bounds[from]
	end)
	local first, last, used = order[1].bounds[from], -math.huge, 0
	for _, element in order do
		last = math.max(last, element.bounds[to])
		used += element.bounds[to] - element.bounds[from]
	end
	local gap = (last - first - used) / (#order - 1)
	local at = first
	for _, element in order do
		local offset = at - element.bounds[from]
		at += element.bounds[to] - element.bounds[from] + gap
		vertex.move(element, if axis == "x" then offset else 0, if axis == "y" then offset else 0)
	end
	vertex.replace(elements)
end

local commands = {
	{ "left", "Align left", function(all, own) return all.left - own.left, 0 end },
	{ "center", "Align centers horizontally", function(all, own) return (all.left + all.right - own.left - own.right) / 2, 0 end },
	{ "right", "Align right", function(all, own) return all.right - own.right, 0 end },
	{ "top", "Align top", function(all, own) return 0, all.top - own.top end },
	{ "middle", "Align centers vertically", function(all, own) return 0, (all.top + all.bottom - own.top - own.bottom) / 2 end },
	{ "bottom", "Align bottom", function(all, own) return 0, all.bottom - own.bottom end },
}
for _, command in commands do
	vertex.command({ id = command[1], label = command[2], run = function() align(command[3]) end })
end
vertex.command({ id = "distribute-x", label = "Distribute horizontally", run = function() distribute("left", "right", "x") end })
vertex.command({ id = "distribute-y", label = "Distribute vertically", run = function() distribute("top", "bottom", "y") end })
