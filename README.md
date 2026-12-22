# VX Ace Parallax Mapper

Parallax mapping inside the RPG Maker VX Ace map editor. You pick tiles in the tileset palette and place them anywhere on the map, to the pixel. Saving the project draws them into images and adds those to the map as Victor Engine fog layers. A short game script makes the placed tiles block the player as painted tiles would.

## Install

1. Download `vxace-parallax-mapper.zip` from [Releases](../../releases/latest) and extract it.
2. Run `install.cmd`.

The installer copies the Steam editor to `%LOCALAPPDATA%\Programs\RPGVXAce Parallax Mapper`, adds the DLL to that copy, and adds **RPG Maker VX Ace (Parallax Mapper)** to the Start menu. It never changes the Steam install.

To install by hand instead:

1. Copy the editor folder somewhere outside Steam.
2. In the copy, rename `RGSS301.dll` to `RGSS301_orig.dll`.
3. Put the `RGSS301.dll` from the release in the copy.

To uninstall, delete the copy and the Start menu shortcut.

The game needs Victor Engine's Basic Module and Fog and Overlay scripts to show the layers. For the placed tiles to block the player, it also needs `parallax_mapper.rb` from the release, as [Passage in game](#passage-in-game) explains.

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

Saving a map whose sprites changed replaces these blocks and images. It also replaces them after a change to the tileset's image names, or to the star of a tile the sprites use. A change to a tile's passage doesn't need them replaced, since the game reads passage from the tileset. An edit to a tileset's image file doesn't count. To draw the layers again after one, move a sprite and move it back, then save. A layer with no tiles gets neither image nor block, and its old image is deleted. Edit the sprites in the editor, not the images or the blocks.

## Passage in game

The images only show the tiles. For the tiles to block the player, open the script editor in each project and paste [`parallax_mapper.rb`](game/parallax_mapper.rb) in a new script below ▼ Materials. It needs no settings.

Saving also records which placed tiles cover each cell of map 13, in `Data/Parallax013.rvdata2`. A tile covers the cell its center is in. In game, the script puts those tiles on top of the map's own tiles in each cell. Passage, ladders, bushes, counters, damage floors and terrain tags then follow the tileset's settings for them.

The game decides a cell's passage by its topmost tile without the star. A cell with a tree trunk blocks as the trunk tile does. A cell with only a tree top, or with no placed tile, is left to the map's own tiles.

Placed tiles can overlap, so a passable tile that covers less than half of its cell doesn't decide, and the tile or map under it does. The empty corner of a tree leaves the trunk or the wall under it blocked. A tile that covers less than half of its cell still decides when it has a ladder, bush, counter, damage floor or terrain tag setting.

A tile that blocks every direction and lies at most 4 pixels from halfway between two cells blocks both cells. Halfway on both axes, it blocks four cells. Tiles that block only some directions, and all other settings, such as bush, ladder or terrain tag, count only for the cell the tile's center is in. Shift+click places on the grid, which avoids this.

The star and passage settings come from the tileset chosen in the map's Map Properties. Two tilesets can share an image and have different settings. If placed tiles ignore the star or the X, check that you set them in that tileset.

The fourth toolbar button shows the passage of the placed tiles:

| Cell | Shown |
|------|-------|
| blocks every direction | red |
| passable | blue |
| blocks some directions | a red bar on each blocked side |
| no placed tile, or only tiles that don't decide | nothing; the map's tiles decide |

The fourth button also shows the passage of the sprite you are placing, before you click.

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
