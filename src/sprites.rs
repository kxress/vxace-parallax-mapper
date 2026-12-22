// The sprites placed on a map, with undo, and their file,
// Data/ParallaxNNN.rvdata2, which Ruby reads and writes with Marshal like
// the editor's own data:
//
//   {'version' => 7, 'signature' => '5f0c…', 'sprites' => [{'x' => 40,
//     'y' => 8, 'width' => 2, 'height' => 1, 'group' => 0,
//     'tileset' => 0,
//     'tiles' => [[0, 0, 5], [0, 0, 6]]}], 'regions' => {[1, 0] => 3}}
//
// x and y are the top left corner in map pixels. `group` is 0, or a number
// the sprite shares with the others of its group. `tileset` is 0 for the
// map's tileset, or the ID of the one the tiles are from. `tiles` holds the map
// layer 0 to 2 tile IDs of each tile, row by row. The signature tells
// whether the tileset changed since the save, see `signature`. `regions`
// has the map cells that the mapper gave the blocking region, each with the
// region the user painted there, see regions.rs. It can be nil.
//
// Version 6 files have no `tileset`. Files of versions 3 to 5 have tables for a game script in place of
// `regions`. Version 2 files have no groups. Version 1 files also had a
// `layer` for each sprite, which is now read from the tileset's flags.

use crate::passage::is_blocked;
use crate::regions::Marks;
use crate::tileset::{is_star, placeable, Info, Tile, TILE};
use std::collections::HashMap;

const VERSION: i32 = 7;
/// How many changes undo keeps per map.
const UNDO_LIMIT: usize = 200;

#[derive(Clone, Debug, PartialEq)]
pub struct Sprite {
    pub x: i32,
    pub y: i32,
    /// Size in tiles.
    pub width: usize,
    pub height: usize,
    /// 0, or the group the sprite is in. A group's sprites are selected and
    /// moved together.
    pub group: u32,
    /// 0 for the map's tileset, or the ID of the one the tiles are from.
    pub tileset: u32,
    pub tiles: Vec<Tile>,
}

impl Sprite {
    /// The sprite's left, top, width and height in map pixels.
    pub fn rect(&self) -> (i32, i32, i32, i32) {
        (self.x, self.y, (self.width * TILE) as i32, (self.height * TILE) as i32)
    }
}

/// The order sprites draw in, as indexes: by their bottom edge, so that a
/// sprite lower on the map covers the ones above it, as RPG Maker draws
/// characters. Of two with the same bottom edge, the later one covers the
/// other.
pub fn draw_order<'a>(sprites: impl IntoIterator<Item = &'a Sprite>) -> Vec<usize> {
    let bottoms: Vec<i32> = sprites.into_iter().map(|s| s.y + (s.height * TILE) as i32).collect();
    let mut order: Vec<usize> = (0..bottoms.len()).collect();
    order.sort_by_key(|&i| bottoms[i]);
    order
}

#[derive(Default)]
pub struct MapSprites {
    /// In the order they were placed.
    pub sprites: Vec<Sprite>,
    undo: Vec<Vec<Sprite>>,
    redo: Vec<Vec<Sprite>>,
    /// Changed since the last save.
    pub dirty: bool,
    /// The signature in the map's file, None when there is no file.
    pub signature: Option<String>,
    /// The cells the sprites block, as [x, y], as of the last save in this
    /// session, for as long as `signature` holds.
    pub blocked: Option<Vec<[usize; 2]>>,
    /// The cells the mapper blocked in the map's regions.
    pub marks: Marks,
    /// `marks` as they are in the map's file.
    pub saved_marks: Marks,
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

    /// The sprites before and after the change that `undo` took back last, or
    /// with `back` false, that `redo` brought back.
    pub fn last_step(&self, back: bool) -> (&[Sprite], &[Sprite]) {
        let other = if back { &self.redo } else { &self.undo }.last().map_or(&[][..], |s| s.as_slice());
        if back { (&self.sprites, other) } else { (other, &self.sprites) }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// A group number no sprite has.
    pub fn new_group(&self) -> u32 {
        self.sprites.iter().map(|s| s.group).max().unwrap_or(0) + 1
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

/// What the saved images and regions of `sprites` depend on besides the
/// sprites: the tilesets' images and which of the sprites' tiles have the
/// star or block. When it differs from the one in the file, saving draws them
/// again. Empty for no sprites. `tilesets` has every one the sprites use.
pub fn signature(sprites: &[Sprite], tilesets: &HashMap<u32, Info>) -> String {
    let mut ids: Vec<(u32, u16)> = sprites.iter().flat_map(|s| s.tiles.iter().flatten().map(|&id| (s.tileset, id))).filter(|&(_, id)| placeable(id)).collect();
    if ids.is_empty() {
        return String::new();
    }
    ids.sort_unstable();
    ids.dedup();
    // FNV-1a, 64 bits.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut add = |bytes: &[u8]| {
        for &b in bytes {
            hash = (hash ^ b as u64).wrapping_mul(0x0100_0000_01b3);
        }
    };
    // A file of an older version is saved again.
    add(&VERSION.to_le_bytes());
    let none = Info::default();
    let mut last = None;
    for (tileset, id) in ids {
        let info = tilesets.get(&tileset).unwrap_or(&none);
        if last.replace(tileset) != Some(tileset) {
            add(&tileset.to_le_bytes());
            add(info.names.join("|").as_bytes());
        }
        add(&id.to_le_bytes());
        add(&[is_star(&info.flags, id) as u8, is_blocked(&info.flags, id) as u8]);
    }
    format!("{hash:016x}")
}

/// A Ruby expression whose value is `parse`'s input for map `map_id`: the
/// signature, the sprites and the marks as text, or "!" and the error.
pub fn load_expr(map_id: i32) -> String {
    format!(
        "begin; f = '{}'; if File.exist?(f); d = load_data(f); d['signature'].to_s + '/' + d['sprites'].map {{ |s| ([s['x'], s['y'], s['width'], s['height'], s['group'].to_i, s['tileset'].to_i] + s['tiles'].flatten).join(',') }}.join(';') + '/' + (d['regions'] || {{}}).map {{ |c, r| (c + [r]).join(',') }}.join(';'); else; ''; end; rescue Exception => e; '!' + e.message.to_s; end",
        file(map_id)
    )
}

/// Reads the text of `load_expr`: the signature, a slash, then each sprite
/// as its x, y, width, height, group, tileset and tile IDs, separated by commas, with
/// sprites separated by semicolons. After another slash comes each marked
/// cell with the region painted there. Empty when there is no file.
pub fn parse(text: &str) -> Result<MapSprites, String> {
    if let Some(error) = text.strip_prefix('!') {
        return Err(error.to_string());
    }
    if text.is_empty() {
        return Ok(MapSprites::default());
    }
    let (signature, rest) = text.split_once('/').ok_or("no signature")?;
    let (list, cells) = rest.split_once('/').unwrap_or((rest, ""));
    let mut marks = Marks::new();
    for cell in cells.split(';').filter(|c| !c.is_empty()) {
        let numbers: Vec<i32> = cell.split(',').map(|n| n.parse()).collect::<Result<_, _>>().map_err(|e| format!("{cell:?}: {e}"))?;
        let [x, y, region] = numbers[..] else { return Err(format!("{cell:?}: not a cell and a region")) };
        marks.insert([x as usize, y as usize], region);
    }
    let sprites = list
        .split(';')
        .filter(|s| !s.is_empty())
        .map(|s| {
            let numbers: Vec<i32> = s.split(',').map(|n| n.trim().parse::<i32>()).collect::<Result<_, _>>().map_err(|e| format!("{s:?}: {e}"))?;
            let [x, y, width, height, group, tileset, ids @ ..] = numbers.as_slice() else {
                return Err(format!("{s:?}: too few numbers"));
            };
            let (width, height) = (*width as usize, *height as usize);
            if width == 0 || height == 0 || ids.len() != width * height * 3 {
                return Err(format!("{s:?}: not a sprite"));
            }
            let tiles = ids.chunks_exact(3).map(|t| [t[0] as u16, t[1] as u16, t[2] as u16]).collect();
            Ok(Sprite { x: *x, y: *y, width, height, group: *group as u32, tileset: *tileset as u32, tiles })
        })
        .collect::<Result<_, _>>()?;
    Ok(MapSprites { sprites, signature: Some(signature.to_string()), saved_marks: marks.clone(), marks, ..Default::default() })
}

/// Ruby code that saves `sprites` as map `map_id`'s file, with `signature`
/// and `marks`.
pub fn save_code(map_id: i32, sprites: &[Sprite], signature: &str, marks: &Marks) -> String {
    let sprites: Vec<String> = sprites
        .iter()
        .map(|s| {
            let tiles: Vec<String> = s.tiles.iter().map(|t| format!("[{},{},{}]", t[0], t[1], t[2])).collect();
            format!("{{'x'=>{},'y'=>{},'width'=>{},'height'=>{},'group'=>{},'tileset'=>{},'tiles'=>[{}]}}", s.x, s.y, s.width, s.height, s.group, s.tileset, tiles.join(","))
        })
        .collect();
    let regions: Vec<String> = marks.iter().map(|(cell, region)| format!("{cell:?}=>{region}")).collect();
    format!(
        "save_data({{'version'=>{VERSION},'signature'=>'{signature}','sprites'=>[{}],'regions'=>{{{}}}}}, '{}')",
        sprites.join(","),
        regions.join(","),
        file(map_id)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sprite(x: i32) -> Sprite {
        Sprite { x, y: -3, width: 2, height: 1, group: 0, tileset: 0, tiles: vec![[0, 0, 5], [1536, 0, 6]] }
    }

    #[test]
    fn parses_what_the_load_expression_gives() {
        let map = parse("").unwrap();
        assert_eq!((map.sprites, map.signature), (vec![], None));
        let map = parse("ab/40,-3,2,1,0,0,0,0,5,1536,0,6;41,-3,2,1,7,12,0,0,5,1536,0,6").unwrap();
        let grouped = Sprite { group: 7, tileset: 12, ..sprite(41) };
        assert_eq!((map.sprites, map.signature), (vec![sprite(40), grouped], Some("ab".into())));
        assert_eq!(parse("/").unwrap().signature, Some(String::new()));
        assert!(parse("!No such file").is_err());
        assert!(parse("/40,-3,2,1,0,0,0,0,5").is_err());
        assert!(parse("40,-3,1,1,0,0,0,0,5").is_err());
    }

    #[test]
    fn save_code_writes_the_documented_hash() {
        let marks = Marks::from([([1, 0], 3), ([4, 2], 19)]);
        assert_eq!(
            save_code(7, &[Sprite { group: 2, tileset: 12, ..sprite(40) }], "ab", &marks),
            "save_data({'version'=>7,'signature'=>'ab','sprites'=>[{'x'=>40,'y'=>-3,'width'=>2,'height'=>1,'group'=>2,'tileset'=>12,'tiles'=>[[0,0,5],[1536,0,6]]}],'regions'=>{[1, 0]=>3,[4, 2]=>19}}, 'Data/Parallax007.rvdata2')"
        );
        assert_eq!(parse("ab//1,0,3;4,2,19").unwrap().marks, marks);
        assert!(parse("ab//1,0").is_err());
    }

    #[test]
    fn lower_sprites_draw_later_and_ties_keep_their_order() {
        let at = |y: i32, height: usize| Sprite { x: 0, y, width: 1, height, group: 0, tileset: 0, tiles: vec![[0, 0, 1]; height] };
        // Bottom edges 64, 32, 64 and 40.
        let sprites = [at(0, 2), at(0, 1), at(32, 1), at(8, 1)];
        assert_eq!(draw_order(&sprites), [1, 3, 0, 2]);
    }

    #[test]
    fn signature_changes_with_the_star_or_passage_of_a_used_tile() {
        let mut sets = HashMap::from([(0, Info { names: vec!["Outside_B".to_string()], flags: vec![0; 8192] })]);
        sets.insert(12, sets[&0].clone());
        let sprites = [sprite(0), Sprite { tileset: 12, ..sprite(9) }];
        let mut before = signature(&sprites, &sets);
        let mut change = |tileset: u32, id: usize, flag: u16| {
            sets.get_mut(&tileset).unwrap().flags[id] = flag;
            let now = signature(&sprites, &sets);
            std::mem::replace(&mut before, now.clone()) != now
        };
        // No sprite uses tile 7.
        assert!(!change(0, 7, 0x10));
        assert!(change(0, 6, 0x10));
        assert!(change(0, 5, 0xf));
        assert!(change(12, 5, 0xf));
        assert_eq!(signature(&[], &sets), "");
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
