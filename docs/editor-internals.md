# Editor internals

What this DLL relies on in RPGVXAce.exe, found by reading the running editor's memory. Addresses are for the Steam build with Workshop support; the `original` branch build has the same code 0x29820 bytes earlier. Field offsets are the same in both builds.

## Objects

The editor is an MFC 9 document/view app. The map view and the tile palette are views of one document.

| Object | Find it | Fields |
|---|---|---|
| Map view | `this` of OnDraw (0x4e9b10) | `+0x20` HWND, `+0x54` document, `+0xaf78` tile size on screen (32, 16, 8 or 4) |
| Document | `[view+0x54]` | `+0x2c` view list (CPtrList: `+0x30` head; node is next, prev, view), `+0x48` modified flag (BOOL) |
| Tile palette | the view in the document's view list whose vtable is 0x9010fc (`original`: 0x8c5e8c) | see below |

## Palette selection

The palette keeps the tiles the next click paints, its brush:

| Offset | Meaning |
|---|---|
| `+0x16e3ec` | brush width in tiles |
| `+0x16e3f0` | brush height in tiles |
| `+0x16e3f4` | tab of the selection: 0 A, 1 B, 2 C, 3 D, 4 E |
| `+0x16e3f8` | selection RECT in palette tiles, right and bottom exclusive; empty after a right click on the map |
| `+0x17489c` | nonzero in region mode |
| `+0x8c + layer * 0x7a120 + row * 0x3e8 + col * 2` | brush tile ID, u16, for map layers 0 to 2; 0xffff leaves that layer as it is |

Selecting tiles in the palette fills the brush (tabs B to E put the tile in layer 2 and 0xffff in layers 0 and 1). A right click on the map copies that map tile's three layers into the brush. The function that fills it from the palette is 0x4fb250 (`original`: 0x4d1a30).

## Mouse to map

The map view scrolls in screen pixels: map pixel = (client point + `GetScrollPos`) * 32 / tile size. Checked against the editor's own right-click pick at 1:1.

## Save

Save Project is `WM_COMMAND` 57603 (Ctrl+S). The editor's data lives in Ruby, and it saves through `RGSSEval`, in this order:

1. `$data_mapinfos[id].order = …`, `.expanded = …` for every map, then the open map's `scroll_x` and `scroll_y`
2. `$data_system.version_id = rand(99999999) + 1;`
3. `rpgvx_adjust1` to `rpgvx_adjust4`
4. `rpgvx_save`, which saves the database files
5. `save_data($data_maps[id], 'Data/Map%03d.rvdata2')` for each map changed since the last save
6. `$data_maps.delete(id)` for each other map

Painting tiles changes the map's Table directly, without Ruby. The editor's Ruby helpers, such as `rpgvx_load` and `rpgvx_save`, are one string in the exe, starting `def rm_iv`.
