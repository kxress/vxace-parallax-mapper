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

use crate::sprites::{draw_order, Sprite};
use crate::tileset::{is_star, placeable, STAR, TILE};

/// Every direction blocked. Bit 1 is down, 2 left, 4 right and 8 up, as in
/// the tileset's flags.
pub const BLOCKED: u8 = 0xf;
/// The flags the player notices: blocked directions, the star, ladder, bush,
/// counter, damage floor and terrain tag. The others are for vehicles. The
/// game script has the same number.
const NOTICED: u16 = 0xf1ff;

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
/// before 1 and 0. `flags` are the tileset's.
pub fn cells(sprites: &[&Sprite], flags: &[u16], width: usize, height: usize) -> Vec<Vec<u16>> {
    let mut cells = vec![Vec::new(); width * height];
    let order = draw_order(sprites.iter().copied());
    let t = TILE as i32;
    for above in [true, false] {
        for &i in order.iter().rev() {
            let s = sprites[i];
            for (n, tile) in s.tiles.iter().enumerate() {
                let (col, row) = ((n % s.width) as i32, (n / s.width) as i32);
                let x = (s.x + col * t + t / 2).div_euclid(t);
                let y = (s.y + row * t + t / 2).div_euclid(t);
                if x < 0 || y < 0 || x >= width as i32 || y >= height as i32 {
                    continue;
                }
                let cell = &mut cells[y as usize * width + x as usize];
                cell.extend(tile.iter().rev().filter(|&&id| placeable(id) && is_star(flags, id) == above));
            }
        }
    }
    cells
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

/// The directions the sprites' tiles in each of `cells` block in game.
/// None for a cell they leave to the map's tiles: one with no tile, or only
/// tiles that do not decide. `flags` are the tileset's, and `sparse` tells
/// whether a tile covers less than half of its cell.
pub fn passage(cells: &[Vec<u16>], flags: &[u16], sparse: impl Fn(u16) -> bool) -> Vec<Option<u8>> {
    let flag = |id: u16| flags.get(id as usize).copied().unwrap_or(STAR);
    let decides = |ids: &Vec<u16>| ids.iter().filter(|&&id| flag(id) & NOTICED != 0 || !sparse(id)).map(|&id| flag(id)).find(|f| f & STAR == 0);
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
        let at = |x, y| cells(&[&tree(x, y)], &flags, 3, 3);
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
        let cells = cells(&[&back, &front], &flags, 1, 1);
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
