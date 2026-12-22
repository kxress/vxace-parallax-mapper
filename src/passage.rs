// Which map cells the sprites block. In a map whose note has the tag, saving
// gives these cells the region that blocks the player in game (see
// mapper::mark_regions).
//
// The rule follows Game_Map#check_passage: in a cell, tiles with the star do
// not count, and the topmost other tile decides. A region can only block a
// whole cell, so a tile that blocks some directions counts as passable. The
// sprites only ever block; where they do not, the map decides as if they were
// not there.
//
// A sprite's tile counts for the cell its center is in. Two things differ
// from painted tiles, because sprites overlap and go at any pixel:
// - A passable tile that covers less than half of its cell does not decide.
//   So a tree's empty corner leaves the trunk under it blocked.
// - A blocked tile about halfway between two cells blocks both, as one pixel
//   would decide between them otherwise.

use crate::sprites::{draw_order, Sprite};
use crate::tileset::{Tile, STAR, TILE};

/// Every direction blocked, in a tile's flags.
const BLOCKED: u16 = 0xf;
/// How far from halfway between two cells, in map pixels, a tile can be and
/// still block both. Four on each side is a quarter of a cell.
const NEAR_HALF: i32 = 4;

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
}

/// True for a tile whose `flags` block every direction and have no star.
pub fn is_blocked(flags: &[u16], id: u16) -> bool {
    flags.get(id as usize).is_some_and(|f| f & (STAR | BLOCKED) == BLOCKED)
}

/// Whether the sprites block each cell of a `width` by `height` map, row by
/// row. `blocks` tells whether a tile of a tileset blocks, or None when it
/// does not decide.
pub fn blocked(sprites: &[&Sprite], width: usize, height: usize, blocks: impl Fn(u32, u16) -> Option<bool>) -> Vec<bool> {
    let decides = |s: &Sprite, tile: &Tile| tile.iter().rev().find_map(|&id| blocks(s.tileset, id));
    let mut cells: Vec<Option<bool>> = vec![None; width * height];
    for &i in draw_order(sprites.iter().copied()).iter().rev() {
        let s = sprites[i];
        // A sprite's blocked tiles first, so that one about halfway wins over
        // the passable tile beside it.
        for blocking in [true, false] {
            for n in (0..s.tiles.len()).filter(|&n| decides(s, &s.tiles[n]) == Some(blocking)) {
                let edge = |start: i32, tiles: usize| start + (tiles * TILE) as i32;
                let (columns, rows) = (cells_of(edge(s.x, n % s.width), blocking), cells_of(edge(s.y, n / s.width), blocking));
                for (x, y) in rows.iter().flat_map(|&y| columns.iter().map(move |&x| (x, y))) {
                    if (0..width as i32).contains(&x) && (0..height as i32).contains(&y) {
                        cells[y as usize * width + x as usize].get_or_insert(blocking);
                    }
                }
            }
        }
    }
    cells.into_iter().map(|c| c == Some(true)).collect()
}

/// The column or row that the center of a tile with its left or top edge at
/// `edge` is in, and with `near` also the other one when it is about halfway
/// between two.
fn cells_of(edge: i32, near: bool) -> Vec<i32> {
    let t = TILE as i32;
    let (cell, into) = (edge.div_euclid(t), edge.rem_euclid(t));
    if near && (into - t / 2).abs() <= NEAR_HALF {
        vec![cell, cell + 1]
    } else {
        vec![(edge + t / 2).div_euclid(t)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::tileset::Tileset;

    const TOP: u16 = 10;
    const TRUNK: u16 = 18;
    const PLANK: u16 = 30;
    const CORNER: u16 = 40;
    const GROUND: u16 = 41;

    fn flags() -> Vec<u16> {
        let mut flags = vec![0; 8192];
        flags[0] = STAR;
        flags[TOP as usize] = STAR;
        flags[TRUNK as usize] = BLOCKED;
        // A plank that blocks only going down.
        flags[PLANK as usize] = 0x1;
        flags[2048] = BLOCKED;
        flags
    }

    fn row(x: i32, y: i32, ids: &[u16]) -> Sprite {
        Sprite { x, y, width: ids.len(), height: 1, group: 0, tileset: 0, tiles: ids.iter().map(|&id| [0, 0, id]).collect() }
    }

    /// The blocked cells of a 4 by 3 map, as rows of x and dots.
    fn map(sprites: &[Sprite]) -> String {
        let all: Vec<&Sprite> = sprites.iter().collect();
        // Tileset 5 has no blocked tile.
        let (map, other) = (Tileset::with_flags(flags(), &[CORNER]), Tileset::with_flags(vec![0; 8192], &[]));
        let cells = blocked(&all, 4, 3, |tileset, id| if tileset == 5 { &other } else { &map }.blocks(id));
        cells.chunks(4).map(|r| r.iter().map(|&b| if b { 'x' } else { '.' }).collect::<String>()).collect::<Vec<_>>().join("/")
    }

    #[test]
    fn reads_table_dumps() {
        // Table.new(2, 1, 2) with [1, 0, 0] = 5 and [1, 0, 1] = 0xffff.
        let hex = "0300000002000000010000000200000004000000000005000000ffff";
        let table = Table::from_hex(hex).unwrap();
        assert_eq!((table.xsize, table.ysize, table.zsize), (2, 1, 2));
        assert_eq!(table.data, [0, 5, 0, 0xffff]);
        assert_eq!(Table::from_hex(&hex[..hex.len() - 4]), None);
        assert_eq!(Table::from_hex("zz"), None);
    }

    #[test]
    fn only_tiles_that_block_every_direction_block() {
        assert_eq!(map(&[row(0, 0, &[TOP, TRUNK, PLANK, GROUND])]), ".x../..../....");
        // Autotiles are not placed, so they do not count.
        assert_eq!(map(&[Sprite { tiles: vec![[2048, 0, 0]], ..row(0, 0, &[0]) }]), "..../..../....");
        // Off the map.
        assert_eq!(map(&[row(-64, 0, &[TRUNK]), row(0, 96, &[TRUNK]), row(128, 0, &[TRUNK])]), "..../..../....");
    }

    #[test]
    fn a_tile_blocks_as_its_own_tileset_says() {
        assert_eq!(map(&[Sprite { tileset: 5, ..row(0, 0, &[TRUNK]) }, row(64, 0, &[TRUNK])]), "..x./..../....");
    }

    #[test]
    fn the_topmost_tile_without_the_star_decides() {
        let over = |id: u16| map(&[row(0, 0, &[TRUNK]), row(0, 0, &[id])]);
        assert_eq!(over(GROUND), "..../..../....");
        assert_eq!(over(PLANK), "..../..../....");
        assert_eq!(over(TOP), "x.../..../....");
        // A corner that covers little leaves the trunk under it.
        assert_eq!(over(CORNER), "x.../..../....");
        // In one tile, the higher map layer is on top.
        assert_eq!(map(&[Sprite { tiles: vec![[TRUNK, 0, GROUND]], ..row(0, 0, &[0]) }]), "..../..../....");
        assert_eq!(map(&[Sprite { tiles: vec![[TRUNK, 0, TOP]], ..row(0, 0, &[0]) }]), "x.../..../....");
    }

    #[test]
    fn a_blocked_tile_about_halfway_blocks_both_cells() {
        let at = |x: i32| map(&[row(x, 0, &[TRUNK])])[..4].to_string();
        assert_eq!([0, 11, 12, 16, 20, 21].map(at), ["x...", "x...", "xx..", "xx..", "xx..", ".x.."]);
        assert_eq!(at(-16), "x...");
        // Halfway both ways.
        assert_eq!(map(&[row(14, 50, &[TRUNK])]), "..../xx../xx..");
        // It wins over the ground beside it in the same sprite.
        assert_eq!([15, 16].map(|x| map(&[row(x, 0, &[GROUND, TRUNK, GROUND])])[..4].to_string()), [".xx.", ".xx."]);
    }
}
