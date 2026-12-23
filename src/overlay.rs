// Draws the open map's fog layers and the mapper's sprites on the editor's
// map view, and, when asked, the cells the mapper's tiles block in game.
//
// The map view's OnDraw paints one tile row at a time into a 32-bit DIB
// section, the row strip, and then blits the strip to the window. For each
// tile it calls the view's tile method, which draws, in order: the
// background, tile layers A to C, the upper tile layer, the grid, and the
// events or regions. OnDraw draws the tile cursor after that.
//
// Two patches put the layers between the upper tile layer and the grid, so
// the grid, events, regions and cursor stay on top:
// - OnDraw is detoured to `on_draw`, which decides once per paint which
//   layers to draw.
// - The tile method's call that draws the upper tile layer goes to
//   `upper_layer_stub`, which draws the layers on the tile after it.

use crate::fog_image::{mul, FogImage, Pixels};
use crate::fog_note::{self, Fog};
use crate::passage::Table;
use crate::patch;
use crate::references::Blend;
use crate::sys::*;
use core::ffi::c_void;
use std::cell::RefCell;
use std::collections::HashMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, OnceLock};
use std::time::SystemTime;

const MAP_VIEW_CLASS: &str = "AfxFrameOrView90su";
const MAP_VIEW_ID: i32 = 59649;
/// Fogs deeper than this draw above the player in game.
const PLAYER_DEPTH: i32 = 100;
/// How often the map note is read again, in milliseconds. The note can
/// change in the map properties dialog.
const NOTE_INTERVAL: u32 = 500;
/// The selection's outline width in screen pixels.
const OUTLINE: i32 = 2;
const HOVERED_COLOR: u32 = 0xff2f_86f6;
const GROUP_COLOR: u32 = 0xffef_8b34;
const REFERENCE_COLOR: u32 = 0xff8e_4fd0;
/// Half the size of the squares on a reference image's corners, in screen
/// pixels.
pub const HANDLE: i32 = 5;
/// How strongly the passage view tints, from 0 to 255, a blocked cell and
/// the frame around it.
const BLOCKED_TINT: u8 = 110;
const FRAME_TINT: u8 = 210;
const BLOCKED_COLOR: u32 = 0xff0000;

/// An editor build on Steam. Its default branch has Workshop support; its
/// "original" branch has the editor from before that. Both have the same map
/// view code and fields, at different addresses.
pub struct Build {
    name: &'static str,
    /// How many bytes before the Workshop build's the map view code is.
    code_shift: usize,
    /// The exception handler OnDraw pushes, the only address in the checked
    /// code that differs between the builds.
    on_draw_handler: u32,
    /// The tile palette view's vtable, at the address it has when the exe
    /// loads at 0x400000. Its data moved by another amount than its code.
    pub palette_vtable: usize,
}

const BUILDS: [Build; 2] = [
    Build { name: "Steam, with Workshop", code_shift: 0, on_draw_handler: 0x892c2f, palette_vtable: 0x9010fc },
    Build { name: "Steam, original branch", code_shift: 0x29820, on_draw_handler: 0x85c3bf, palette_vtable: 0x8c5e8c },
];

impl Build {
    /// Where the running editor has the code that is at `addr` in the
    /// Workshop build.
    pub unsafe fn code(&self, addr: usize) -> usize {
        patch::exe_addr(addr - self.code_shift)
    }
}

/// The index in BUILDS of the running editor's build, once install finds it.
static BUILD: AtomicUsize = AtomicUsize::new(usize::MAX);

/// The running editor's build, after install has patched it.
pub fn build() -> Option<&'static Build> {
    BUILDS.get(BUILD.load(Relaxed))
}

// Code and fields of the map view, at the Workshop build's addresses.
/// OnDraw, which starts with push ebp; mov ebp, esp; push -1; push <handler>.
const ON_DRAW: usize = 0x4e9b10;
const ON_DRAW_START: &[u8] = &[0x55, 0x8b, 0xec, 0x6a, 0xff, 0x68];
/// The tile method, whose frame holds the tile's x at [ebp+8] and y at
/// [ebp+0xc]. It saves `this` at [ebp-0x1bc] and passes x and y on here.
const TILE_ARGS: usize = 0x4e9fc3;
const TILE_ARGS_CODE: &[u8] = &[0x8b, 0x45, 0x0c, 0x50, 0x8b, 0x4d, 0x08, 0x51, 0x8b, 0x8d, 0x44, 0xfe, 0xff, 0xff];
/// The tile method drawing the upper tile layer: mov edx, [ebp-0x2c];
/// push edx; mov ecx, [ebp-0x1bc]; call <draw layer>.
const UPPER_LAYER: usize = 0x4ea1bd;
const UPPER_LAYER_CODE: &[u8] = &[0x8b, 0x55, 0xd4, 0x52, 0x8b, 0x8d, 0x44, 0xfe, 0xff, 0xff, 0xe8, 0x74, 0x0a, 0x00, 0x00];
const UPPER_LAYER_CALL: usize = UPPER_LAYER + 10;
/// OnDraw setting the strip's drawing origin for a tile: the strip is at
/// this+0x3058, the origin at strip+0x38 and strip+0x3c.
const STRIP_ORIGIN: usize = 0x4e9d51;
const STRIP_ORIGIN_CODE: &[u8] = &[
    0x8b, 0x85, 0x60, 0xff, 0xff, 0xff, 0x8b, 0x88, 0x58, 0x30, 0x00, 0x00, 0x89, 0x4d, 0x8c, 0x8b, 0x55, 0x8c, 0x8b, 0x45, 0xc4, 0x89, 0x42, 0x38, 0x8b, 0x4d,
    0x8c, 0xc7, 0x41, 0x3c, 0x00, 0x00, 0x00, 0x00,
];
/// The tile method reading the tile size at this+0xaf78.
const TILE_SIZE_READ: usize = 0x4e9f7f;
const TILE_SIZE_READ_CODE: &[u8] = &[0x8b, 0x85, 0x44, 0xfe, 0xff, 0xff, 0x8b, 0x88, 0x78, 0xaf, 0x00, 0x00];
/// CWnd::m_hWnd.
const VIEW_HWND: usize = 0x20;
/// Tile size in screen pixels: 32, 16, 8 or 4.
pub const VIEW_TILE_SIZE: usize = 0xaf78;
const VIEW_STRIP: usize = 0x3058;
const STRIP_BITMAP: usize = 0x2c;
const STRIP_ORIGIN_X: usize = 0x38;
const STRIP_ORIGIN_Y: usize = 0x3c;

type OnDrawFn = unsafe extern "thiscall" fn(*mut u8, *mut c_void);
type DrawLayerFn = unsafe extern "thiscall" fn(*mut u8, usize) -> usize;

static UI_THREAD: AtomicU32 = AtomicU32::new(0);
static ORIG_ON_DRAW: AtomicUsize = AtomicUsize::new(0);
static ORIG_DRAW_LAYER: AtomicUsize = AtomicUsize::new(0);
static LAST_VIEW: AtomicUsize = AtomicUsize::new(0);
pub static SHOW_LOWER: AtomicBool = AtomicBool::new(true);
pub static SHOW_UPPER: AtomicBool = AtomicBool::new(true);
pub static SHOW_ALL: AtomicBool = AtomicBool::new(true);
/// Shows the cells the mapper's tiles block in game.
pub static SHOW_PASSAGE: AtomicBool = AtomicBool::new(false);

struct Layer {
    fog: Fog,
    image: Arc<FogImage>,
}

struct Loaded {
    modified: SystemTime,
    image: Option<Arc<FogImage>>,
}

#[derive(Default)]
struct State {
    map_id: i32,
    note: String,
    /// Map width and height in tiles.
    map_size: (i32, i32),
    /// The images of the map's tileset, in RPG::Tileset#tileset_names order.
    tileset: Vec<String>,
    /// The tileset's flags, by tile id.
    flags: Vec<u16>,
    read_at: Option<u32>,
    layers: Vec<Layer>,
    /// The fogs of the mapper's two layers, as the note has them.
    own: [Option<Fog>; 2],
    images: HashMap<PathBuf, Loaded>,
}

/// An image drawn over the map's tiles, with its top left corner at
/// (`x`, `y`) in map pixels. Items draw in order of depth, like the fogs
/// they are or become in game.
pub struct Item {
    pub x: i32,
    pub y: i32,
    pub opacity: u8,
    pub blend: i32,
    pub depth: i32,
    /// The fog's ID. Of two as deep, the one with the higher ID is on top.
    pub id: i32,
    pub image: Arc<FogImage>,
}

/// A picture stretched to a size in map pixels, drawn over every item.
pub struct Placed {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub opacity: u8,
    pub blend: Blend,
    pub image: Arc<FogImage>,
}

#[derive(Clone, Copy, PartialEq)]
pub enum OutlineKind {
    Selected,
    /// Around what a click would select.
    Hovered,
    /// Around the sprites of a group.
    Group,
    /// Around the reference image that the mouse can move and resize.
    Reference,
}

/// A rectangle in map pixels, outlined over every item.
pub struct Outline {
    pub kind: OutlineKind,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// What the map view's current paint draws on each tile.
struct Paint {
    map_size: (i32, i32),
    items: Vec<Item>,
    references: Vec<Placed>,
    /// Where the reference image's corners are, to draw a square on each.
    handles: Vec<(i32, i32)>,
    outlines: Vec<Outline>,
    /// A closed line through these map pixels, the lasso being drawn.
    lasso: Vec<(i32, i32)>,
    /// Whether the mapper's tiles block each cell of the map, row by row, when
    /// the passage view is on.
    passage: Option<Vec<bool>>,
    /// Whether the user keeps each cell open, when regions or passage show.
    /// Empty when none is.
    open: Vec<bool>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
    static PAINT: RefCell<Option<Paint>> = const { RefCell::new(None) };
}

/// Patches the map view's drawing. Call it from the editor's UI thread, the
/// only thread that may call Ruby.
pub unsafe fn install() -> bool {
    UI_THREAD.store(GetCurrentThreadId(), Relaxed);
    let Some(index) = BUILDS.iter().position(|b| is_running(b)) else {
        crate::log!("this editor build is not one this DLL knows, layers stay off");
        return false;
    };
    let build = &BUILDS[index];
    let Some(on_draw_orig) = patch::detour(build.code(ON_DRAW), 5, on_draw as *const () as usize) else {
        crate::log!("could not allocate the OnDraw detour, layers stay off");
        return false;
    };
    ORIG_ON_DRAW.store(on_draw_orig, Relaxed);
    ORIG_DRAW_LAYER.store(patch::redirect_call(build.code(UPPER_LAYER_CALL), upper_layer_stub as *const () as usize), Relaxed);
    crate::native_undo::install(build);
    BUILD.store(index, Relaxed);
    crate::log!("editor build: {}", build.name);
    true
}

/// True when the running editor has the code `build` patches and relies on.
unsafe fn is_running(build: &Build) -> bool {
    let on_draw = [ON_DRAW_START, &build.on_draw_handler.to_le_bytes()].concat();
    let checks = [
        (ON_DRAW, on_draw.as_slice()),
        (TILE_ARGS, TILE_ARGS_CODE),
        (UPPER_LAYER, UPPER_LAYER_CODE),
        (STRIP_ORIGIN, STRIP_ORIGIN_CODE),
        (TILE_SIZE_READ, TILE_SIZE_READ_CODE),
    ];
    checks.iter().chain(&crate::native_undo::CODE).all(|&(addr, code)| patch::matches(build.code(addr), code))
}

/// Repaints the map view and the toolbar buttons after the layers shown
/// change.
pub fn redraw() {
    let view = LAST_VIEW.load(Relaxed) as HWND;
    unsafe {
        if !view.is_null() && IsWindow(view) != 0 {
            InvalidateRect(view, core::ptr::null(), 0);
        }
    }
    crate::toolbar::update();
}

pub fn toggle_blocked() {
    let on = !SHOW_PASSAGE.fetch_xor(true, Relaxed);
    crate::log!("blocked cells {}", if on { "shown" } else { "hidden" });
    redraw();
}

/// Whether the layers below the player and those above it show.
pub fn shown() -> (bool, bool) {
    let all = SHOW_ALL.load(Relaxed);
    (all && SHOW_LOWER.load(Relaxed), all && SHOW_UPPER.load(Relaxed))
}

/// Shows the layers below the player when `lower` is true and those above it
/// when `upper` is.
pub fn show(lower: bool, upper: bool) {
    SHOW_ALL.store(true, Relaxed);
    SHOW_LOWER.store(lower, Relaxed);
    SHOW_UPPER.store(upper, Relaxed);
    redraw();
}

/// How the region that keeps a cell open looks: half transparent with a white
/// sign, like the editor's regions. The sign is the ring that the tileset's
/// passage settings have for what the player can walk on. Its gray outline shows
/// it on snow.
pub fn open_image() -> &'static FogImage {
    const GRAY: u32 = 0x7888a0;
    static IMAGE: OnceLock<FogImage> = OnceLock::new();
    IMAGE.get_or_init(|| {
        let mut pixels = Pixels::new(32, 32);
        for (i, pixel) in pixels.data.iter_mut().enumerate() {
            let (x, y) = ((i % 32) as f32 - 15.5, (i / 32) as f32 - 15.5);
            let from_ring = (x.hypot(y) - 6.5).abs();
            let ring = |half: f32, alpha: f32| ((half + 0.5 - from_ring).clamp(0.0, 1.0) * alpha) as u8;
            let edge = x.abs().max(y.abs()) > 15.0;
            let cell = if edge { tint(GRAY, 80) } else { tint(0xffffff, 110) };
            let outline = crate::fog_image::over(cell, tint(GRAY, ring(2.2, 80.0)));
            *pixel = crate::fog_image::over(outline, tint(0xffffff, ring(1.0, 240.0)));
        }
        FogImage::new(pixels)
    })
}

/// The images of the open map's fogs that move with it, without the mapper's.
pub fn painted_layers() -> Vec<String> {
    STATE.with(|state| state.try_borrow().map(|s| s.layers.iter().map(|l| l.fog.name.clone()).collect()).unwrap_or_default())
}

/// Has the next paint read the map's note, which changed.
pub fn read_note_again() {
    STATE.with(|state| {
        if let Ok(mut state) = state.try_borrow_mut() {
            state.read_at = None;
        }
    });
    redraw();
}

pub unsafe fn in_dialog(hwnd: HWND) -> bool {
    class_name(GetAncestor(hwnd, GA_ROOT)) == "#32770"
}

/// The main window's map view, not the one in the map picker dialogs.
unsafe fn is_map_view(hwnd: HWND) -> bool {
    GetDlgCtrlID(hwnd) == MAP_VIEW_ID && class_name(hwnd) == MAP_VIEW_CLASS && !in_dialog(hwnd)
}

unsafe extern "thiscall" fn on_draw(view: *mut u8, dc: *mut c_void) {
    let paint = catch_unwind(AssertUnwindSafe(|| prepare(view))).ok().flatten();
    let previous = PAINT.with(|p| p.replace(paint));
    let orig: OnDrawFn = core::mem::transmute(ORIG_ON_DRAW.load(Relaxed));
    orig(view, dc);
    PAINT.with(|p| *p.borrow_mut() = previous);
    // The tileset and the map are known only now.
    let _ = catch_unwind(crate::toolbar::update);
}

unsafe fn prepare(view: *mut u8) -> Option<Paint> {
    let hwnd = *(view.add(VIEW_HWND) as *const HWND);
    if GetCurrentThreadId() != UI_THREAD.load(Relaxed) || hwnd.is_null() || !is_map_view(hwnd) {
        return None;
    }
    LAST_VIEW.store(hwnd as usize, Relaxed);
    crate::mapper::attach(view, hwnd);
    let (lower, upper) = shown();
    STATE.with(|state| {
        let mut state = state.try_borrow_mut().ok()?;
        let read = state.refresh();
        let tagged = state.map_id > 0 && crate::mapper::uses_mapper(&state.note);
        let size = (state.map_size.0 * 32, state.map_size.1 * 32);
        crate::mapper::show_map(state.map_id, size, tagged);
        let passage = tagged && SHOW_PASSAGE.load(Relaxed);
        let open = if tagged && (passage || crate::palette::region_mode(view)) { crate::mapper::open_cells(state.map_id) } else { Vec::new() };
        let references = if tagged { crate::mapper::references(state.map_id) } else { None };
        if !(lower || upper || passage || references.is_some() || open.contains(&true)) {
            return None;
        }
        let (references, corners) = references.unwrap_or_default();
        let handles = corners.map_or(Vec::new(), |c| c.to_vec());
        let mut items: Vec<Item> = state
            .layers
            .iter()
            .filter(|l| if l.fog.depth > PLAYER_DEPTH { upper } else { lower })
            .filter(|l| l.fog.opacity > 0)
            .map(|l| Item { x: 0, y: 0, opacity: l.fog.opacity.min(255) as u8, blend: l.fog.blend, depth: l.fog.depth, id: l.fog.id, image: l.image.clone() })
            .collect();
        let (sprites, mut outlines, lasso) = crate::mapper::items(state.map_id, &state.tileset, &state.flags, [lower, upper], &state.own);
        items.extend(sprites);
        if read && tagged {
            crate::mapper::read_tilesets();
        }
        // A stable sort: the mapper's sprites keep their order in each layer.
        items.sort_by_key(|i| (i.depth, i.id));
        // After items, which finds the brush under the mouse.
        let (width, height) = (state.map_size.0.max(0) as usize, state.map_size.1.max(0) as usize);
        let passage = passage.then(|| crate::mapper::blocked(state.map_id, width, height));
        if let Some([(x, y), _, (right, bottom), _]) = corners {
            outlines.push(Outline { x, y, width: right - x, height: bottom - y, kind: OutlineKind::Reference });
        }
        let shows = !items.is_empty() || !references.is_empty() || !outlines.is_empty() || !lasso.is_empty() || passage.is_some() || open.contains(&true);
        shows.then_some(Paint { open, map_size: state.map_size, items, references, handles, outlines, lasso, passage })
    })
}

/// Replaces the tile method's call that draws the upper tile layer. The
/// tile method's frame is still current, so its ebp gives the tile.
#[unsafe(naked)]
unsafe extern "C" fn upper_layer_stub() {
    core::arch::naked_asm!(
        // The call's argument, at [esp+4] on entry, is at [esp+0xc] after
        // two pushes. x86 computes the address before it moves esp.
        "push dword ptr [ebp + 0xc]",
        "push dword ptr [ebp + 8]",
        "push dword ptr [esp + 0xc]",
        "push ecx",
        "call {draw}",
        "add esp, 16",
        "ret 4",
        draw = sym draw_upper_layer,
    );
}

extern "C" fn draw_upper_layer(view: *mut u8, layer: usize, x: i32, y: i32) -> usize {
    let result = unsafe {
        let orig: DrawLayerFn = core::mem::transmute(ORIG_DRAW_LAYER.load(Relaxed));
        orig(view, layer)
    };
    let _ = catch_unwind(AssertUnwindSafe(|| {
        PAINT.with(|paint| {
            if let Ok(paint) = paint.try_borrow() {
                if let Some(paint) = paint.as_ref() {
                    unsafe { paint.draw_tile(view, x, y) };
                }
            }
        })
    }));
    result
}

impl Paint {
    /// Blends the items over tile (x, y), which the editor just drew in the
    /// row strip, and draws the outlines.
    unsafe fn draw_tile(&self, view: *mut u8, x: i32, y: i32) {
        let tile = *(view.add(VIEW_TILE_SIZE) as *const i32);
        let zoom = match tile {
            32 => 0,
            16 => 1,
            8 => 2,
            4 => 3,
            _ => return,
        };
        let strip = *(view.add(VIEW_STRIP) as *const *const u8);
        if strip.is_null() {
            return;
        }
        let origin_x = *(strip.add(STRIP_ORIGIN_X) as *const i32);
        let origin_y = *(strip.add(STRIP_ORIGIN_Y) as *const i32);
        let bitmap = *(strip.add(STRIP_BITMAP) as *const HGDIOBJ);
        let mut dib: DIBSECTION = core::mem::zeroed();
        let size = core::mem::size_of::<DIBSECTION>() as i32;
        if bitmap.is_null() || GetObjectW(bitmap, size, &mut dib as *mut _ as *mut _) != size {
            return;
        }
        let (width, height) = (dib.bm.bm_width, dib.bm.bm_height);
        if dib.bm.bm_bits.is_null() || dib.bm.bm_bits_pixel != 32 || origin_x < 0 || origin_y < 0 || origin_x + tile > width || origin_y + tile > height {
            return;
        }
        let stride = dib.bm.bm_width_bytes as usize;
        let bottom_up = dib.bmih.bi_height > 0;
        // The tile's top left corner in map pixels at this zoom.
        let (left, top) = (x * tile, y * tile);
        // The strip's pixels from map pixel (map_x, map_y) on, at this zoom.
        let at = |map_x: i32, map_y: i32| {
            let row = origin_y + map_y - top;
            let line = (if bottom_up { height - 1 - row } else { row }) as usize;
            ((dib.bm.bm_bits as *mut u8).add(line * stride) as *mut u32).add((origin_x + map_x - left) as usize)
        };
        let (right, bottom) = ((left + tile).min(self.map_size.0 * tile), (top + tile).min(self.map_size.1 * tile));
        let scale = 1 << zoom;
        GdiFlush();
        for item in &self.items {
            let pixels = item.image.at_zoom(zoom);
            let (ix, iy) = (item.x.div_euclid(scale), item.y.div_euclid(scale));
            let (x0, y0) = (left.max(ix), top.max(iy));
            let (x1, y1) = (right.min(ix + pixels.width as i32), bottom.min(iy + pixels.height as i32));
            if x0 >= x1 {
                continue;
            }
            for map_y in y0..y1 {
                let src = &pixels.data[(map_y - iy) as usize * pixels.width..][(x0 - ix) as usize..(x1 - ix) as usize];
                let dst = core::slice::from_raw_parts_mut(at(x0, map_y), src.len());
                blend(dst, src, item.opacity, item.blend);
            }
        }
        for r in &self.references {
            let (x0, y0) = (left.max(r.x.div_euclid(scale)), top.max(r.y.div_euclid(scale)));
            let (x1, y1) = (right.min((r.x + r.width).div_euclid(scale)), bottom.min((r.y + r.height).div_euclid(scale)));
            if x0 >= x1 || y0 >= y1 {
                continue;
            }
            // How many of the picture's pixels go in one of the screen's.
            // From two on, a smaller copy of the picture is close enough.
            let full = r.image.at_zoom(0);
            let step = (full.width as f32 * scale as f32 / r.width as f32, full.height as f32 * scale as f32 / r.height as f32);
            let level = (step.0.max(1.0).log2() as usize).min(3);
            let picture = r.image.at_zoom(level);
            let step = (step.0 / (1 << level) as f32, step.1 / (1 << level) as f32);
            let offset = (r.x as f32 / scale as f32, r.y as f32 / scale as f32);
            for map_y in y0..y1 {
                let v = (map_y as f32 + 0.5 - offset.1) * step.1;
                for map_x in x0..x1 {
                    let color = picture.sample((map_x as f32 + 0.5 - offset.0) * step.0, v);
                    let pixel = at(map_x, map_y);
                    *pixel = r.blend.mix(*pixel, color, r.opacity);
                }
            }
        }
        let cell = |cells: &[bool]| (0..self.map_size.0).contains(&x) && cells.get((y.max(0) * self.map_size.0 + x) as usize) == Some(&true);
        let open = cell(&self.open);
        if open {
            let image = open_image().at_zoom(zoom);
            for map_y in top..bottom {
                let src = &image.data[(map_y - top) as usize * image.width..][..(right - left) as usize];
                blend(core::slice::from_raw_parts_mut(at(left, map_y), src.len()), src, 255, 0);
            }
        }
        let blocked = !open && self.passage.as_ref().is_some_and(|cells| cell(cells));
        if blocked {
            let thick = (tile / 8).max(1);
            let (inside, frame) = (tint(BLOCKED_COLOR, BLOCKED_TINT), tint(BLOCKED_COLOR, FRAME_TINT));
            for map_y in top..bottom {
                for map_x in left..right {
                    let (from_left, from_top) = (map_x - left, map_y - top);
                    let edge = from_left < thick || from_top < thick || from_left >= tile - thick || from_top >= tile - thick;
                    blend(core::slice::from_raw_parts_mut(at(map_x, map_y), 1), &[if edge { frame } else { inside }], 255, 0);
                }
            }
        }
        for o in &self.outlines {
            let (ox0, oy0) = (o.x.div_euclid(scale), o.y.div_euclid(scale));
            let (ox1, oy1) = ((o.x + o.width).div_euclid(scale), (o.y + o.height).div_euclid(scale));
            for map_y in top.max(oy0)..bottom.min(oy1) {
                for map_x in left.max(ox0)..right.min(ox1) {
                    let edge = map_x < ox0 + OUTLINE || map_x >= ox1 - OUTLINE || map_y < oy0 + OUTLINE || map_y >= oy1 - OUTLINE;
                    if edge {
                        // Dashes of black and white show on any image.
                        let dash = (map_x + map_y).div_euclid(4) % 2 == 0;
                        *at(map_x, map_y) = match o.kind {
                            OutlineKind::Selected if dash => 0xffff_ffff,
                            OutlineKind::Selected => 0xff00_0000,
                            OutlineKind::Hovered => HOVERED_COLOR,
                            OutlineKind::Group => GROUP_COLOR,
                            OutlineKind::Reference => REFERENCE_COLOR,
                        };
                    }
                }
            }
        }
        for &(x, y) in &self.handles {
            let (x, y) = (x.div_euclid(scale), y.div_euclid(scale));
            for map_y in top.max(y - HANDLE)..bottom.min(y + HANDLE) {
                for map_x in left.max(x - HANDLE)..right.min(x + HANDLE) {
                    let edge = (map_x - x).min(map_y - y) == -HANDLE || (map_x - x).max(map_y - y) == HANDLE - 1;
                    *at(map_x, map_y) = if edge { REFERENCE_COLOR } else { 0xffff_ffff };
                }
            }
        }
        // The lasso, as dots OUTLINE pixels wide, dashed along its length.
        let mut along = 0;
        for (i, &(ax, ay)) in self.lasso.iter().enumerate() {
            let (bx, by) = self.lasso[(i + 1) % self.lasso.len()];
            let (ax, ay, bx, by) = (ax.div_euclid(scale), ay.div_euclid(scale), bx.div_euclid(scale), by.div_euclid(scale));
            let steps = (bx - ax).abs().max((by - ay).abs()).max(1);
            let start = along;
            along += steps;
            if ax.max(bx) + OUTLINE <= left || ax.min(bx) >= right || ay.max(by) + OUTLINE <= top || ay.min(by) >= bottom {
                continue;
            }
            for step in 0..steps {
                let (px, py) = (ax + (bx - ax) * step / steps, ay + (by - ay) * step / steps);
                let white = (start + step).div_euclid(4) % 2 == 0;
                for map_y in top.max(py)..bottom.min(py + OUTLINE) {
                    for map_x in left.max(px)..right.min(px + OUTLINE) {
                        *at(map_x, map_y) = if white { 0xffff_ffff } else { 0xff00_0000 };
                    }
                }
            }
        }
    }
}

impl State {
    /// Reads the open map's note, size and tileset from the editor, unless it
    /// did a moment ago. True when it read them.
    fn refresh(&mut self) -> bool {
        let map_id = crate::ruby::get_int("($data_system.edit_map_id.to_i rescue 0)").unwrap_or(0);
        let now = unsafe { GetTickCount() };
        if map_id == self.map_id && self.read_at.is_some_and(|t| now.wrapping_sub(t) < NOTE_INTERVAL) {
            return false;
        }
        if self.read_at.is_none() {
            crate::log!("project folder: {:?}", std::env::current_dir());
        }
        self.read_at = Some(now);
        let map = |field: &str| format!("($data_maps[{map_id}].{field} rescue nil)");
        let note = crate::ruby::get_string(&format!("{}.to_s", map("note"))).unwrap_or_default();
        let width = crate::ruby::get_int(&format!("{}.to_i", map("width"))).unwrap_or(0);
        let height = crate::ruby::get_int(&format!("{}.to_i", map("height"))).unwrap_or(0);
        let tileset = crate::ruby::get_string(&format!("($data_tilesets[$data_maps[{map_id}].tileset_id].tileset_names.join('|') rescue '')"));
        self.tileset = tileset.unwrap_or_default().split('|').map(String::from).collect();
        let flags = crate::ruby::get_string(&format!("($data_tilesets[$data_maps[{map_id}].tileset_id].flags._dump(0).unpack('H*')[0] rescue '')"));
        self.flags = flags.as_deref().and_then(Table::from_hex).map(|t| t.data).unwrap_or_default();
        let changed = map_id != self.map_id || note != self.note;
        self.map_id = map_id;
        self.note = note;
        self.map_size = (width, height);
        let mut layers = Vec::new();
        // The mapper draws its own layers from its sprites, which can be
        // newer than their images, as the note says that they show.
        let mut own = [None, None];
        let generated: Vec<String> = (0..crate::mapper::LAYERS.len()).map(|l| crate::mapper::fog_name(map_id, l)).collect();
        for fog in fog_note::parse(&self.note) {
            if let Some(layer) = generated.iter().position(|name| *name == fog.name) {
                own[layer].get_or_insert(fog);
                continue;
            }
            // In game such a fog scrolls at its own speed, so no fixed place
            // in the editor matches where the player sees it. Drawn anyway,
            // it would lead to tiles placed in the wrong spot.
            if fog.move_rate != 32 || fog.zoom != 100.0 {
                if changed {
                    crate::log!("map {map_id}: skipped fog {} {:?}, it does not move with the map (move {}, zoom {})", fog.id, fog.name, fog.move_rate, fog.zoom);
                }
                continue;
            }
            if changed && fog.hue != 0 {
                crate::log!("map {map_id}: fog {} {:?} has hue {}, drawn without it", fog.id, fog.name, fog.hue);
            }
            if let Some(image) = self.image(&fog.name, changed) {
                layers.push(Layer { fog, image });
            }
        }
        self.own = own;
        layers.sort_by_key(|l| (l.fog.depth, l.fog.id));
        if changed {
            let names: Vec<_> = layers.iter().map(|l| format!("{} (depth {})", l.fog.name, l.fog.depth)).collect();
            crate::log!("map {map_id} ({width}x{height}): layers {names:?}");
        }
        self.layers = layers;
        true
    }

    /// Loads Graphics/Fogs/<name>.png from the project folder, again when
    /// the file changed since the last load.
    fn image(&mut self, name: &str, log_missing: bool) -> Option<Arc<FogImage>> {
        let path = PathBuf::from("Graphics/Fogs").join(format!("{name}.png"));
        let modified = match std::fs::metadata(&path).and_then(|m| m.modified()) {
            Ok(t) => t,
            Err(e) => {
                if log_missing {
                    crate::log!("{}: {e}", path.display());
                }
                return None;
            }
        };
        if let Some(loaded) = self.images.get(&path).filter(|l| l.modified == modified) {
            return loaded.image.clone();
        }
        let started = unsafe { GetTickCount() };
        let image = match FogImage::load(&path) {
            Ok(image) => {
                crate::log!("loaded {} in {} ms", path.display(), unsafe { GetTickCount() }.wrapping_sub(started));
                Some(Arc::new(image))
            }
            Err(e) => {
                crate::log!("{}: {e}", path.display());
                None
            }
        };
        self.images.insert(path, Loaded { modified, image: image.clone() });
        image
    }
}

/// `color`, 0xRRGGBB, as a premultiplied pixel with `alpha`.
fn tint(color: u32, alpha: u8) -> u32 {
    let channel = |shift: u32| (mul((color >> shift) as u8, alpha) as u32) << shift;
    (alpha as u32) << 24 | channel(16) | channel(8) | channel(0)
}

/// Blends premultiplied `src` over `dst` like an RGSS sprite with the given
/// opacity and blend type: 0 normal, 1 add, 2 subtract.
fn blend(dst: &mut [u32], src: &[u32], opacity: u8, blend_type: i32) {
    for (d, &s) in dst.iter_mut().zip(src) {
        let alpha = mul((s >> 24) as u8, opacity);
        if alpha == 0 {
            continue;
        }
        let mut out = *d & 0xff00_0000;
        for shift in [0, 8, 16] {
            let sc = mul((s >> shift) as u8, opacity);
            let dc = (*d >> shift) as u8;
            let v = match blend_type {
                1 => dc.saturating_add(sc),
                2 => dc.saturating_sub(sc),
                _ => sc.saturating_add(mul(dc, 255 - alpha)),
            };
            out |= (v as u32) << shift;
        }
        *d = out;
    }
}
