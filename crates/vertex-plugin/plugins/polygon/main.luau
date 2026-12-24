-- SPDX-License-Identifier: AGPL-3.0-or-later

local function add(sides, radius)
	local page = vertex.page()
	local vertices, edges = {}, {}
	for index = 1, sides do
		local angle = 2 * math.pi * (index - 1) / sides - math.pi / 2
		table.insert(vertices, {
			page.width / 2 + radius * math.cos(angle),
			page.height / 2 + radius * math.sin(angle),
		})
		table.insert(edges, { index, index % sides + 1 })
	end
	vertex.add({ { kind = "geometry", vertices = vertices, edges = edges } })
end

vertex.command({
	id = "add",
	label = "Regular polygon",
	run = function()
		vertex.ask({
			title = "Regular polygon",
			fields = {
				{ id = "sides", label = "Sides", value = "6" },
				{ id = "radius", label = "Radius in points", value = "100" },
			},
			done = function(values)
				local sides, radius = tonumber(values.sides), tonumber(values.radius)
				if not sides or sides < 3 or sides > 200 or sides % 1 ~= 0 then
					vertex.message("The number of sides has to be between 3 and 200")
				elseif not radius or radius <= 0 then
					vertex.message("The radius has to be larger than 0")
				else
					add(sides, radius)
				end
			end,
		})
	end,
})
