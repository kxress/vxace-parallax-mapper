# VX Ace Parallax Mapper

Parallax mapping inside the RPG Maker VX Ace map editor. You pick tiles in the tileset palette and place them anywhere on the map, to the pixel. Saving the project draws them into images and adds those to the map as Victor Engine fog layers. In the maps you choose, it also marks the cells the placed tiles block with a region, which makes them block the player.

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

## Place tiles

1. Select tiles in the tileset palette, as you would to paint them.
2. Click the third toolbar button.
3. Click the map. The tiles go where the mouse is, and follow it until you release the button.
4. Save the project.

While the button is on, the map view works like this:

| Input | Does |
|-------|------|
| Click | places the selected tiles, their top left tile centered on the mouse |
| Shift+click | places them on the grid |
| Ctrl+click | picks the topmost placed tiles under the mouse, with the rest of their group; drag to move everything picked |
| Ctrl+drag where no tiles are placed | picks the placed tiles inside a rectangle |
| Alt+drag | picks the placed tiles inside the line you draw |
| Shift at the start of a pick | adds to the pick instead of replacing it |
| Ctrl+Shift+click on picked tiles | drops them from the pick, unless you drag |
| Shift while dragging | keeps the moved tiles on the grid |
| Arrows | move the picked tiles one pixel, or one tile with Shift |
| Ctrl+G | groups the picked tiles |
| Ctrl+Shift+G | takes the picked tiles out of their groups |
| Delete | removes the picked tiles |
| Ctrl+Z, Ctrl+Y | undo, redo |
| Esc | drops the pick, or else turns the button off |
| Right click | copies a map tile to the palette, as usual |

To place an object that doesn't fill a rectangle, leave tiles out of the selection. Select the rectangle around the object, click the button to the right of the palette's E tab, then click or drag over the tiles you don't want. They turn dark, with a red X. Click one again to put it back. The tiles stay out after you turn the button off. While it is on, you can still select other tiles by starting outside the current selection. A new selection has all its tiles. The editor's own drawing tools skip the left out tiles too, and leave the map as it was there.

Each block of tiles you place is a sprite. Tiles with the star in the tileset's passage settings go above the player, and the others below it, as when you paint them. So a tree whose top has the star and whose trunk doesn't is one sprite, with its top over the player and its trunk under. Where sprites overlap, the one whose bottom edge is lower on the map covers the other. With the same bottom edge, the one placed later is on top.

A rectangle or a line picks the sprites whose middle is inside it. The middle is the center of the bounding box of the tiles a sprite shows; tiles on a layer hidden with the first or second toolbar button don't count. Releasing Alt after drawing a line doesn't open the editor's menu bar.

A group is picked and moved as one. A rectangle or a line picks a group when the middle of all its tiles together is inside it. Ctrl+G puts the picked sprites in a new group, out of any group they were in. It needs two or more sprites that are not already all in one group. Groups are saved with the sprites; the game ignores them.

The sprites of map 13 are kept in `Data/Parallax013.rvdata2`. When you save the project, the editor also writes `Graphics/Fogs/Parallax013_Below.png` and `Graphics/Fogs/Parallax013_Above.png`, and adds a fog block for each image at the end of the map note:

```
<fog effect>
id: 4
name: "Parallax013_Below"
opacity: 255
move: 32
depth: 100
</fog effect>
```

Saving a map whose sprites changed replaces these blocks and images. It also replaces them after a change to the tileset's image names, or to the star or passage of a tile the sprites use. An edit to a tileset's image file doesn't count. To draw the layers again after one, move a sprite and move it back, then save. A layer with no tiles gets neither image nor block, and its old image is deleted. Edit the sprites in the editor, not the images or the blocks.

## Passage in game

The images only show the tiles. To make the placed tiles block the player in a map, add this tag to the map's note:

```
<integrated parallax>
```

Each time you save the project, the mapper then gives region 19 to the cells the placed tiles block. Region 19 is `BLOCK` in Neon Black's CP Terrain Tags script, which stops the player there. When a cell is free again, the next save gives it back the region it had before. `Data/Parallax013.rvdata2` keeps those regions. Region 19 that you painted by hand stays.

The mapper never adds the tag, and never changes a region in a map without it. Leave it out of maps whose regions you already painted by hand.

A placed tile blocks the cell its center is in, by its passage in the tileset:

- X blocks. A tile that blocks only some directions doesn't, because region 19 blocks them all.
- Tiles with the star don't count. Where placed tiles overlap, the topmost tile without the star decides, unless it is passable and covers less than half of its cell. So the empty corner of a tree leaves the trunk under it blocked.
- A blocked tile that lies at most 4 pixels from halfway between two cells blocks both. Halfway on both axes, it blocks four. Shift+click places on the grid, which avoids this.

Placed tiles never open a cell that the map's own tiles block. Their other settings, such as ladder, bush, counter, damage floor and terrain tag, do nothing in game.

Passage comes from the tileset chosen in the map's Map Properties. Two tilesets can share an image and have different settings. If placed tiles ignore the star or the X, check that you set them in that tileset.

The fourth toolbar button shows in red the cells that the placed tiles block, and those that the tiles you are placing would. In a map without the tag, it shows no cells and gives a message.

A change to the tileset reaches the regions of a map when you open that map and save. If you resize or shift a map in Map Properties, the placed tiles don't move with it.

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

| Key | Toolbar button | Shows or hides |
|-----|----------------|----------------|
| F2  | first          | layers below the player |
| F3  | second         | layers above the player |
| F4  |                | all layers |

## Limits

- Autotiles, the tiles of A1 to A4, can't be placed. They are for painting ground and walls on the grid; the mapper is for objects such as trees and bushes. Clicking with only autotiles selected beeps.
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
