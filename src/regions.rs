// Which cells of a map get the region that blocks the player, and what the
// user painted there. Regions change only when the project is saved, so
// moving sprites around never touches them in between.
//
// The user's paint always wins:
// - A cell the sprites block gets BLOCK. The region it had is kept, and goes
//   back when the cell is free again.
// - When the user paints another region over BLOCK, that region stays for as
//   long as sprites block the cell, and the cell does not block the player.
//   `block_again` takes that back.
// - BLOCK that the user painted stays, with or without sprites.

use std::collections::{BTreeMap, BTreeSet};

/// BLOCK in Neon Black's CP Terrain Tags script.
pub const BLOCK: i32 = 19;

/// Column and row on the map.
pub type Cell = [usize; 2];

/// What the mapper did to the regions of one map.
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Marks {
    /// The cells that got BLOCK, and the region each had.
    pub original: BTreeMap<Cell, i32>,
    /// The blocked cells where the user painted over BLOCK.
    pub painted: BTreeSet<Cell>,
}

impl Marks {
    /// The cells whose regions decide something, besides the blocked ones.
    pub fn cells(&self) -> impl Iterator<Item = Cell> + '_ {
        self.original.keys().chain(&self.painted).copied()
    }

    /// Follows the cells that sprites block now. `region` gives the region a
    /// cell has, or None off the map. Returns the cells to change and their
    /// new regions.
    pub fn update(&mut self, blocked: &BTreeSet<Cell>, region: impl Fn(Cell) -> Option<i32>) -> Vec<(Cell, i32)> {
        let mut changes = Vec::new();
        for &cell in blocked.difference(&self.painted.clone()) {
            let Some(now) = region(cell) else { continue };
            match self.original.get(&cell) {
                None => {
                    self.original.insert(cell, now);
                    if now != BLOCK {
                        changes.push((cell, BLOCK));
                    }
                }
                Some(_) if now != BLOCK => {
                    self.original.remove(&cell);
                    self.painted.insert(cell);
                }
                Some(_) => {}
            }
        }
        self.original.retain(|cell, &mut original| {
            let free = !blocked.contains(cell);
            if free && original != BLOCK && region(*cell) == Some(BLOCK) {
                changes.push((*cell, original));
            }
            !free
        });
        self.painted.retain(|cell| blocked.contains(cell));
        changes
    }

    /// Forgets the free cells that the user painted since the last save.
    /// Sprites that come back to one block it anew.
    pub fn forget_free(&mut self, blocked: &BTreeSet<Cell>, region: impl Fn(Cell) -> Option<i32>) {
        self.original.retain(|cell, _| blocked.contains(cell) || region(*cell) == Some(BLOCK));
        self.painted.retain(|cell| blocked.contains(cell));
    }

    /// The blocked cells that do not block the player, as the user painted
    /// another region there.
    pub fn painted_over(&self, blocked: &BTreeSet<Cell>, region: impl Fn(Cell) -> Option<i32>) -> BTreeSet<Cell> {
        self.cells().filter(|&cell| blocked.contains(&cell) && region(cell).is_some_and(|r| r != BLOCK)).collect()
    }

    /// Has the next update give BLOCK to `cells` again. What the user painted
    /// there becomes the region that goes back later.
    pub fn block_again(&mut self, cells: &BTreeSet<Cell>) {
        self.original.retain(|cell, _| !cells.contains(cell));
        self.painted.retain(|cell| !cells.contains(cell));
    }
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
            Map { marks: Marks::default(), regions: [(TREE, 3), (OTHER, 3)].into() }
        }

        /// Saves with sprites that block `cells`. Returns the regions of TREE
        /// and OTHER.
        fn save(&mut self, cells: &[Cell]) -> (i32, i32) {
            let regions = self.regions.clone();
            for (cell, region) in self.marks.update(&cells.iter().copied().collect(), |c| regions.get(&c).copied()) {
                self.regions.insert(cell, region);
            }
            (self.regions[&TREE], self.regions[&OTHER])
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
        assert_eq!(m.marks, Marks::default());
        // Off the map.
        assert!(m.marks.update(&[[99, 99]].into(), |_| None).is_empty());
    }

    #[test]
    fn paint_over_a_blocked_cell_stays() {
        let mut m = Map::new();
        m.save(&[TREE]);
        m.paint(TREE, 2);
        assert_eq!(m.save(&[TREE]), (2, 3));
        assert_eq!(m.save(&[TREE]), (2, 3));
        // It stays after the sprite leaves too, and the cell blocks again
        // when a sprite comes back.
        assert_eq!(m.save(&[]), (2, 3));
        assert_eq!(m.save(&[TREE]), (BLOCK, 3));
        assert_eq!(m.save(&[]), (2, 3));
    }

    #[test]
    fn block_painted_by_hand_stays() {
        let mut m = Map::new();
        m.paint(TREE, BLOCK);
        assert_eq!(m.save(&[TREE]), (BLOCK, 3));
        assert_eq!(m.save(&[]), (BLOCK, 3));
        // Painted by hand after another region was painted over the mark.
        m.paint(TREE, 3);
        m.save(&[TREE]);
        m.paint(TREE, 5);
        m.save(&[TREE]);
        m.paint(TREE, BLOCK);
        assert_eq!(m.save(&[TREE]), (BLOCK, 3));
        assert_eq!(m.save(&[]), (BLOCK, 3));
    }

    #[test]
    fn blocking_again_keeps_the_new_paint_for_later() {
        let mut m = Map::new();
        m.save(&[TREE, OTHER]);
        m.paint(TREE, 2);
        let blocked: BTreeSet<Cell> = [TREE, OTHER].into();
        let regions = m.regions.clone();
        let over = m.marks.painted_over(&blocked, |c| regions.get(&c).copied());
        assert_eq!(over, [TREE].into());
        m.marks.block_again(&over);
        assert_eq!(m.save(&[TREE, OTHER]), (BLOCK, BLOCK));
        assert_eq!(m.save(&[]), (2, 3));
    }

    #[test]
    fn paint_on_a_cell_the_sprite_left_is_not_paint_over_it() {
        let mut m = Map::new();
        m.save(&[TREE]);
        // The sprite moves away, the user paints, and the sprite comes back,
        // all before the next save.
        m.paint(TREE, 2);
        let regions = m.regions.clone();
        m.marks.forget_free(&BTreeSet::new(), |c| regions.get(&c).copied());
        assert_eq!(m.save(&[TREE]), (BLOCK, 3));
        assert_eq!(m.save(&[]), (2, 3));
    }
}
