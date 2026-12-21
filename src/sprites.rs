// The sprites placed on a map, with undo, and their file,
// Data/ParallaxNNN.rvdata2, which Ruby reads and writes with Marshal like
// the editor's own data:
//
//   {'version' => 1, 'sprites' => [{'layer' => 0, 'x' => 40, 'y' => 8,
//     'width' => 2, 'height' => 1, 'tiles' => [[0, 0, 5], [0, 0, 6]]}]}
//
// `layer` is 0 below the player and 1 above. x and y are the top left
// corner in map pixels. `tiles` holds the map layer 0 to 2 tile IDs of each
// tile, row by row.

use crate::tileset::{Tile, TILE};

const VERSION: i32 = 1;
/// How many changes undo keeps per map.
const UNDO_LIMIT: usize = 200;

#[derive(Clone, Debug, PartialEq)]
pub struct Sprite {
    pub layer: u8,
    pub x: i32,
    pub y: i32,
    /// Size in tiles.
    pub width: usize,
    pub height: usize,
    pub tiles: Vec<Tile>,
}

impl Sprite {
    /// The sprite's left, top, width and height in map pixels.
    pub fn rect(&self) -> (i32, i32, i32, i32) {
        (self.x, self.y, (self.width * TILE) as i32, (self.height * TILE) as i32)
    }
}

#[derive(Default)]
pub struct MapSprites {
    /// In drawing order.
    pub sprites: Vec<Sprite>,
    undo: Vec<Vec<Sprite>>,
    redo: Vec<Vec<Sprite>>,
    /// Changed since the last save.
    pub dirty: bool,
    /// Why the map's file could not be read. Changes are refused then, so
    /// that a save cannot replace the file with only the new sprites.
    pub error: Option<String>,
}

impl MapSprites {
    pub fn new(sprites: Vec<Sprite>) -> MapSprites {
        MapSprites { sprites, ..Default::default() }
    }

    /// Records the sprites as they are, to undo the change about to happen.
    pub fn change(&mut self) {
        self.undo.push(self.sprites.clone());
        if self.undo.len() > UNDO_LIMIT {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.dirty = true;
    }

    /// Undoes the last change. False when there is none.
    pub fn undo(&mut self) -> bool {
        let Some(sprites) = self.undo.pop() else { return false };
        self.redo.push(std::mem::replace(&mut self.sprites, sprites));
        self.dirty = true;
        true
    }

    /// Redoes the last change undone. False when there is none.
    pub fn redo(&mut self) -> bool {
        let Some(sprites) = self.redo.pop() else { return false };
        self.undo.push(std::mem::replace(&mut self.sprites, sprites));
        self.dirty = true;
        true
    }
}

/// The file of map `map_id`'s sprites, relative to the project folder.
pub fn file(map_id: i32) -> String {
    format!("Data/Parallax{map_id:03}.rvdata2")
}

/// A Ruby expression whose value is `parse`'s input for map `map_id`: the
/// sprites as text, or "!" and the error.
pub fn load_expr(map_id: i32) -> String {
    format!(
        "begin; f = '{}'; File.exist?(f) ? load_data(f)['sprites'].map {{ |s| ([s['layer'], s['x'], s['y'], s['width'], s['height']] + s['tiles'].flatten).join(',') }}.join(';') : ''; rescue Exception => e; '!' + e.message.to_s; end",
        file(map_id)
    )
}

/// Reads the text of `load_expr`: each sprite is its layer, x, y, width,
/// height and tile IDs, separated by commas, and sprites are separated by
/// semicolons.
pub fn parse(text: &str) -> Result<Vec<Sprite>, String> {
    if let Some(error) = text.strip_prefix('!') {
        return Err(error.to_string());
    }
    text.split(';')
        .filter(|s| !s.is_empty())
        .map(|s| {
            let numbers: Vec<i32> = s.split(',').map(|n| n.trim().parse::<i32>()).collect::<Result<_, _>>().map_err(|e| format!("{s:?}: {e}"))?;
            let [layer, x, y, width, height, ids @ ..] = numbers.as_slice() else {
                return Err(format!("{s:?}: too few numbers"));
            };
            let (width, height) = (*width as usize, *height as usize);
            if !(0..=1).contains(layer) || width == 0 || height == 0 || ids.len() != width * height * 3 {
                return Err(format!("{s:?}: not a sprite"));
            }
            let tiles = ids.chunks_exact(3).map(|t| [t[0] as u16, t[1] as u16, t[2] as u16]).collect();
            Ok(Sprite { layer: *layer as u8, x: *x, y: *y, width, height, tiles })
        })
        .collect()
}

/// Ruby code that saves `sprites` as map `map_id`'s file.
pub fn save_code(map_id: i32, sprites: &[Sprite]) -> String {
    let sprites: Vec<String> = sprites
        .iter()
        .map(|s| {
            let tiles: Vec<String> = s.tiles.iter().map(|t| format!("[{},{},{}]", t[0], t[1], t[2])).collect();
            format!(
                "{{'layer'=>{},'x'=>{},'y'=>{},'width'=>{},'height'=>{},'tiles'=>[{}]}}",
                s.layer,
                s.x,
                s.y,
                s.width,
                s.height,
                tiles.join(",")
            )
        })
        .collect();
    format!("save_data({{'version'=>{VERSION},'sprites'=>[{}]}}, '{}')", sprites.join(","), file(map_id))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sprite(x: i32) -> Sprite {
        Sprite { layer: 1, x, y: -3, width: 2, height: 1, tiles: vec![[0, 0, 5], [1536, 0, 6]] }
    }

    #[test]
    fn parses_what_the_load_expression_gives() {
        assert_eq!(parse(""), Ok(vec![]));
        assert_eq!(parse("1,40,-3,2,1,0,0,5,1536,0,6;1,41,-3,2,1,0,0,5,1536,0,6"), Ok(vec![sprite(40), sprite(41)]));
        assert!(parse("!No such file").is_err());
        assert!(parse("1,40,-3,2,1,0,0,5").is_err());
        assert!(parse("2,40,-3,1,1,0,0,5").is_err());
    }

    #[test]
    fn save_code_writes_the_documented_hash() {
        assert_eq!(
            save_code(7, &[sprite(40)]),
            "save_data({'version'=>1,'sprites'=>[{'layer'=>1,'x'=>40,'y'=>-3,'width'=>2,'height'=>1,'tiles'=>[[0,0,5],[1536,0,6]]}]}, 'Data/Parallax007.rvdata2')"
        );
    }

    #[test]
    fn undo_and_redo_step_through_changes() {
        let mut map = MapSprites::new(vec![sprite(0)]);
        map.change();
        map.sprites.push(sprite(1));
        map.change();
        map.sprites[0].x = 9;
        assert!(map.undo());
        assert_eq!(map.sprites, [sprite(0), sprite(1)]);
        assert!(map.undo());
        assert_eq!(map.sprites, [sprite(0)]);
        assert!(!map.undo());
        assert!(map.redo());
        assert_eq!(map.sprites, [sprite(0), sprite(1)]);
        map.change();
        assert!(!map.redo());
    }
}
