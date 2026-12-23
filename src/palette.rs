// Reads the tile palette's brush: the tiles the next click on the map would
// paint. Also leaves tiles out of it: a left out tile is one that the brush
// keeps as it is on every map layer, so the editor's own drawing tools skip
// it too. See docs/editor-internals.md.

use crate::patch;
use crate::sys::{HWND, RECT};
use crate::tileset::Tile;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// The map view's document.
const VIEW_DOCUMENT: usize = 0x54;
/// The head of the document's CPtrList of views. A node is next, prev, view.
const DOCUMENT_VIEWS: usize = 0x30;
/// CDocument::m_bModified.
const DOCUMENT_MODIFIED: usize = 0x48;
const BRUSH_WIDTH: usize = 0x16e3ec;
const BRUSH_HEIGHT: usize = 0x16e3f0;
const BRUSH_TILES: usize = 0x8c;
const BRUSH_LAYER: usize = 0x7a120;
const BRUSH_ROW: usize = 0x3e8;
const BRUSH_MAX: usize = 500;
/// The tab of the selection, and the selection in palette tiles.
const SELECTION_TAB: usize = 0x16e3f4;
const SELECTION: usize = 0x16e3f8;
/// The tab the palette shows.
const SHOWN_TAB: usize = 0x17487c;
const REGION_MODE: usize = 0x17489c;
/// CWnd::m_hWnd.
const HWND_FIELD: usize = 0x20;
/// In the brush, the tile is left as it is on this layer.
const KEEP: u16 = 0xffff;
const LAYERS: usize = 3;

static MISSING_LOGGED: AtomicBool = AtomicBool::new(false);

pub struct Brush {
    pub width: usize,
    pub height: usize,
    /// Row by row; 0 where the brush has no tile.
    pub tiles: Vec<Tile>,
}

/// The document of map view `view`, the C++ object.
pub unsafe fn document(view: *const u8) -> *mut u8 {
    *(view.add(VIEW_DOCUMENT) as *const *mut u8)
}

/// Marks the project as changed, so that the editor enables Save and asks
/// to save before it closes.
pub unsafe fn set_modified(view: *const u8) {
    let document = document(view);
    if !document.is_null() {
        *(document.add(DOCUMENT_MODIFIED) as *mut i32) = 1;
    }
}

/// The tile palette among the views of the map view's document.
pub unsafe fn palette(view: *const u8) -> Option<*const u8> {
    let document = document(view);
    let vtable = patch::exe_addr(crate::overlay::build()?.palette_vtable);
    if document.is_null() {
        return None;
    }
    let mut node = *(document.add(DOCUMENT_VIEWS) as *const *const usize);
    let mut seen = Vec::new();
    for _ in 0..64 {
        if node.is_null() {
            break;
        }
        let other = *node.add(2) as *const usize;
        if !other.is_null() && *other == vtable {
            return Some(other as *const u8);
        }
        seen.push(if other.is_null() { 0 } else { *other });
        node = *node as *const usize;
    }
    if !MISSING_LOGGED.swap(true, Relaxed) {
        crate::log!("no tile palette among the document's views; their vtables: {seen:x?}, looked for {vtable:x}");
    }
    None
}

/// The width and height in tiles of the palette's brush for map view
/// `view`, unless the palette is in region mode or its brush is empty.
pub unsafe fn brush_size(view: *const u8) -> Option<(usize, usize)> {
    size(palette(view)?)
}

pub unsafe fn size(palette: *const u8) -> Option<(usize, usize)> {
    let read = |offset: usize| *(palette.add(offset) as *const i32);
    if read(REGION_MODE) != 0 {
        return None;
    }
    let (width, height) = (read(BRUSH_WIDTH) as usize, read(BRUSH_HEIGHT) as usize);
    ((1..=BRUSH_MAX).contains(&width) && (1..=BRUSH_MAX).contains(&height)).then_some((width, height))
}

/// True when the palette of map view `view` shows regions.
pub unsafe fn region_mode(view: *const u8) -> bool {
    palette(view).is_some_and(|p| shows_regions(p))
}

pub unsafe fn shows_regions(palette: *const u8) -> bool {
    *(palette.add(REGION_MODE) as *const i32) != 0
}

/// Where the palette has regions::OPEN: after the editor's 64 regions.
pub const OPEN_TILE: (i32, i32) = (0, 8);

/// The region that the palette has selected. It is where the brush has the
/// first tile.
pub unsafe fn region(palette: *const u8) -> i32 {
    *(palette.add(BRUSH_TILES) as *const u16) as i32
}

/// Selects `region`, which is at (`x`, `y`) in the palette, as a click does.
pub unsafe fn select_region(palette: *const u8, region: i32, (x, y): (i32, i32)) {
    let palette = palette as *mut u8;
    *(palette.add(BRUSH_TILES) as *mut u16) = region as u16;
    *(palette.add(BRUSH_WIDTH) as *mut i32) = 1;
    *(palette.add(BRUSH_HEIGHT) as *mut i32) = 1;
    *(palette.add(SELECTION) as *mut RECT) = RECT { left: x, top: y, right: x + 1, bottom: y + 1 };
}

/// The palette's brush for map view `view`, without the empty rows and
/// columns around its tiles. None when the palette is in region mode or the
/// brush has no tile. With `other`, the palette shows another tileset than
/// the map's, and the brush is what is selected there.
pub unsafe fn brush(view: *const u8, other: bool) -> Option<Brush> {
    let palette = palette(view)?;
    let (width, height) = size(palette)?;
    let from = if other { Some(selection(palette)?) } else { None };
    let tile = |i: usize| {
        let tile = cell(palette, i % width, i / width);
        match &from {
            // The editor's own IDs for tab A depend on the map's tileset.
            Some(Selection { tab: 0, rect }) if tile != [KEEP; LAYERS] => {
                [id_at(0, rect.left + (i % width) as i32, rect.top + (i / width) as i32).unwrap_or(0), 0, 0]
            }
            _ => tile.map(|id| if id == KEEP { 0 } else { id }),
        }
    };
    trim(Brush { width, height, tiles: (0..width * height).map(tile).collect() })
}

/// The tile ID at a column and row of tab `tab` when the palette shows
/// another tileset than the map's. The editor has the same IDs for tabs B to
/// E. Tab A has only the tiles of A5, from its top.
pub fn id_at(tab: i32, col: i32, row: i32) -> Option<u16> {
    let rows = if tab == 0 { 16 } else { 32 };
    let first = if tab == 0 { 0x600 } else { (tab - 1) * 256 };
    ((0..8).contains(&col) && (0..rows).contains(&row) && (0..=4).contains(&tab)).then(|| (first + row * 8 + col) as u16)
}

/// The selection in palette tiles, when the palette shows its tab.
pub unsafe fn shown_selection(palette: *const u8) -> Option<RECT> {
    selection(palette).filter(|s| s.tab == shown_tab(palette)).map(|s| s.rect)
}

fn trim(brush: Brush) -> Option<Brush> {
    let used = |i: &usize| brush.tiles[*i] != [0; LAYERS];
    let cells = || (0..brush.tiles.len()).filter(used);
    let (left, right) = (cells().map(|i| i % brush.width).min()?, cells().map(|i| i % brush.width).max()?);
    let (top, bottom) = (cells().next()? / brush.width, cells().last()? / brush.width);
    let tiles = (top..=bottom).flat_map(|row| &brush.tiles[row * brush.width + left..=row * brush.width + right]).copied().collect();
    Some(Brush { width: right - left + 1, height: bottom - top + 1, tiles })
}

unsafe fn cell_at(palette: *const u8, layer: usize, col: usize, row: usize) -> *mut u16 {
    palette.add(BRUSH_TILES + layer * BRUSH_LAYER + row * BRUSH_ROW + col * 2) as *mut u16
}

/// The brush's tile IDs at (`col`, `row`), as they are in memory.
unsafe fn cell(palette: *const u8, col: usize, row: usize) -> Tile {
    [0, 1, 2].map(|layer| *cell_at(palette, layer, col, row))
}

unsafe fn set_cell(palette: *const u8, col: usize, row: usize, tile: Tile) {
    for (layer, id) in tile.into_iter().enumerate() {
        *cell_at(palette, layer, col, row) = id;
    }
}

/// The palette view's window.
pub unsafe fn window(palette: *const u8) -> HWND {
    *(palette.add(HWND_FIELD) as *const HWND)
}

/// The tiles selected in the palette, which fill the brush.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
struct Selection {
    tab: i32,
    /// In palette tiles, right and bottom exclusive.
    rect: RECT,
}

/// The palette's selection, unless the brush came from the map.
unsafe fn selection(palette: *const u8) -> Option<Selection> {
    let (width, height) = size(palette)?;
    let rect = *(palette.add(SELECTION) as *const RECT);
    let fills = (rect.right - rect.left, rect.bottom - rect.top) == (width as i32, height as i32);
    fills.then_some(Selection { tab: *(palette.add(SELECTION_TAB) as *const i32), rect })
}

/// The tiles left out of the brush.
#[derive(Default)]
pub struct LeftOut {
    /// The selection they were left out of.
    from: Selection,
    /// Column and row in the selection, and what the brush had there.
    tiles: Vec<(usize, usize, Tile)>,
}

impl LeftOut {
    /// Forgets the tiles once the editor has filled the brush again, which
    /// put them back. True when it did.
    pub unsafe fn refresh(&mut self, palette: *const u8) -> bool {
        if self.tiles.is_empty() {
            return false;
        }
        let same = selection(palette) == Some(self.from) && self.tiles.iter().all(|&(col, row, _)| cell(palette, col, row) == [KEEP; LAYERS]);
        if !same {
            self.tiles.clear();
        }
        !same
    }

    /// The tile of the selection at palette tile (`x`, `y`) of the tab
    /// shown. None in a selection of one tile, which has nothing to leave
    /// out.
    pub unsafe fn hit(&self, palette: *const u8, x: i32, y: i32) -> Option<(usize, usize)> {
        let Selection { tab, rect } = selection(palette)?;
        let single = (rect.right - rect.left, rect.bottom - rect.top) == (1, 1);
        let inside = (rect.left..rect.right).contains(&x) && (rect.top..rect.bottom).contains(&y);
        (inside && !single && tab == shown_tab(palette)).then(|| ((x - rect.left) as usize, (y - rect.top) as usize))
    }

    pub fn contains(&self, (col, row): (usize, usize)) -> bool {
        self.tiles.iter().any(|t| (t.0, t.1) == (col, row))
    }

    /// Leaves the selection's tile at (`col`, `row`) out of the brush, or
    /// with `out` false puts it back. True when that changes the brush.
    pub unsafe fn set(&mut self, palette: *const u8, (col, row): (usize, usize), out: bool) -> bool {
        self.refresh(palette);
        let Some(selection) = selection(palette) else { return false };
        match self.tiles.iter().position(|t| (t.0, t.1) == (col, row)) {
            None if out => {
                self.from = selection;
                self.tiles.push((col, row, cell(palette, col, row)));
                set_cell(palette, col, row, [KEEP; LAYERS]);
            }
            Some(i) if !out => set_cell(palette, col, row, self.tiles.swap_remove(i).2),
            _ => return false,
        }
        true
    }

    /// The tiles left out, as palette tiles, when the palette shows their
    /// tab.
    pub unsafe fn shown(&self, palette: *const u8) -> Vec<(i32, i32)> {
        if self.from.tab != shown_tab(palette) || size(palette).is_none() {
            return Vec::new();
        }
        self.tiles.iter().map(|&(col, row, _)| (self.from.rect.left + col as i32, self.from.rect.top + row as i32)).collect()
    }

    /// The selection the tiles were left out of, in palette tiles.
    pub fn selection(&self) -> RECT {
        self.from.rect
    }
}

pub unsafe fn shown_tab(palette: *const u8) -> i32 {
    *(palette.add(SHOWN_TAB) as *const i32)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tile(id: u16) -> Tile {
        [KEEP, KEEP, id]
    }

    /// A palette's memory with tiles 1 to `width` * `height` selected from
    /// (2, 3) in tab B.
    fn fake(width: usize, height: usize) -> Vec<u32> {
        let mut memory = vec![0u32; REGION_MODE / 4 + 1];
        select(memory.as_mut_ptr().cast_const().cast(), width, height);
        memory
    }

    fn select(p: *const u8, width: usize, height: usize) {
        unsafe {
            let put = |offset: usize, v: i32| *(p.add(offset) as *mut i32) = v;
            put(BRUSH_WIDTH, width as i32);
            put(BRUSH_HEIGHT, height as i32);
            put(SELECTION_TAB, 1);
            put(SHOWN_TAB, 1);
            *(p.add(SELECTION) as *mut RECT) = RECT { left: 2, top: 3, right: 2 + width as i32, bottom: 3 + height as i32 };
            for i in 0..width * height {
                set_cell(p, i % width, i / width, tile(i as u16 + 1));
            }
        }
    }

    #[test]
    fn a_left_out_tile_is_kept_on_every_layer_and_comes_back() {
        let mut memory = fake(2, 2);
        let p = memory.as_mut_ptr().cast_const().cast();
        let mut out = LeftOut::default();
        unsafe {
            assert_eq!(out.hit(p, 3, 4), Some((1, 1)));
            assert_eq!(out.hit(p, 4, 4), None);
            assert!(out.set(p, (1, 1), true));
            assert!(!out.set(p, (1, 1), true));
            assert_eq!(cell(p, 1, 1), [KEEP; 3]);
            assert_eq!(cell(p, 0, 1), tile(3));
            assert_eq!(out.shown(p), vec![(3, 4)]);
            assert!(out.set(p, (1, 1), false));
            assert_eq!(cell(p, 1, 1), tile(4));
            assert!(out.shown(p).is_empty());
        }
    }

    #[test]
    fn a_new_selection_forgets_the_tiles_left_out() {
        let mut memory = fake(2, 2);
        let p = memory.as_mut_ptr().cast_const().cast();
        let mut out = LeftOut::default();
        unsafe {
            out.set(p, (0, 0), true);
            assert!(!out.refresh(p));
            // The same tiles, selected again.
            select(p, 2, 2);
            assert!(out.refresh(p));
            assert!(!out.contains((0, 0)));
            // A larger selection keeps no old tile either.
            out.set(p, (0, 0), true);
            select(p, 3, 2);
            assert!(out.set(p, (2, 0), true));
            assert_eq!(out.shown(p), vec![(4, 3)]);
        }
    }

    #[test]
    fn another_tileset_has_the_same_ids_but_for_tab_a() {
        assert_eq!(id_at(1, 0, 0), Some(0));
        assert_eq!(id_at(2, 1, 4), Some(289));
        assert_eq!(id_at(4, 7, 31), Some(1023));
        assert_eq!([id_at(0, 0, 0), id_at(0, 7, 15), id_at(0, 0, 16)], [Some(1536), Some(1663), None]);
        assert_eq!([id_at(1, 8, 0), id_at(1, 0, 32), id_at(5, 0, 0)], [None; 3]);
    }

    #[test]
    fn a_single_tile_is_not_left_out() {
        let memory = fake(1, 1);
        assert_eq!(unsafe { LeftOut::default().hit(memory.as_ptr().cast(), 2, 3) }, None);
    }

    #[test]
    fn trim_drops_only_the_empty_edges() {
        let t = |id: u16| [0, 0, id];
        // The first column and the last row are empty; the hole stays.
        let brush = Brush { width: 3, height: 3, tiles: [0, 1, 2, 0, 0, 3, 0, 0, 0].map(t).to_vec() };
        let trimmed = trim(brush).unwrap();
        assert_eq!((trimmed.width, trimmed.height, trimmed.tiles), (2, 2, [1, 2, 0, 3].map(t).to_vec()));
        assert!(trim(Brush { width: 2, height: 1, tiles: vec![t(0); 2] }).is_none());
    }
}
