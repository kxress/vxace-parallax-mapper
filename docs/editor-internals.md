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
| `+0x17487c` | tab the palette shows, numbered like the selection's |
| `+0x17489c` | nonzero in region mode |
| `+0x8c + layer * 0x7a120 + row * 0x3e8 + col * 2` | brush tile ID, u16, for map layers 0 to 2; 0xffff leaves that layer as it is |

Selecting tiles in the palette fills the brush (tabs B to E put the tile in layer 2 and 0xffff in layers 0 and 1). Switching tabs changes neither the selection nor the brush. The DLL leaves a tile out of the selection by writing 0xffff to all three of its brush layers. The editor's drawing tools also skip such tiles. A right click on the map copies that map tile's three layers into the brush. The function that fills it from the palette is 0x4fb250 (`original`: 0x4d1a30).

## Mouse to map

The map view scrolls in screen pixels: map pixel = (client point + `GetScrollPos`) * 32 / tile size. Checked against the editor's own right-click pick at 1:1.

## Window and commands

The editor's menus, toolbar and keys send `WM_COMMAND` to the main window: 6012 to 6014 for the Map, Event and Region modes, 6021 to 6025 for the drawing tools, 57643 for Undo and 57632 for Delete.

How a button looks comes from handlers in MFC message maps, in the exe's `.rdata`. An entry is six numbers: `WM_COMMAND`, -1 (`CN_UPDATE_COMMAND_UI`), the first and the last command, 0x41 and the handler. The five drawing tools share one. The DLL puts its own functions there, which light Undo and Delete for objects and keep the drawing tools dark while one of its tools is on. A handler gets a `CCmdUI`, whose vtable starts with `Enable` and `SetCheck`.

The status bar has four panes: one at the left that the editor never writes in, the map's name and size, and the coordinates and the name of the event in Event mode. `WM_SETTEXT` to the status bar sets the first. The editor clears it when a menu closes.

While the user drags in the palette, the editor scrolls it on a timer, by where the real mouse is.

## Save

Save Project is `WM_COMMAND` 57603 (Ctrl+S). The editor's data lives in Ruby, and it saves through `RGSSEval`, in this order:

1. `$data_mapinfos[id].order = …`, `.expanded = …` for every map, then the open map's `scroll_x` and `scroll_y`
2. `$data_system.version_id = rand(99999999) + 1;`
3. `rpgvx_adjust1` to `rpgvx_adjust4`
4. `rpgvx_save`, which saves the database files
5. `save_data($data_maps[id], 'Data/Map%03d.rvdata2')` for each map changed since the last save
6. `$data_maps.delete(id)` for each other map

Painting tiles changes the map's Table directly, without Ruby. A change that Ruby makes in the same Table shows in the editor on the next paint. Saving empties the editor's undo history. The high byte of layer 3 is the cell's region, and the low bits are the shadow. The editor's Ruby helpers, such as `rpgvx_load` and `rpgvx_save`, are one string in the exe, starting `def rm_iv`.

The DLL reads Tables, such as a tileset's flags, by asking Ruby for `table._dump(0).unpack('H*')[0]`, and writes one with `Table._load([hex].pack('H*'))`. A dump is five 32-bit integers (number of dimensions, x, y and z sizes, element count), then the elements as 16-bit integers, all little endian. Element (x, y, z) is at (z * ysize + y) * xsize + x.

## Compress Game Data

It makes a cabinet with everything in the project folder except `Game.rvproj2`, hidden files and folders whose names start with a dot. Hidden folders go in. With encryption, `Data` and `Graphics` go into `Game.rgss3a`.

## Runtime copy

Saving a project also copies the editor's `RGSS301.dll` into the project's `System` folder. The exe calls `SHFileOperationW` with `FO_COPY` and flags 0x14, from `<editor folder>\RGSS301.dll` to the relative path `System/RGSS301.dll`. With this DLL installed, the call copies the proxy, and the game then crashes loading `RGSS301_orig.dll`, which the `System` folder lacks. The DLL points the exe's import slots for `SHFileOperationW` and `CopyFileW` at its own functions, which copy `RGSS301_orig.dll` in place of the proxy. The Steam exe is wrapped by SteamStub, so its code is encrypted on disk, but its import table is plain.
