// Passage: which directions a map cell blocks, as Game_Map#check_passage
// decides it in game. It looks at a cell's tiles from the top down and skips
// the ones with the star. The first other tile decides, and a cell with no
// such tile blocks every direction. The game script, game/parallax_mapper.rb,
// puts the sprites' tiles on top of the map's tiles, so they decide first. The
// map's tiles still decide where the sprites have no tile, or only tiles with
// the star.
//
// A sprite's tile counts for one cell, the one its center is in.
//
// RPG Maker replaces a tile painted over another, but sprites overlap, and
// what shows through a sprite's tile is still there. So a passable tile that
// covers less than half of its cell does not decide: a tree's empty corner
// leaves the trunk or the wall under it blocked.
//
// A tile about halfway between two cells looks the same whichever its center
// is in, so there a tile that blocks every direction blocks both.

use crate::sprites::{draw_order, Sprite};
use crate::tileset::{is_star, placeable, STAR, TILE};

/// Every direction blocked. Bit 1 is down, 2 left, 4 right and 8 up, as in
/// the tileset's flags.
pub const BLOCKED: u8 = 0xf;
/// The flags the player notices: blocked directions, the star, ladder, bush,
/// counter, damage floor and terrain tag. The others are for vehicles. The
/// game script has the same number.
const NOTICED: u16 = 0xf1ff;
/// How far from halfway between two cells, in map pixels, a tile can be and
/// still block both. Four on each side is a quarter of a cell.
const NEAR_HALF: i32 = 4;
/// Marks a tile ID in a cell that the tile's center is not in, but that the
/// tile is about halfway into. The game script has the same number.
const NEAR: u16 = 0x2000;

/// An RGSS Table. Table#_dump writes the number of dimensions, the x, y and
/// z sizes and the element count as 32-bit integers, then the elements as
/// 16-bit integers, all little endian.
#[derive(Debug, PartialEq)]
pub struct Table {
    pub xsize: usize,
    pub ysize: usize,
    pub zsize: usize,
    pub data: Vec<u16>,
}

impl Table {
    /// Reads Ruby's `table._dump(0).unpack('H*')[0]`.
    pub fn from_hex(hex: &str) -> Option<Table> {
        let bytes: Vec<u8> = (0..hex.len() / 2).map(|i| u8::from_str_radix(hex.get(2 * i..2 * i + 2)?, 16).ok()).collect::<Option<_>>()?;
        let int = |i: usize| Some(u32::from_le_bytes(bytes.get(4 * i..4 * i + 4)?.try_into().ok()?) as usize);
        let (xsize, ysize, zsize, size) = (int(1)?, int(2)?, int(3)?, int(4)?);
        let data = bytes.get(20..)?;
        if size != xsize * ysize * zsize || data.len() != size * 2 {
            return None;
        }
        let data = data.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect();
        Some(Table { xsize, ysize, zsize, data })
    }

    /// What `Table._load([hex].pack('H*'))` reads back, as a table of three
    /// dimensions.
    pub fn to_hex(&self) -> String {
        let mut hex = String::with_capacity(40 + self.data.len() * 4);
        for n in [3, self.xsize, self.ysize, self.zsize, self.data.len()] {
            (n as u32).to_le_bytes().iter().for_each(|b| hex.push_str(&format!("{b:02x}")));
        }
        self.data.iter().for_each(|v| v.to_le_bytes().iter().for_each(|b| hex.push_str(&format!("{b:02x}"))));
        hex
    }
}

/// The sprites' tile IDs in each cell of a `width` by `height` map, row by
/// row, topmost first: the tiles above the player before the ones below it,
/// then sprites drawn later before the ones drawn earlier, then map layer 2
/// before 1 and 0. `flags` are the tileset's. With `near`, the tiles below
/// the player that are about halfway into a cell are in it too, marked NEAR,
/// before their own sprite's other tiles.
pub fn cells(sprites: &[&Sprite], flags: &[u16], width: usize, height: usize, near: bool) -> Vec<Vec<u16>> {
    let mut cells = vec![Vec::new(); width * height];
    let order = draw_order(sprites.iter().copied());
    let t = TILE as i32;
    let mut add = |s: &Sprite, above: bool, near: bool| {
        for (n, tile) in s.tiles.iter().enumerate() {
            let (col, row) = ((n % s.width) as i32, (n / s.width) as i32);
            let (columns, rows) = (cells_of(s.x + col * t), cells_of(s.y + row * t));
            for (i, (x, y)) in rows.iter().flat_map(|&y| columns.iter().map(move |&x| (x, y))).enumerate() {
                // The first is the one the tile's center is in.
                if (i > 0) != near || x < 0 || y < 0 || x >= width as i32 || y >= height as i32 {
                    continue;
                }
                let ids = tile.iter().rev().filter(|&&id| placeable(id) && is_star(flags, id) == above);
                cells[y as usize * width + x as usize].extend(ids.map(|&id| if near { id | NEAR } else { id }));
            }
        }
    };
    for &i in order.iter().rev() {
        add(sprites[i], true, false);
    }
    for &i in order.iter().rev() {
        if near {
            add(sprites[i], false, true);
        }
        add(sprites[i], false, false);
    }
    cells
}

/// The columns or rows of a tile whose left or top edge is at `edge`: the
/// one its center is in, then the other one when it is about halfway.
fn cells_of(edge: i32) -> Vec<i32> {
    let t = TILE as i32;
    let (cell, into) = (edge.div_euclid(t), edge.rem_euclid(t));
    let (own, other) = if into < t / 2 { (cell, cell + 1) } else { (cell + 1, cell) };
    if (into - t / 2).abs() <= NEAR_HALF {
        vec![own, other]
    } else {
        vec![own]
    }
}

/// The cells as a table of the map's width and height and as deep as the
/// fullest cell, 0 after a cell's last tile. None when no cell has a tile.
pub fn cells_table(cells: &[Vec<u16>], width: usize, height: usize) -> Option<Table> {
    let depth = cells.iter().map(Vec::len).max().filter(|&d| d > 0)?;
    let mut table = Table { xsize: width, ysize: height, zsize: depth, data: vec![0; width * height * depth] };
    for (i, cell) in cells.iter().enumerate() {
        for (z, &id) in cell.iter().enumerate() {
            table.data[z * width * height + i] = id;
        }
    }
    Some(table)
}

/// The directions the sprites' tiles in each of `cells`, with the near ones,
/// block in game.
/// None for a cell they leave to the map's tiles: one with no tile, or only
/// tiles that do not decide. `flags` are the tileset's, and `sparse` tells
/// whether a tile covers less than half of its cell.
pub fn passage(cells: &[Vec<u16>], flags: &[u16], sparse: impl Fn(u16) -> bool) -> Vec<Option<u8>> {
    let flag = |id: u16| flags.get(id as usize).copied().unwrap_or(STAR);
    let counts = |id: u16| if id & NEAR != 0 { flag(id & !NEAR) & BLOCKED as u16 == BLOCKED as u16 } else { flag(id) & NOTICED != 0 || !sparse(id) };
    let decides = |ids: &Vec<u16>| ids.iter().filter(|&&id| counts(id)).map(|&id| flag(id & !NEAR)).find(|f| f & STAR == 0);
    cells.iter().map(|ids| decides(ids).map(|f| (f & BLOCKED as u16) as u8)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flags() -> Vec<u16> {
        let mut flags = vec![0; 8192];
        flags[0] = STAR;
        // A tree: its top has the star, its trunk blocks.
        flags[10] = STAR;
        flags[18] = BLOCKED as u16;
        // A plank that blocks only going down.
        flags[30] = 0x1;
        flags[2048] = 0;
        flags[1536] = BLOCKED as u16;
        flags
    }

    fn tree(x: i32, y: i32) -> Sprite {
        Sprite { x, y, width: 1, height: 2, group: 0, tiles: vec![[0, 0, 10], [0, 0, 18]] }
    }

    #[test]
    fn reads_and_writes_table_dumps() {
        // Table.new(2, 1, 2) with [1, 0, 0] = 5 and [1, 0, 1] = 0xffff.
        let hex = "0300000002000000010000000200000004000000000005000000ffff";
        let table = Table::from_hex(hex).unwrap();
        assert_eq!((table.xsize, table.ysize, table.zsize), (2, 1, 2));
        assert_eq!(table.data, [0, 5, 0, 0xffff]);
        assert_eq!(table.to_hex(), hex);
        assert_eq!(Table::from_hex(&hex[..hex.len() - 4]), None);
        assert_eq!(Table::from_hex("zz"), None);
    }

    #[test]
    fn a_tile_counts_for_the_cell_its_center_is_in() {
        let flags = flags();
        let at = |x, y| cells(&[&tree(x, y)], &flags, 3, 3, false);
        assert_eq!(at(0, 0)[3], [18]);
        assert_eq!(at(15, 15)[3], [18]);
        assert_eq!(at(16, 0)[4], [18]);
        assert_eq!(at(-16, 0)[0], [10]);
        // Tiles off the map count for no cell.
        assert!(at(-17, 0).iter().all(Vec::is_empty));
        assert!(at(0, 80).iter().all(Vec::is_empty));
    }

    #[test]
    fn cells_hold_tiles_above_the_player_first_then_the_lower_sprite_first() {
        let flags = flags();
        let back = Sprite { x: 0, y: 0, width: 1, height: 1, group: 0, tiles: vec![[2048, 30, 18]] };
        let front = tree(0, -32);
        // The tree's bottom edge is 32, the same as `back`'s; placed later,
        // it is on top.
        let cells = cells(&[&back, &front], &flags, 1, 1, false);
        assert_eq!(cells[0], [18, 18, 30]);
        let table = cells_table(&cells, 1, 1).unwrap();
        assert_eq!(table.data, [18, 18, 30]);
        assert_eq!(cells_table(&[vec![]], 1, 1), None);
    }

    #[test]
    fn the_topmost_tile_without_the_star_decides() {
        let flags = flags();
        // A tree top leaves the cell to the map; a passable tile, a plank or
        // a trunk under it decides.
        let cells = vec![vec![10], vec![], vec![2048], vec![10, 30, 18], vec![10, 18, 30]];
        assert_eq!(passage(&cells, &flags, |_| false), [None, None, Some(0), Some(0x1), Some(BLOCKED)]);
    }

    #[test]
    fn a_blocked_tile_about_halfway_blocks_both_cells() {
        let flags = flags();
        // One row of 4 cells: which ones a sprite at `x` blocks.
        let blocks = |tiles: &[u16], x: i32| {
            let s = Sprite { x, y: 0, width: tiles.len(), height: 1, group: 0, tiles: tiles.iter().map(|&id| [0, 0, id]).collect() };
            passage(&cells(&[&s], &flags, 4, 1, true), &flags, |_| false).iter().map(|p| p.map_or('.', |p| if p == 0 { 'o' } else { 'x' })).collect::<String>()
        };
        assert_eq!([11, 12, 15, 16, 20, 21].map(|x| blocks(&[18], x)), ["x...", "xx..", "xx..", "xx..", "xx..", ".x.."]);
        // The trunk wins over the passable tiles beside it, which stay in
        // the cell their center is in.
        assert_eq!(blocks(&[40, 18, 40], 15), "oxx.");
        assert_eq!(blocks(&[40, 18, 40], 16), ".xxo");
        // A plank blocks only some directions, and a star tile none.
        assert_eq!([blocks(&[30], 16), blocks(&[10], 16)], [".x..", "...."]);
        assert_eq!(blocks(&[18], -16), "x...");
    }

    #[test]
    fn a_blocked_tile_halfway_both_ways_blocks_four_cells() {
        let flags = flags();
        let s = Sprite { x: 14, y: 18, width: 1, height: 1, group: 0, tiles: vec![[0, 0, 18]] };
        let blocked = passage(&cells(&[&s], &flags, 3, 3, true), &flags, |_| false);
        assert_eq!((0..9).filter(|&i| blocked[i].is_some()).collect::<Vec<_>>(), [0, 1, 3, 4]);
    }

    #[test]
    fn a_passable_tile_that_covers_little_does_not_decide() {
        let mut flags = flags();
        // Tile 40 is a tree's empty corner, 41 tall grass, both sparse. 42
        // only stops ships.
        flags[41] = 0x40;
        flags[42] = 0x400;
        let sparse = |id| [18, 40, 41, 42].contains(&id);
        let cells = vec![vec![40, 18], vec![40], vec![42, 18], vec![41, 18], vec![43, 18]];
        assert_eq!(passage(&cells, &flags, sparse), [Some(BLOCKED), None, Some(BLOCKED), Some(0), Some(0)]);
    }
}
