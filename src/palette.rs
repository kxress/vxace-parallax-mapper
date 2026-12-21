// Reads the tile palette's brush: the tiles the next click on the map would
// paint. See docs/editor-internals.md.

use crate::patch;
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
const REGION_MODE: usize = 0x17489c;
/// In the brush, the tile is left as it is on this layer.
const KEEP: u16 = 0xffff;

static MISSING_LOGGED: AtomicBool = AtomicBool::new(false);

pub struct Brush {
    pub width: usize,
    pub height: usize,
    /// Row by row; 0 where the brush has no tile.
    pub tiles: Vec<Tile>,
}

/// The document of map view `view`, the C++ object.
unsafe fn document(view: *const u8) -> *mut u8 {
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
unsafe fn palette(view: *const u8) -> Option<*const u8> {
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

unsafe fn size(palette: *const u8) -> Option<(usize, usize)> {
    let read = |offset: usize| *(palette.add(offset) as *const i32);
    if read(REGION_MODE) != 0 {
        return None;
    }
    let (width, height) = (read(BRUSH_WIDTH) as usize, read(BRUSH_HEIGHT) as usize);
    ((1..=BRUSH_MAX).contains(&width) && (1..=BRUSH_MAX).contains(&height)).then_some((width, height))
}

/// The palette's brush for map view `view`, unless the palette is in region
/// mode or its brush is empty.
pub unsafe fn brush(view: *const u8) -> Option<Brush> {
    let palette = palette(view)?;
    let (width, height) = size(palette)?;
    let mut tiles = Vec::with_capacity(width * height);
    for row in 0..height {
        for col in 0..width {
            let tile = [0, 1, 2].map(|layer| {
                let id = *(palette.add(BRUSH_TILES + layer * BRUSH_LAYER + row * BRUSH_ROW + col * 2) as *const u16);
                if id == KEEP {
                    0
                } else {
                    id
                }
            });
            tiles.push(tile);
        }
    }
    Some(Brush { width, height, tiles })
}
