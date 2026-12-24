# Plugins

Plugins of the Rust version are scripts in [Luau](https://luau.org), a dialect of Lua. Plugins of the C++ version do
not work with it. They are switched on under Plugins > Manage plugins, which also names the folder for more of them.

A plugin is a folder with two files. `plugin.toml` describes it:

```toml
name = "Frame"
api = 1                  # version of the interface
version = "1.0"          # optional, like everything below
author = "Somebody"
description = "Draws a frame around the page."
main = "main.luau"
```

`main.luau` runs when the application starts, and registers commands:

```lua
vertex.command({
	id = "frame",
	label = "Frame the page",
	keys = "mod-alt-f",
	run = function()
		local page = vertex.page()
		local right, bottom = page.width - 20, page.height - 20
		vertex.add({
			{
				kind = "stroke",
				color = "#3366cc",
				points = { { 20, 20 }, { right, 20 }, { right, bottom }, { 20, bottom }, { 20, 20 } },
			},
		})
	end,
})
```

Commands appear in the Plugins menu. Their ids for the settings are `plugin.<folder>.<id>`, for shortcuts and the
toolbar. Shortcuts of the application count more than those that a plugin suggests.

The plugins that come with the application are further examples: [crates/vertex-plugin/plugins](../crates/vertex-plugin/plugins).

## Interface

Coordinates are in points, from the top left corner of the page. Numbers of pages and vertices start at 1.

| Function | Meaning |
| --- | --- |
| `vertex.command({ id, label, keys, run })` | Adds a command, only while the script is loaded |
| `vertex.page()` | `index`, `count`, `width`, `height` of the current page, and `color` and `style` of plain paper |
| `vertex.elements(page)` | Visible elements of a page, by default of the current one |
| `vertex.selection()` | Selected elements |
| `vertex.move(element, x, y)` | Moves an element of a list, whatever its kind |
| `vertex.add(elements)` | Adds elements to the current page |
| `vertex.replace(elements)` | Replaces the selection |
| `vertex.delete()` | Deletes the selection |
| `vertex.add_page({ width, height, color, style, elements })` | Adds a page after the current one, everything is optional |
| `vertex.message(text)`, `print(value)` | Shows a message |
| `vertex.run(id)` | Runs a command of the application, except those for files, sound, plugins, and help |
| `vertex.ask({ title, fields, done })` | Asks for values. Fields have `id`, `label`, and `value`. `done` receives a table of texts by id |

Elements are tables. Changing one has no effect until it is passed to `vertex.replace` or `vertex.add`.

| Kind | Fields |
| --- | --- |
| all | `kind`, `bounds` (`left`, `top`, `right`, `bottom`, only for reading), `source` (keeps what the script does not know about) |
| `stroke` | `points`, `color`, `width`, `widths` (one for every segment), `tool` (`pen`, `highlighter`), `cap` (`round`, `butt`, `square`), `fill` (0 to 1), `dashes` |
| `text` | `text`, `x`, `y`, `font`, `size`, `color` |
| `geometry` | `vertices`, `edges` (pairs of vertices), `color`, `width`. Vertices of existing geometry can be moved, but not added or removed |
| `image`, `formula` | Can only be moved or deleted |

## Limits

Scripts work on a copy of the document, and everything they ask for happens after they succeeded, as a single step for
undoing. A script that fails, takes longer than 3 seconds, or needs more than 256 MB changes nothing. They have no
access to files, the network, or other programs, and `require` does not exist.
