// What was done on a map, in one list for all of it: the mapper's objects
// and reference images, and the tiles, events and start positions that the
// editor changed. Undo takes back the last thing, whatever it was, and redo
// brings it back.
//
// A change holds how things were before it. Putting that back gives the
// change that goes the other way, so undo and redo are one step in two
// directions. mapper.rs takes the steps, and native_undo.rs records what the
// editor does.

use crate::references::Reference;
use crate::regions::{Marks, BLOCK, OPEN};
use crate::shift::By;
use crate::sprites::Sprite;

/// How many changes undo keeps per map, and how many numbers of the map's
/// Table all of them together, which take 12 bytes each.
const LIMIT: usize = 200;
const EDIT_LIMIT: usize = 4_000_000;
/// The map layer with each cell's region in the high byte and its shadow in
/// the low one.
const REGIONS: usize = 3;

pub enum Change {
    /// The map's sprites.
    Objects(Vec<Sprite>),
    References(Vec<Reference>),
    Tiles(Tiles),
    /// An event as Ruby's Marshal in hex, or None when there was none with
    /// this ID.
    Event { id: i32, data: Option<String> },
    /// The whole map moved, see shift.rs. Moving it by `by` takes it back.
    /// `placed` has the sprites and the reference images, or None in a map that
    /// does not use the mapper, where they stay as they are.
    Shift { by: By, placed: Option<(Vec<Sprite>, Vec<Reference>)> },
    /// Where the player starts, or for `who` 1 to 3 the boat, the ship and the
    /// airship: a map, x and y.
    Start { who: i32, place: [i32; 3] },
}

impl Change {
    fn edits(&self) -> usize {
        if let Change::Tiles(tiles) = self { tiles.edits.len() } else { 0 }
    }

    fn is_editors(&self) -> bool {
        matches!(self, Change::Tiles(_) | Change::Event { .. } | Change::Start { .. } | Change::Shift { .. })
    }
}

#[derive(Default)]
pub struct History {
    undo: Vec<Change>,
    redo: Vec<Change>,
    /// The map's Table before the editor's last stroke, until `settle` finds
    /// what the stroke changed.
    stroke: Option<Vec<u16>>,
}

impl History {
    /// Adds what was just done, or is about to be.
    pub fn record(&mut self, change: Change) {
        self.redo.clear();
        let mut edits = change.edits();
        let kept = self.undo.iter().rev().take(LIMIT - 1).take_while(|c| {
            edits += c.edits();
            edits <= EDIT_LIMIT
        });
        self.undo.drain(..self.undo.len() - kept.count());
        self.undo.push(change);
    }

    /// The change to undo next, or with `back` false to redo.
    pub fn take(&mut self, back: bool) -> Option<Change> {
        if back { &mut self.undo } else { &mut self.redo }.pop()
    }

    /// Adds the change that takes back an undo, or with `back` false a redo.
    pub fn put_back(&mut self, back: bool, change: Change) {
        if back { &mut self.redo } else { &mut self.undo }.push(change);
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty() || self.stroke.is_some()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty() && self.stroke.is_none()
    }

    /// The editor painted, or is about to, and the map was `before`.
    pub fn stroke(&mut self, before: Vec<u16>) {
        self.stroke = Some(before);
    }

    pub fn has_stroke(&self) -> bool {
        self.stroke.is_some()
    }

    /// Records what the last stroke changed, now that the map is `after`,
    /// `size` cells large.
    pub fn settle(&mut self, after: &[u16], size: (usize, usize), marks: &Marks) {
        let Some(before) = self.stroke.take() else { return };
        let tiles = Tiles::between(&before, after, size, marks);
        if !tiles.edits.is_empty() {
            self.record(Change::Tiles(tiles));
        }
    }

    /// Forgets what the editor did, when the map changed in a way that has no
    /// undo, such as its size.
    pub fn forget_editors(&mut self) {
        self.stroke = None;
        for list in [&mut self.undo, &mut self.redo] {
            // What is on the other side of a shift is from before the sprites
            // moved, and nothing could move them back.
            if let Some(shift) = list.iter().rposition(|c| matches!(c, Change::Shift { .. })) {
                list.drain(..=shift);
            }
            list.retain(|c| !c.is_editors());
        }
    }
}

/// What a stroke changed in a map's Table.
pub struct Tiles {
    /// The map's width and height in cells.
    size: (usize, usize),
    edits: Vec<Edit>,
}

/// A number of the Table that changed.
struct Edit {
    index: usize,
    old: u16,
    new: u16,
    /// The same, with the region the user painted where the mapper has put
    /// the blocking one over it (see regions.rs). A save can do that between
    /// a change and its undo.
    old_painted: u16,
    new_painted: u16,
}

fn region(value: u16) -> i32 {
    (value >> 8) as i32
}

fn with_region(value: u16, region: i32) -> u16 {
    (region as u16) << 8 | value & 0xff
}

/// `value` of the cell `cell` with the region the user painted there.
fn painted(value: u16, cell: Option<[usize; 2]>, marks: &Marks) -> u16 {
    match cell.and_then(|c| marks.get(&c)) {
        Some(&under) if region(value) == BLOCK => with_region(value, under),
        _ => value,
    }
}

impl Tiles {
    fn between(before: &[u16], after: &[u16], size: (usize, usize), marks: &Marks) -> Tiles {
        let mut tiles = Tiles { size, edits: Vec::new() };
        if before.len() == after.len() {
            for (index, (&old, &new)) in before.iter().zip(after).enumerate().filter(|(_, (old, new))| old != new) {
                let cell = tiles.region_cell(index);
                let edit = Edit { index, old, new, old_painted: painted(old, cell, marks), new_painted: painted(new, cell, marks) };
                tiles.edits.push(edit);
            }
        }
        tiles
    }

    /// The cell whose region the number at `index` has, if it has one.
    fn region_cell(&self, index: usize) -> Option<[usize; 2]> {
        let (width, height) = self.size;
        let cell = index.checked_sub(REGIONS * width * height)?;
        Some([cell % width, cell / width])
    }

    /// Puts back what was there before, and has this undo that. False, with
    /// nothing done, when the map is no longer as the change left it.
    pub fn swap(&mut self, table: &mut [u16], size: (usize, usize), marks: &mut Marks) -> bool {
        let as_left = |e: &Edit| table.get(e.index).is_some_and(|&now| now == e.new || painted(now, self.region_cell(e.index), marks) == e.new_painted);
        if size != self.size || !self.edits.iter().all(as_left) {
            return false;
        }
        for i in 0..self.edits.len() {
            let cell = self.region_cell(self.edits[i].index);
            let e = &mut self.edits[i];
            let now = table[e.index];
            let under = cell.and_then(|c| marks.get_mut(&c));
            table[e.index] = match under {
                // No object blocks the cell, so the mapper's region would
                // stay there for good.
                None => e.old_painted,
                // The mapper does not block a cell that the user keeps open.
                Some(_) if region(e.old) == OPEN => e.old,
                Some(under) if region(e.old) == BLOCK => {
                    *under = region(e.old_painted);
                    e.old
                }
                Some(_) if now == e.new => e.old,
                // The mapper blocked the cell since.
                Some(under) if region(now) == BLOCK => {
                    *under = region(e.old_painted);
                    with_region(e.old, BLOCK)
                }
                Some(_) => e.old_painted,
            };
            *e = Edit { index: e.index, old: now, new: table[e.index], old_painted: e.new_painted, new_painted: e.old_painted };
        }
        true
    }

    /// What the user painted.
    pub fn what(&self) -> &'static str {
        if self.edits.iter().any(|e| self.region_cell(e.index).is_none()) {
            "tiles"
        } else if self.edits.iter().any(|e| region(e.old_painted) != region(e.new_painted)) {
            "regions"
        } else {
            "shadows"
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: (usize, usize) = (2, 1);
    /// The region of cell [1, 0].
    const REGION: usize = 7;
    const CELL: [usize; 2] = [1, 0];

    fn start(who: i32) -> Change {
        Change::Start { who, place: [0; 3] }
    }

    /// The changes to undo from here, the last one first.
    fn undoes(h: &mut History) -> Vec<i32> {
        std::iter::from_fn(|| h.take(true)).map(|c| if let Change::Start { who, .. } = c { who } else { -1 }).collect()
    }

    #[test]
    fn nothing_from_before_a_shift_stays_without_it() {
        let mut h = History::default();
        h.record(Change::Objects(Vec::new()));
        h.record(Change::Shift { by: (1, 0), placed: None });
        h.record(Change::Objects(Vec::new()));
        h.record(start(1));
        h.forget_editors();
        assert_eq!(undoes(&mut h), [-1]);
    }

    #[test]
    fn everything_is_undone_in_the_order_it_was_done() {
        let mut h = History::default();
        h.record(start(1));
        h.record(Change::Objects(Vec::new()));
        h.stroke(vec![0; 8]);
        assert!(h.can_undo());
        h.settle(&[1, 0, 0, 0, 0, 0, 0, 0], SIZE, &Marks::new());
        h.record(start(2));
        assert!(matches!(h.take(true), Some(Change::Start { who: 2, .. })));
        assert!(matches!(h.take(true), Some(Change::Tiles(_))));
        assert!(matches!(h.take(true), Some(Change::Objects(_))));
        assert_eq!(undoes(&mut h), [1]);
        assert!(!h.can_undo());
    }

    #[test]
    fn a_new_change_leaves_nothing_to_redo() {
        let mut h = History::default();
        h.record(start(1));
        let change = h.take(true).unwrap();
        h.put_back(true, change);
        assert!(h.can_redo() && !h.can_undo());
        // Not before the stroke turns out to have changed something.
        h.stroke(vec![0; 8]);
        assert!(!h.can_redo());
        h.settle(&[0; 8], SIZE, &Marks::new());
        assert!(h.can_redo() && !h.can_undo());
        h.record(start(2));
        assert!(!h.can_redo());
    }

    #[test]
    fn a_map_of_another_size_keeps_only_what_the_mapper_did() {
        let mut h = History::default();
        h.record(start(1));
        h.record(Change::Objects(Vec::new()));
        h.stroke(vec![0; 8]);
        h.forget_editors();
        assert_eq!(undoes(&mut h), [-1]);
        for who in 0..300 {
            h.record(start(who));
        }
        assert_eq!(undoes(&mut h).len(), LIMIT);
    }

    #[test]
    fn huge_strokes_push_out_the_oldest() {
        let mut h = History::default();
        let side = 700;
        for value in 0..5 {
            h.stroke(vec![value; side * side * 4]);
            h.settle(&vec![value + 1; side * side * 4], (side, side), &Marks::new());
        }
        // Each has 1.96 million numbers.
        assert_eq!(undoes(&mut h).len(), 2);
    }

    #[test]
    fn tiles_go_back_and_forward() {
        let (before, after) = ([1, 2, 0, 0, 0, 0, 0x0305, 0], [9, 2, 0, 0, 0, 7, 0x0205, 0]);
        let mut marks = Marks::new();
        let mut tiles = Tiles::between(&before, &after, SIZE, &marks);
        assert_eq!((tiles.edits.len(), tiles.what()), (3, "tiles"));
        let mut table = after;
        // What nobody undoes stays.
        table[1] = 5;
        assert!(tiles.swap(&mut table, SIZE, &mut marks));
        assert_eq!(table, [1, 5, 0, 0, 0, 0, 0x0305, 0]);
        assert!(tiles.swap(&mut table, SIZE, &mut marks));
        assert_eq!(table, [9, 5, 0, 0, 0, 7, 0x0205, 0]);
        // Something else changed the same tile, or the map's size.
        table[0] = 4;
        assert!(!tiles.swap(&mut table, SIZE, &mut marks) && table[5] == 7);
        assert!(!tiles.swap(&mut after.clone(), (1, 2), &mut marks));
        assert_eq!(Tiles::between(&[0; 8], &[0, 0, 0, 0, 0, 0, 0x0200, 0], SIZE, &marks).what(), "regions");
        assert_eq!(Tiles::between(&[0; 8], &[0, 0, 0, 0, 0, 0, 5, 0], SIZE, &marks).what(), "shadows");
    }

    #[test]
    fn a_cell_stays_open_after_undo_a_save_and_redo() {
        let region = |r: i32| (r as u16) << 8;
        let (mut before, mut after) = ([0; 8], [0; 8]);
        (before[REGION], after[REGION]) = (region(BLOCK), region(OPEN));
        // Region 3 is under the mapper's. The save after the stroke forgets it
        // there.
        let mut tiles = Tiles::between(&before, &after, SIZE, &Marks::from([(CELL, 3)]));
        let (mut table, mut marks) = (after, Marks::new());
        assert!(tiles.swap(&mut table, SIZE, &mut marks));
        assert_eq!(table[REGION], region(3));
        // The save after the undo blocks the cell.
        (table[REGION], marks) = (region(BLOCK), Marks::from([(CELL, 3)]));
        assert!(tiles.swap(&mut table, SIZE, &mut marks));
        assert_eq!(table[REGION], region(OPEN));
    }

    /// A stroke that paints region 5 on CELL, where region 3 is under the
    /// mapper's.
    fn painted_on_blocked() -> (Tiles, [u16; 8], Marks) {
        let marks = Marks::from([(CELL, 3)]);
        let (mut before, mut after) = ([0; 8], [0; 8]);
        (before[REGION], after[REGION]) = ((BLOCK as u16) << 8, 0x0500);
        (Tiles::between(&before, &after, SIZE, &marks), after, marks)
    }

    #[test]
    fn a_blocked_cell_gets_the_mappers_region_back() {
        let (mut tiles, mut table, mut marks) = painted_on_blocked();
        assert!(tiles.swap(&mut table, SIZE, &mut marks));
        assert_eq!((region(table[REGION]), marks[&CELL]), (BLOCK, 3));
        assert!(tiles.swap(&mut table, SIZE, &mut marks));
        assert_eq!((region(table[REGION]), marks[&CELL]), (5, 3));
    }

    #[test]
    fn undo_after_a_save_changes_the_region_under_the_mappers() {
        let (mut tiles, mut table, mut marks) = painted_on_blocked();
        // The save blocks the cell again.
        table[REGION] = (BLOCK as u16) << 8;
        marks.insert(CELL, 5);
        assert!(tiles.swap(&mut table, SIZE, &mut marks));
        assert_eq!((region(table[REGION]), marks[&CELL], tiles.what()), (BLOCK, 3, "regions"));
        assert!(tiles.swap(&mut table, SIZE, &mut marks));
        assert_eq!((region(table[REGION]), marks[&CELL]), (BLOCK, 5));
    }

    #[test]
    fn undo_never_leaves_the_mappers_region_on_a_free_cell() {
        let (mut tiles, mut table, mut marks) = painted_on_blocked();
        // The object moved away, and the save forgot the cell.
        marks.clear();
        assert!(tiles.swap(&mut table, SIZE, &mut marks));
        assert_eq!(region(table[REGION]), 3);
        assert!(tiles.swap(&mut table, SIZE, &mut marks));
        assert_eq!(region(table[REGION]), 5);
    }
}
