# VX Ace Parallax Mapper

Parallax mapping inside the RPG Maker VX Ace map editor. You pick tiles in the tileset palette and place them anywhere on the map, to the pixel. Saving the project draws them into images and adds those to the map as Victor Engine fog layers.

## Install

1. Download `vxace-parallax-mapper.zip` from [Releases](../../releases/latest) and extract it.
2. Run `install.cmd`.

The installer copies the Steam editor to `%LOCALAPPDATA%\Programs\RPGVXAce Parallax Mapper`, adds the DLL to that copy, and adds **RPG Maker VX Ace (Parallax Mapper)** to the Start menu. It never changes the Steam install.

To install by hand instead:

1. Copy the editor folder somewhere outside Steam.
2. In the copy, rename `RGSS301.dll` to `RGSS301_orig.dll`.
3. Put the `RGSS301.dll` from the release in the copy.

To uninstall, delete the copy and the Start menu shortcut.

The game needs Victor Engine's Basic Module and Fog and Overlay scripts to show the layers.

## Place tiles

1. Select tiles in the tileset palette, as you would to paint them.
2. Click the third toolbar button to place below the player, or the fourth to place above.
3. Click the map. The tiles go where the mouse is, and follow it until you release the button.
4. Save the project.

While a button is on, the map view works like this:

| Input | Does |
|-------|------|
| Click | places the selected tiles, their top left tile centered on the mouse |
| Shift+click | places them on the grid |
| Ctrl+click | picks the topmost placed tiles under the mouse, on the button's layer; drag to move them |
| Shift while dragging | keeps them on the grid |
| Arrows | move the picked tiles one pixel, or one tile with Shift |
| Delete | removes the picked tiles |
| Ctrl+Z, Ctrl+Y | undo, redo |
| Esc | drops the pick, or else turns the button off |
| Right click | copies a map tile to the palette, as usual |

Each block of tiles you place is a sprite. The sprites of map 13 are kept in `Data/Parallax013.rvdata2`. When you save the project, the editor also writes `Graphics/Fogs/Parallax013_Below.png` and `Graphics/Fogs/Parallax013_Above.png`, and adds a fog block for each image at the end of the map note:

```
<fog effect>
id: 4
name: "Parallax013_Below"
opacity: 255
move: 32
depth: 100
</fog effect>
```

Saving a map whose sprites changed replaces these blocks and images. A layer with no sprites gets neither, and its old image is deleted. Edit the sprites in the editor, not the images or the blocks.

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

- Autotiles, the tiles of A1 to A4, cannot be placed yet. Clicking with only autotiles selected beeps.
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
