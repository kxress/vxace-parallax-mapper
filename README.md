# VX Ace Parallax Mapper

Parallax mapping inside the RPG Maker VX Ace map editor. You pick tiles in the tileset palette and place them anywhere on the map, to the pixel. Saving the project draws them into images and adds those to the map as Victor Engine fog layers. It also marks the cells the placed tiles block with a region, which makes them block the player. You choose which maps use it; the others stay as they are.

It also shows fog layers in the editor, like [VX Ace Editor Parallax](https://github.com/kxress/vxace-editor-parallax). Use that plugin if you only want to see them. An editor copy can have only one of the two.

## Install

1. Download `vxace-parallax-mapper.zip` from [Releases](../../releases/latest) and extract it.
2. Run `install.cmd`.

The installer copies the Steam editor to `%LOCALAPPDATA%\Programs\RPGVXAce Parallax Mapper`, adds the DLL to that copy, and adds **RPG Maker VX Ace (Parallax Mapper)** to the Start menu. It never changes the Steam install.

To install by hand instead:

1. Copy the editor folder somewhere outside Steam.
2. In the copy, rename `RGSS301.dll` to `RGSS301_orig.dll`.
3. Put the `RGSS301.dll` from the release in the copy.

To uninstall, delete the copy and the Start menu shortcut.

The game needs Victor Engine's Basic Module and Fog and Overlay scripts to show the layers. For the placed tiles to block the player, it also needs Neon Black's CP Terrain Tags script, as [Passage in game](#passage-in-game) explains.

When you save a project, the editor copies its `RGSS301.dll` into the project's `System` folder, as it always does. The game can't run with the DLL from the release, so the DLL makes the editor copy `RGSS301_orig.dll` to `System/RGSS301.dll` instead.

## Use the mapper in a map

1. Open the map.
2. Click the tree on the toolbar, after the Map, Event and Region modes, or press F8.
3. In a map that doesn't use the mapper yet, it asks first. Click OK.

This turns on Parallax mode:

![The editor's menu bar and toolbar in Parallax mode](docs/toolbar.png)

Its tools take the place of the editor's drawing tools. To paint on the grid again, go back to Map mode with its button or F5.

OK adds the tag `<integrated parallax>` to the map's note. The mapper changes only maps with the tag. A map can also have fog layers you painted in an image editor: the mapper never changes or deletes their images, and at the same depth its objects show over them. **Stop Using in This Map...**, in the **Parallax** menu, takes the tag out again.

The **Parallax** menu lists every command with its key, and **How to Use...** has all of it on one page. In Parallax mode, the left end of the status bar shows key hints.

After the zoom buttons come four that show and hide the layers below the player, the layers above it, the blocked cells and the reference images. The first two work in every map, the last two only in a map that uses the mapper. The arrow after them opens the panel for the reference images.

## Place tiles

1. Select tiles in the tileset palette, as you would to paint them.
2. Click the map. The center of the tiles goes where the mouse is, and they follow it until you release the button. The fifth tool button, a square of nine points, chooses another point of the tiles, such as a corner. The choice lasts until the editor closes.
3. Save the project.

What one click places is an object. Parallax mode has these tools:

| Tool | Key | A click on the map |
|------|-----|--------------------|
| Place | P | places the tiles selected in the palette |
| Select | S | selects the object under the mouse; drag to move it, or drag from empty ground to select with a rectangle |
| Lasso | L, or Alt+drag with any tool | drag to draw a line around the objects to select |

Selecting tiles in the palette goes from Select or Lasso to Place.

| Input | Does |
|-------|------|
| Shift+click | adds an object to the selection, or takes it out |
| Ctrl+click | selects like Select, with any tool |
| Ctrl+A | selects all objects |
| Right click | opens a menu for the selection; with Place, copies a map tile to the palette, as usual |
| Arrows | move the selection one pixel, or one tile with Shift |
| Ctrl+G, Ctrl+Shift+G | group the selection, ungroup it |
| Delete | deletes the selection |
| Ctrl+Z, Ctrl+Y | undo, redo |
| Esc | deselects, or else goes to Select |
| G | turns **Snap to Grid** on or off, like the magnet button |
| Shift while placing or dragging | puts the tiles on the grid, or off it when **Snap to Grid** is on |
| B | shows or hides the blocked cells |
| R | shows or hides the [reference image](#trace-an-image) |

A blue outline shows what a click would select, and an orange frame goes around a group.

The arrow beside the palette's E tab chooses another tileset for new objects, and the palette has an orange frame then. You can place objects from it on any map. An object goes by the star and passage settings of the tileset it came from. The map keeps its own tileset: the palette goes back to it when you paint on the grid, and after a right click copies a map tile. In another tileset, tab A has only the tiles of A5.

To place an object that doesn't fill a rectangle, leave tiles out of the selection. Select the rectangle around the object, then right-click the tiles you don't want in the palette, or drag over them with the right button. Do it again to put them back. A new selection has all its tiles. The editor's own drawing tools skip the left out tiles too, and leave the map as it was there.

Tiles with the star in the tileset's passage settings go above the player, and the others below it, as when you paint them. So a tree whose top has the star and whose trunk doesn't is one object, with its top over the player and its trunk under. Where objects overlap, the one whose bottom edge is lower on the map covers the other. With the same bottom edge, the one placed later is on top.

A rectangle or a lasso selects the objects whose middle is inside it. The middle is the center of the bounding box of the tiles an object shows; tiles on a hidden layer don't count.

A group is selected and moved as one. A rectangle or a lasso selects it when the middle of all its tiles together is inside. Grouping needs two or more objects that are not already all in one group, and takes them out of any group they were in. The game ignores groups.

**Shift Map** (Ctrl+T) moves the objects and the reference images along with the map's tiles. What leaves the map at one side comes back at the other. An object on the edge isn't cut: it goes whole to the side where its center comes out, and a group goes as one. Fog images you painted in an image editor don't move, and a message says how far to move them.

The objects of map 13 are kept in `Data/Parallax013.rvdata2`. When you save the project, the editor also writes `Graphics/Fogs/Parallax013_Below.png` and `Graphics/Fogs/Parallax013_Above.png`, and adds a fog block for each image at the end of the map note:

```
<fog effect>
id: 98
name: "Parallax013_Below"
opacity: 255
move: 32
depth: 100
</fog effect>
```

Saving a map whose objects changed draws these images again. So does a save after a change to the tileset's image names, or to the star or passage of a tile the objects use. An edit to a tileset's image file doesn't count. To draw the layers again after one, move an object and move it back, then save. A layer with no tiles gets neither image nor block, and its old image is deleted. Edit the objects in the editor, not the images.

The mapper never changes the fog blocks you wrote. Once its own two blocks are in the note, it never moves or rewrites them, so you can move them and change their depth, opacity or blend. The editor's preview shows that, and saving keeps it. Their IDs are 98 and 99 in every map, or the next free ones if a fog of yours has those.

The Fog and Overlay script keeps fogs by ID. A fog stays on screen when the player goes to another map, until a fog with the same ID replaces it or `<no fog>` clears them all. In a map without the mapper that the player can enter from one with it, write `<no fog: 98, 99>` in the note to clear only these two.

## Undo and redo

The mapper replaces the editor's undo and puts a **Redo** button beside **Undo**. **Undo** takes back the last thing you did on the map, and **Redo** brings it back. That covers objects, reference images, tiles, shadows, regions, events and starting positions, with any tool, and also in maps without the tag. The status bar says what each step was.

Each map keeps its last 200 changes until you close the project. Saving does not clear them. The editor by itself keeps 16, can't redo, and forgets them when you save or open another map.

Undo and redo cover **Shift Map**. Changing a map's size can't be undone. After that, only the earlier changes to objects and reference images can be undone.

## Trace an image

A reference image shows over the map with every tool. Only the editor shows it. It is never in the map, the parallax or the packed game.

1. Click the picture button on the toolbar, then **Add image...**. It takes PNG, JPEG, BMP, GIF and TIFF. The image goes to the map's top left corner at its own size, where the game shows a parallax.
2. The small arrow beside the picture button opens the panel for the images. It is laid out like the layers of an image editor. The list has the topmost image first and shows five, and more scroll. Click an image, and the rest of the panel works on that one.
3. Choose a blend mode and drag the **Opacity** bar. The modes are Normal, Multiply, Screen and Overlay. Multiply hides the white paper of a drawing, and Screen a black background.
4. Place the image with the buttons under the list. Six align it with an edge or the middle of the map. Each moves it in one direction only, and the map scrolls to show it. **Cover map** makes the image large enough for the whole map. It keeps its shape, so some of it can be outside. **Original size** puts it back at the top left corner at its own size.
5. **Move or resize** closes the panel. Drag the image on the map to move it, or one of its corners to resize it, until you press Esc or choose another tool.

Once the map has an image, the picture button, or the R key, shows and hides the images. The red cross at the right end of the buttons, or the Del key, removes the selected one.

A map can have more than one image. Each map remembers its own, in the project's `.references` folder, which holds copies. The dot keeps the folder out of what **Compress Game Data** packs.

## Passage in game

The images only show the tiles. In a map with the tag, each save also gives region 19 to the cells the objects block. Region 19 is `BLOCK` in Neon Black's CP Terrain Tags script, which stops the player there. Regions change when you save, not while you move objects.

When a cell is free again, the next save gives it back the region you painted there, which `Data/Parallax013.rvdata2` keeps. That includes a region you paint over the mapper's 19: the next save sets 19 again, and your region comes back when the cell is free. Region 19 that you painted by hand stays.

To let the player through where an object blocks, paint the cell in Region mode with the white tile with a blue ring, after region 63. The mapper never gives that cell region 19. Painting the gray tile, which erases regions, or any other region over it takes this back, and objects can block the cell again. The map's file has no region for the cell; `Data/Parallax013.rvdata2` lists it. Only maps with the tag have this tile.

In a map without the tag, the mapper never changes a region.

A placed tile blocks the cell its center is in, by its passage in the tileset:

- X blocks. A tile that blocks only some directions doesn't, because region 19 blocks them all.
- Tiles with the star don't count. Where placed tiles overlap, the topmost tile without the star decides, unless it is passable and covers less than half of its cell. So the empty corner of a tree leaves the trunk under it blocked.
- A blocked tile that lies at most 4 pixels from halfway between two cells blocks both. Halfway on both axes, it blocks four. Shift+click places on the grid, which avoids this.

Placed tiles never open a cell that the map's own tiles block. Their other settings, such as ladder, bush, counter, damage floor and terrain tag, do nothing in game.

Passage comes from the tileset the object came from, which is the one in the map's Map Properties unless you chose another. Two tilesets can share an image and have different settings. If placed tiles ignore the star or the X, check that you set them in that tileset.

The B key, or the button with the red sign, shows in red the cells that the objects block, and those that the tiles you are placing would.

A change to the tileset reaches the regions of a map when you open that map and save. If you change a map's size in Map Properties, the placed tiles stay where they are.

## Show other fog layers

The editor also draws the other `<fog effect>` blocks in the map note, such as layers painted in an image editor:

```
<fog effect>
id: 1
name: "GroundBL"
opacity: 255
move: 32
depth: 100
</fog effect>
```

`name` is a PNG in `Graphics/Fogs`. Layers at depth 100 or less are below the player; deeper ones are above. Changes to the note or the images show up within a second.

| Key | Button | Shows or hides |
|-----|--------|----------------|
| F2  | first after the zooms | layers below the player |
| F3  | second after the zooms | layers above the player |
| F4  |        | all layers |

## Limits

- Autotiles, the tiles of A1 to A4, can't be placed. They are for painting ground and walls on the grid; the mapper is for objects such as trees and bushes. The palette darkens them while Place is on.
- Only fog layers with `move: 32` and `zoom: 100` are drawn, the ones fixed to the map. A layer that scrolls at its own speed has no fixed place in the editor.
- Opacity and blend are drawn; hue and tone are not.
- Images must be PNG.
- The DLL works with both Steam builds of the editor: the default branch, with Workshop support, and the `original` branch. On any other build it leaves the editor as it is.
- The copy shares its settings, such as window layout and recent projects, with the Steam editor.

## Build

```
rustup target add i686-pc-windows-msvc
cargo build --release
pwsh tools/install.ps1 -Target <editor copy>
```

## License

[MIT](LICENSE). Not affiliated with Gotcha Gotcha Games, Kadokawa or Enterbrain. The release contains only this DLL; the editor's own `RGSS301.dll` comes from your copy of RPG Maker VX Ace.
