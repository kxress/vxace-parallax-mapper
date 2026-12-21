# VX Ace Parallax Mapper

Parallax mapping inside the RPG Maker VX Ace map editor: pick tiles in the tileset palette and place them on the map as freely positioned images, which the editor saves as Victor Engine fog layers.

Work in progress. It starts from [vxace-editor-parallax](https://github.com/kxress/vxace-editor-parallax), which shows the fog layers of a map note in the editor, and everything below describes that part.

## Install

1. Download `vxace-parallax-mapper.zip` from [Releases](../../releases/latest) and extract it.
2. Run `install.cmd`.

The installer copies the Steam editor to `%LOCALAPPDATA%\Programs\RPGVXAce Parallax`, adds the DLL to that copy, and adds **RPG Maker VX Ace (Parallax)** to the Start menu. It never changes the Steam install.

To install by hand instead:

1. Copy the editor folder somewhere outside Steam.
2. In the copy, rename `RGSS301.dll` to `RGSS301_orig.dll`.
3. Put the `RGSS301.dll` from the release in the copy.

To uninstall, delete the copy and the Start menu shortcut.

## Use

The editor draws each `<fog effect>` block in the map note:

```
<fog effect>
id: 1
name: "GroundBL"
opacity: 255
move: 32
depth: 100
</fog effect>
```

`name` is a PNG in `Graphics/Fogs`. Layers at depth 100 or less are below the player; deeper ones are above.

| Key | Toolbar button | Shows or hides |
|-----|----------------|----------------|
| F2  | first          | layers below the player |
| F3  | second         | layers above the player |
| F4  |                | all layers |

Changes to the note or the images show up within a second.

## Limits

- Only layers with `move: 32` and `zoom: 100` are drawn, the ones fixed to the map. A layer that scrolls at its own speed has no fixed place in the editor.
- Opacity and blend are drawn; hue and tone are not.
- Images must be PNG.
- Works with both Steam builds of the editor: the default branch, with Workshop support, and the `original` branch. On any other build it leaves the editor as it is.
- The copy shares its settings, such as window layout and recent projects, with the Steam editor.

## Build

```
rustup target add i686-pc-windows-msvc
cargo build --release
pwsh tools/install.ps1 -Target <editor copy>
```

## License

[MIT](LICENSE). Not affiliated with Gotcha Gotcha Games, Kadokawa or Enterbrain. The release contains only this DLL; the editor's own `RGSS301.dll` comes from your copy of RPG Maker VX Ace.
