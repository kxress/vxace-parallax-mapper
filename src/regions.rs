// Which cells of a map get the region that blocks the player, and which
// region goes back when a cell is free again. Regions change only when the
// project is saved, so moving sprites around never touches them in between.
//
// The user can keep a cell open: OPEN, a region that only the mapper knows,
// is painted like the others, and sprites never block a cell that has it. The
// map in memory has it, so the editor's tools and undo work with it. The map's
// file has no region there, and the mapper's file has the cells.
//
// What the user paints is never lost. Paint over a blocked cell does not
// unblock it, but it becomes the region that goes back later. BLOCK that the
// user painted stays, with or without sprites.

use std::collections::{BTreeMap, BTreeSet};

/// BLOCK in Neon Black's CP Terrain Tags script.
pub const BLOCK: i32 = 19;

/// The region of the cells that stay open. The editor's go to 63.
pub const OPEN: i32 = 64;

/// Column and row on the map.
pub type Cell = [usize; 2];

/// The cells that sprites block, and the region the user painted in each.
pub type Marks = BTreeMap<Cell, i32>;

/// Follows the cells that sprites block now. `region` gives the region a
/// cell has, or None off the map. Returns the cells to change and their new
/// regions.
pub fn update(marks: &mut Marks, blocked: &BTreeSet<Cell>, region: impl Fn(Cell) -> Option<i32>) -> Vec<(Cell, i32)> {
    let mut changes = Vec::new();
    for &cell in blocked {
        match region(cell) {
            Some(OPEN) => {
                marks.remove(&cell);
            }
            Some(BLOCK) => {
                marks.entry(cell).or_insert(BLOCK);
            }
            Some(painted) => {
                marks.insert(cell, painted);
                changes.push((cell, BLOCK));
            }
            None => {}
        }
    }
    marks.retain(|cell, &mut painted| {
        let free = !blocked.contains(cell);
        // Another region there is what the user painted since.
        if free && painted != BLOCK && region(*cell) == Some(BLOCK) {
            changes.push((*cell, painted));
        }
        !free
    });
    changes
}

#[cfg(test)]
mod tests {
    use super::*;

    const TREE: Cell = [2, 5];
    const OTHER: Cell = [7, 5];

    struct Map {
        marks: Marks,
        regions: BTreeMap<Cell, i32>,
    }

    impl Map {
        /// A map painted with region 3.
        fn new() -> Map {
            Map { marks: Marks::new(), regions: [(TREE, 3), (OTHER, 3)].into() }
        }

        /// Saves with sprites that block `cells`. Returns the regions of TREE
        /// and OTHER.
        fn save(&mut self, cells: &[Cell]) -> (i32, i32) {
            let regions = self.regions.clone();
            let changes = update(&mut self.marks, &cells.iter().copied().collect(), |c| regions.get(&c).copied());
            self.regions.extend(changes);
            (self.regions[&TREE], self.regions[&OTHER])
        }

        /// The cells that the mapper has a region to put back in.
        fn marked(&self) -> Vec<Cell> {
            self.marks.keys().copied().collect()
        }

        fn paint(&mut self, cell: Cell, region: i32) {
            self.regions.insert(cell, region);
        }
    }

    #[test]
    fn a_free_cell_gets_its_region_back() {
        let mut m = Map::new();
        assert_eq!(m.save(&[TREE]), (BLOCK, 3));
        assert_eq!(m.save(&[TREE]), (BLOCK, 3));
        assert_eq!(m.save(&[OTHER]), (3, BLOCK));
        assert_eq!(m.save(&[]), (3, 3));
        assert!(m.marks.is_empty());
        // Off the map.
        assert!(update(&mut m.marks, &[[99, 99]].into(), |_| None).is_empty());
    }

    #[test]
    fn paint_over_a_blocked_cell_goes_back_when_it_is_free() {
        let mut m = Map::new();
        m.save(&[TREE]);
        m.paint(TREE, 2);
        assert_eq!(m.save(&[TREE]), (BLOCK, 3));
        assert_eq!(m.save(&[TREE]), (BLOCK, 3));
        assert_eq!(m.save(&[]), (2, 3));
        // Erased, which is region 0.
        m.save(&[TREE]);
        m.paint(TREE, 0);
        assert_eq!(m.save(&[TREE]), (BLOCK, 3));
        assert_eq!(m.save(&[]), (0, 3));
    }

    #[test]
    fn paint_on_a_cell_the_sprite_left_stays() {
        let mut m = Map::new();
        m.save(&[TREE]);
        // The sprite moved away and the user painted, before the save.
        m.paint(TREE, 5);
        assert_eq!(m.save(&[OTHER]), (5, BLOCK));
        assert_eq!(m.save(&[TREE]), (BLOCK, 3));
        assert_eq!(m.save(&[]), (5, 3));
    }

    #[test]
    fn block_painted_by_hand_stays() {
        let mut m = Map::new();
        m.paint(TREE, BLOCK);
        assert_eq!(m.save(&[TREE]), (BLOCK, 3));
        assert_eq!(m.save(&[]), (BLOCK, 3));
        // Until the user paints something else there.
        m.save(&[TREE]);
        m.paint(TREE, 2);
        assert_eq!(m.save(&[TREE]), (BLOCK, 3));
        assert_eq!(m.save(&[]), (2, 3));
    }

    #[test]
    fn a_cell_that_the_user_keeps_open_is_never_blocked() {
        let mut map = Map::new();
        assert_eq!(map.save(&[TREE, OTHER]), (BLOCK, BLOCK));
        map.paint(TREE, OPEN);
        assert_eq!((map.save(&[TREE, OTHER]), map.marked()), ((OPEN, BLOCK), vec![OTHER]));
        assert_eq!(map.save(&[TREE, OTHER]), (OPEN, BLOCK));
        // It stays so without the sprite, and without a region again the cell
        // is blocked like any other.
        assert_eq!(map.save(&[OTHER]), (OPEN, BLOCK));
        map.paint(TREE, 0);
        assert_eq!(map.save(&[TREE, OTHER]), (BLOCK, BLOCK));
        assert_eq!(map.save(&[]), (0, 3));
    }
}
