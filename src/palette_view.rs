// What the mapper adds to the tile palette, in maps that use it:
//
// - A right click or a right drag on selected tiles leaves them out of the
//   selection or puts them back, so that an object that does not fill a
//   rectangle can be placed without its neighbors. The palette shows the left
//   out ones dark with an X. A new selection has all its tiles.
// - A button after the tabs shows the tiles of another tileset. The palette
//   has an orange frame then.
// - While the Place tool is on, autotiles are dark, as they only go on the
//   grid.
// - After the regions, one that keeps a cell open, see regions.rs.

use crate::fog_image::Pixels;
use crate::mapper::{self, Tool};
use crate::palette::{self, LeftOut};
use crate::patch;
use crate::regions::OPEN;
use crate::sys::*;
use crate::tileset::TILE;
use crate::icons::{self, Icon};
use crate::ui::{add_tips, mix, move_tips, register, Canvas};
use std::cell::RefCell;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};

const TABS_CLASS: &str = "TilePalTab";
const CLASS_NAME: &str = "VxAceParallaxMapperTilesets";
const TIP: &str = "Tiles from another tileset\nFor new objects only. The map keeps its own tileset.";
const OPEN_TIP: &str = "Never blocked\nObjects over the cell don't block the player. Any other region takes it back.";
const T: i32 = TILE as i32;

// The button, in the tab row's client area. The tabs end at x 252 and the
// palette's narrowest row at 273.
const LEFT: i32 = 253;
const TOP: i32 = 2;
const SIZE: i32 = 19;
// Colors copied from the tabs, as 0xRRGGBB: a tab's border, its top and its
// bottom, and the toolbar's color for a checked button.
const BORDER: u32 = 0x5f7698;
const FILL: [u32; 2] = [0x9dbccb, 0xdfe9f6];
const CHECKED: [u32; 2] = [0xfed498, 0xfdb354];
const HOVER_WHITE: f32 = 0.45;
/// A left out tile, as premultiplied ARGB: black over the tile, and the X.
/// Autotiles are as dark while they cannot be placed.
const SHADE: u32 = 0xa000_0000;
const X_COLOR: u32 = 0xffff_5a46;
/// How far the X is from the tile's edges.
const X_INSET: i32 = 9;
/// The width of the selection's frame, which is inside its tiles.
const FRAME: i32 = 4;
/// The frame around the palette with another tileset, and its width.
const OTHER_COLOR: u32 = 0xffef_8b34;
const OTHER_FRAME: usize = 2;
/// The two colors of the palette's background, in squares of 16 pixels.
const BACKGROUND: [u32; 2] = [0xff00_0080, 0xff00_0041];
/// BLENDFUNCTION: source over, opaque but for the source's own alpha.
const BLEND: u32 = u32::from_le_bytes([0, 0, 255, 1]);

/// The palette view: its C++ object, its window and the window's procedure
/// before this one.
static PALETTE: AtomicUsize = AtomicUsize::new(0);
static WINDOW: AtomicUsize = AtomicUsize::new(0);
static ORIG_PROC: AtomicUsize = AtomicUsize::new(0);
/// The editor's imports, before install.
static BEGIN_PAINT: AtomicUsize = AtomicUsize::new(0);
static END_PAINT: AtomicUsize = AtomicUsize::new(0);
/// The button's window.
static BUTTON: AtomicUsize = AtomicUsize::new(0);
static BUTTON_HOVER: AtomicBool = AtomicBool::new(false);
/// The tooltip of the region that keeps a cell open.
static TIPS: AtomicUsize = AtomicUsize::new(0);

type BeginPaintFn = unsafe extern "system" fn(HWND, *mut PAINTSTRUCT) -> HDC;
type EndPaintFn = unsafe extern "system" fn(HWND, *const PAINTSTRUCT) -> BOOL;

/// Where the palette paints while tiles are left out.
struct Buffer {
    dc: HDC,
    bitmap: HGDIOBJ,
    old: HGDIOBJ,
    size: (i32, i32),
}

#[derive(Default)]
struct State {
    buffer: Option<Buffer>,
    out: LeftOut,
    /// While the mouse drags over the selection: whether it leaves tiles out
    /// or puts them back.
    drag: Option<bool>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

/// Registers the button's window class and takes over the editor's painting.
pub unsafe fn install() {
    register(CLASS_NAME, 0, button_proc);
    // EndPaint first: without it, nothing would show the bitmap.
    let Some(end) = patch::hook_import("user32.dll", "EndPaint", end_paint as EndPaintFn as usize) else {
        crate::log!("the editor does not import EndPaint; left out tiles will not show");
        return;
    };
    END_PAINT.store(end, Relaxed);
    match patch::hook_import("user32.dll", "BeginPaint", begin_paint as BeginPaintFn as usize) {
        Some(begin) => BEGIN_PAINT.store(begin, Relaxed),
        None => crate::log!("the editor does not import BeginPaint; left out tiles will not show"),
    }
}

/// Called by each paint of the map view `view`, a C++ object. Takes over the
/// palette's mouse and adds the button the first time.
pub unsafe fn attach(view: *const u8) {
    let Some(palette) = palette::palette(view) else { return };
    let hwnd = palette::window(palette);
    PALETTE.store(palette as usize, Relaxed);
    if hwnd.is_null() || WINDOW.load(Relaxed) == hwnd as usize {
        return;
    }
    let previous = SetWindowLongW(hwnd, GWL_WNDPROC, palette_proc as *const () as usize as i32);
    if previous == 0 {
        crate::log!("could not take over the palette's mouse");
        return;
    }
    ORIG_PROC.store(previous as u32 as usize, Relaxed);
    WINDOW.store(hwnd as usize, Relaxed);
    TIPS.store(add_tips(hwnd, &[(RECT::default(), OPEN_TIP)]) as usize, Relaxed);
    add_button(hwnd);
}

/// True while the palette has the region that keeps a cell open.
unsafe fn has_open(palette: *const u8) -> bool {
    mapper::tagged() && palette::shows_regions(palette)
}

/// Selects no region in place of the one that keeps a cell open, in a map that
/// does not have it.
pub unsafe fn drop_open() {
    let palette = PALETTE.load(Relaxed) as *const u8;
    if !palette.is_null() && !mapper::tagged() && palette::shows_regions(palette) && palette::region(palette) == OPEN {
        palette::select_region(palette, 0, (0, 0));
    }
    redraw();
}

unsafe fn add_button(palette: HWND) {
    let mut tabs = GetWindow(GetParent(palette), GW_CHILD);
    while !tabs.is_null() && class_name(tabs) != TABS_CLASS {
        tabs = GetWindow(tabs, GW_HWNDNEXT);
    }
    if tabs.is_null() {
        crate::log!("no tabs under the palette, so no tileset button");
        return;
    }
    // Without this the tabs paint over the button.
    SetWindowLongW(tabs, GWL_STYLE, GetWindowLongW(tabs, GWL_STYLE) | WS_CLIPCHILDREN as i32);
    let button = CreateWindowExW(
        WS_EX_NOPARENTNOTIFY,
        wide(CLASS_NAME).as_ptr(),
        core::ptr::null(),
        WS_CHILD | WS_VISIBLE,
        LEFT,
        TOP,
        SIZE,
        SIZE,
        tabs,
        core::ptr::null_mut(),
        crate::self_module(),
        core::ptr::null(),
    );
    if button.is_null() {
        crate::log!("could not add the tileset button");
        return;
    }
    BUTTON.store(button as usize, Relaxed);
    add_tips(button, &[(RECT { left: 0, top: 0, right: SIZE, bottom: SIZE }, TIP)]);
    crate::log!("tileset button {:x} by palette {:x}", button as usize, palette as usize);
}

/// Shows the button, or hides it.
pub fn show_button(on: bool) {
    let button = BUTTON.load(Relaxed) as HWND;
    if !button.is_null() {
        unsafe { ShowWindow(button, if on { SW_SHOWNA } else { SW_HIDE }) };
    }
}

fn with<R: Default>(f: impl FnOnce(&mut State) -> R) -> R {
    STATE.with(|s| s.try_borrow_mut().map(|mut s| f(&mut s)).unwrap_or_default())
}

unsafe extern "system" fn palette_proc(hwnd: HWND, msg: u32, wparam: usize, lparam: isize) -> isize {
    let palette = PALETTE.load(Relaxed) as *const u8;
    if catch_unwind(AssertUnwindSafe(|| before(hwnd, palette, msg, lparam))).unwrap_or(false) {
        return 0;
    }
    let result = CallWindowProcW(ORIG_PROC.load(Relaxed), hwnd, msg, wparam, lparam);
    let _ = catch_unwind(AssertUnwindSafe(|| after(hwnd, palette, msg)));
    result
}

/// Handles a message of the palette before the editor. True when the editor
/// must not see it.
unsafe fn before(hwnd: HWND, palette: *const u8, msg: u32, lparam: isize) -> bool {
    match msg {
        WM_PAINT => {
            forget_replaced(hwnd, palette);
            false
        }
        WM_RBUTTONDOWN | WM_RBUTTONDBLCLK if mapper::tagged() => {
            forget_replaced(hwnd, palette);
            let (x, y) = tile_at(hwnd, lparam);
            let hit = with(|s| {
                let hit = s.out.hit(palette, x, y)?;
                s.drag = Some(!s.out.contains(hit));
                Some(())
            });
            if hit.is_none() {
                // The editor selects the tile, like with the left button.
                return false;
            }
            SetCapture(hwnd);
            drag_over(hwnd, palette, lparam);
            true
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK if has_open(palette) && tile_at(hwnd, lparam) == palette::OPEN_TILE => {
            palette::select_region(palette, OPEN, palette::OPEN_TILE);
            InvalidateRect(hwnd, core::ptr::null(), 0);
            true
        }
        WM_MOUSEMOVE => drag_over(hwnd, palette, lparam),
        WM_RBUTTONUP => {
            let dragged = with(|s| s.drag.take()).is_some();
            if dragged {
                ReleaseCapture();
            }
            dragged
        }
        WM_CAPTURECHANGED => {
            with(|s| s.drag = None);
            false
        }
        _ => false,
    }
}

unsafe fn after(hwnd: HWND, palette: *const u8, msg: u32) {
    if msg == WM_PAINT {
        let area = if has_open(palette) { tile_rect(hwnd, palette::OPEN_TILE) } else { RECT::default() };
        move_tips(TIPS.load(Relaxed) as HWND, hwnd, &[(area, "")]);
    }
    if [WM_LBUTTONDOWN, WM_LBUTTONUP, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_MOUSEMOVE].contains(&msg) {
        forget_replaced(hwnd, palette);
        crate::toolbar::update();
    }
    if msg == WM_LBUTTONDOWN {
        mapper::stop_moving_references();
        if mapper::mode() {
            // The user picks tiles to place them.
            mapper::set_tool(Tool::Place);
        }
    }
}

/// The editor's BeginPaint. While it has something to add, the palette paints to
/// a bitmap, and `end_paint` copies it to the window with the marks on it.
/// Marks drawn on the window itself would flicker.
unsafe extern "system" fn begin_paint(hwnd: HWND, ps: *mut PAINTSTRUCT) -> HDC {
    let screen = core::mem::transmute::<usize, BeginPaintFn>(BEGIN_PAINT.load(Relaxed))(hwnd, ps);
    if screen.is_null() || hwnd as usize != WINDOW.load(Relaxed) {
        return screen;
    }
    catch_unwind(AssertUnwindSafe(|| buffer(hwnd, screen))).ok().flatten().unwrap_or(screen)
}

unsafe fn buffer(hwnd: HWND, screen: HDC) -> Option<HDC> {
    let palette = PALETTE.load(Relaxed) as *const u8;
    let other = mapper::other_tileset() && palette::size(palette).is_some();
    with(|s| {
        if s.buffer.is_some() || (s.out.shown(palette).is_empty() && !other && dark_rows(palette) == 0 && !has_open(palette)) {
            return None;
        }
        let mut client = RECT::default();
        GetClientRect(hwnd, &mut client);
        let bitmap = CreateCompatibleBitmap(screen, client.right, client.bottom);
        if bitmap.is_null() {
            return None;
        }
        let dc = CreateCompatibleDC(screen);
        let old = SelectObject(dc, bitmap);
        BitBlt(dc, 0, 0, client.right, client.bottom, screen, 0, 0, SRCCOPY);
        // The editor moves the origin by the scroll position.
        SaveDC(dc);
        s.buffer = Some(Buffer { dc, bitmap, old, size: (client.right, client.bottom) });
        Some(dc)
    })
}

unsafe extern "system" fn end_paint(hwnd: HWND, ps: *const PAINTSTRUCT) -> BOOL {
    if hwnd as usize == WINDOW.load(Relaxed) && !ps.is_null() {
        let _ = catch_unwind(AssertUnwindSafe(|| show_buffer(hwnd, (*ps).hdc)));
    }
    core::mem::transmute::<usize, EndPaintFn>(END_PAINT.load(Relaxed))(hwnd, ps)
}

unsafe fn show_buffer(hwnd: HWND, screen: HDC) {
    let palette = PALETTE.load(Relaxed) as *const u8;
    let Some((buffer, tiles, selection)) = with(|s| Some((s.buffer.take()?, s.out.shown(palette), s.out.selection()))) else { return };
    RestoreDC(buffer.dc, -1);
    if mapper::other_tileset() && palette::size(palette).is_some() {
        draw_other(hwnd, palette, &buffer);
    }
    let dark = dark_rows(palette) * T - GetScrollPos(hwnd, SB_VERT);
    if dark > 0 {
        shade(buffer.dc, buffer.size.0.min(8 * T), dark.min(buffer.size.1));
    }
    mark(hwnd, buffer.dc, &tiles, selection);
    if has_open(palette) {
        draw_open(buffer.dc, tile_rect(hwnd, palette::OPEN_TILE), palette::region(palette) == OPEN);
    }
    // Windows clips this to the part of the window being painted.
    BitBlt(screen, 0, 0, buffer.size.0, buffer.size.1, buffer.dc, 0, 0, SRCCOPY);
    SelectObject(buffer.dc, buffer.old);
    DeleteObject(buffer.bitmap);
    DeleteDC(buffer.dc);
}

/// How many of the palette's top rows have autotiles, while those cannot be
/// placed. Another tileset does not show its autotiles at all.
unsafe fn dark_rows(palette: *const u8) -> i32 {
    let placing = mapper::mode() && mapper::tool() == Tool::Place && !mapper::other_tileset();
    if placing && palette::size(palette).is_some() && palette::shown_tab(palette) == 0 { mapper::autotile_rows() } else { 0 }
}

/// Darkens the top left `width` by `height` pixels of `dc`.
unsafe fn shade(dc: HDC, width: i32, height: i32) {
    let source = CreateCompatibleDC(dc);
    let mut bits = core::ptr::null_mut();
    let header = BITMAPINFOHEADER::top_down(1, 1);
    let bitmap = CreateDIBSection(dc, &header, DIB_RGB_COLORS, &mut bits, core::ptr::null_mut(), 0);
    if !bitmap.is_null() && !bits.is_null() {
        *(bits as *mut u32) = SHADE;
        let old = SelectObject(source, bitmap);
        GdiAlphaBlend(dc, 0, 0, width, height, source, 0, 0, 1, 1, BLEND);
        SelectObject(source, old);
    }
    DeleteObject(bitmap);
    DeleteDC(source);
}

/// Draws the region that keeps a cell open at `at`, with the selection's frame
/// when it is selected.
unsafe fn draw_open(dc: HDC, at: RECT, selected: bool) {
    let source = CreateCompatibleDC(dc);
    let mut bits = core::ptr::null_mut();
    let header = BITMAPINFOHEADER::top_down(T, T);
    let bitmap = CreateDIBSection(dc, &header, DIB_RGB_COLORS, &mut bits, core::ptr::null_mut(), 0);
    if !bitmap.is_null() && !bits.is_null() {
        let pixels = core::slice::from_raw_parts_mut(bits as *mut u32, TILE * TILE);
        pixels.copy_from_slice(&crate::overlay::open_image().at_zoom(0).data);
        for (i, pixel) in pixels.iter_mut().enumerate().filter(|_| selected) {
            let (x, y) = (i as i32 % T, i as i32 / T);
            let from_edge = x.min(y).min(T - 1 - x).min(T - 1 - y);
            if from_edge < FRAME {
                *pixel = if from_edge == 0 || from_edge == FRAME - 1 { 0xff00_0000 } else { 0xffff_ffff };
            }
        }
        let old = SelectObject(source, bitmap);
        GdiAlphaBlend(dc, at.left, at.top, T, T, source, 0, 0, T, T, BLEND);
        SelectObject(source, old);
    }
    DeleteObject(bitmap);
    DeleteDC(source);
}

/// Draws the tileset the user chose over the map's, with the background and
/// the selection's frame as the editor draws them. The editor goes on with
/// the map's tileset and knows nothing of this one.
unsafe fn draw_other(hwnd: HWND, palette: *const u8, buffer: &Buffer) {
    let scroll = (GetScrollPos(hwnd, SB_HORZ), GetScrollPos(hwnd, SB_VERT));
    let (width, height) = (buffer.size.0.min(8 * T) as usize, buffer.size.1 as usize);
    let mut pixels = Pixels::new(width, height);
    for (i, pixel) in pixels.data.iter_mut().enumerate() {
        let (x, y) = ((i % width) as i32 + scroll.0, (i / width) as i32 + scroll.1);
        *pixel = BACKGROUND[((x / 16 + y / 16) % 2) as usize];
    }
    mapper::draw_palette(&mut pixels, palette::shown_tab(palette), scroll);
    if let Some(r) = palette::shown_selection(palette) {
        let (left, top, right, bottom) = (r.left * T - scroll.0, r.top * T - scroll.1, r.right * T - scroll.0, r.bottom * T - scroll.1);
        for y in top.max(0)..bottom.min(height as i32) {
            for x in left.max(0)..right.min(width as i32) {
                let from_edge = (x - left).min(y - top).min(right - 1 - x).min(bottom - 1 - y);
                if from_edge < FRAME {
                    pixels.data[y as usize * width + x as usize] = if from_edge == 0 || from_edge == FRAME - 1 { 0xff00_0000 } else { 0xffff_ffff };
                }
            }
        }
    }
    for (i, pixel) in pixels.data.iter_mut().enumerate() {
        let (x, y) = (i % width, i / width);
        if x.min(y).min(width - 1 - x).min(height - 1 - y) < OTHER_FRAME {
            *pixel = OTHER_COLOR;
        }
    }
    Canvas::from_pixels(&pixels).show(buffer.dc);
}

/// Paints the palette and its button again.
pub fn redraw() {
    for window in [&WINDOW, &BUTTON] {
        let window = window.load(Relaxed) as HWND;
        if !window.is_null() {
            unsafe { InvalidateRect(window, core::ptr::null(), 0) };
        }
    }
}

/// Drops the marks once the editor has filled the brush again.
unsafe fn forget_replaced(hwnd: HWND, palette: *const u8) {
    if with(|s| s.out.refresh(palette)) {
        InvalidateRect(hwnd, core::ptr::null(), 0);
    }
}

/// Leaves out or puts back the tile under the mouse. True while the mouse
/// drags over the selection.
unsafe fn drag_over(hwnd: HWND, palette: *const u8, lparam: isize) -> bool {
    let tile = tile_at(hwnd, lparam);
    let (dragging, changed) = with(|s| {
        let Some(out) = s.drag else { return (false, false) };
        (true, s.out.hit(palette, tile.0, tile.1).is_some_and(|hit| s.out.set(palette, hit, out)))
    });
    if changed {
        InvalidateRect(hwnd, &tile_rect(hwnd, tile), 0);
    }
    dragging
}

/// The palette tile at the client point in `lparam`.
unsafe fn tile_at(hwnd: HWND, lparam: isize) -> (i32, i32) {
    let (x, y) = (lparam as i16 as i32 + GetScrollPos(hwnd, SB_HORZ), (lparam >> 16) as i16 as i32 + GetScrollPos(hwnd, SB_VERT));
    (x.div_euclid(T), y.div_euclid(T))
}

unsafe fn tile_rect(hwnd: HWND, (x, y): (i32, i32)) -> RECT {
    let (left, top) = (x * T - GetScrollPos(hwnd, SB_HORZ), y * T - GetScrollPos(hwnd, SB_VERT));
    RECT { left, top, right: left + T, bottom: top + T }
}

/// Draws the mark of a left out tile on `dc` over each of `tiles`, inside
/// the frame the editor draws around `selection`.
unsafe fn mark(hwnd: HWND, dc: HDC, tiles: &[(i32, i32)], selection: RECT) {
    let source = CreateCompatibleDC(dc);
    let mut bits = core::ptr::null_mut();
    let header = BITMAPINFOHEADER::top_down(T, T);
    let bitmap = CreateDIBSection(dc, &header, DIB_RGB_COLORS, &mut bits, core::ptr::null_mut(), 0);
    if !bitmap.is_null() && !bits.is_null() {
        let pixels = core::slice::from_raw_parts_mut(bits as *mut u32, TILE * TILE);
        for (i, pixel) in pixels.iter_mut().enumerate() {
            let (x, y) = (i as i32 % T, i as i32 / T);
            let inside = (X_INSET..T - X_INSET).contains(&x) && (X_INSET..T - X_INSET).contains(&y);
            let cross = (x - y).abs() <= 1 || (x + y - (T - 1)).abs() <= 1;
            *pixel = if inside && cross { X_COLOR } else { SHADE };
        }
        let old = SelectObject(source, bitmap);
        for &(x, y) in tiles {
            let r = tile_rect(hwnd, (x, y));
            let edge = |on: bool| if on { FRAME } else { 0 };
            let (left, top) = (edge(x == selection.left), edge(y == selection.top));
            let (w, h) = (T - left - edge(x + 1 == selection.right), T - top - edge(y + 1 == selection.bottom));
            GdiAlphaBlend(dc, r.left + left, r.top + top, w, h, source, left, top, w, h, BLEND);
        }
        SelectObject(source, old);
    }
    DeleteObject(bitmap);
    DeleteDC(source);
}

unsafe extern "system" fn button_proc(hwnd: HWND, msg: u32, wparam: usize, lparam: isize) -> isize {
    match catch_unwind(AssertUnwindSafe(|| on_button(hwnd, msg))) {
        Ok(true) => (msg == WM_ERASEBKGND) as isize,
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// Handles a message of the button. False leaves it to Windows.
unsafe fn on_button(hwnd: HWND, msg: u32) -> bool {
    match msg {
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = core::mem::zeroed();
            let dc = BeginPaint(hwnd, &mut ps);
            render(mapper::other_tileset(), BUTTON_HOVER.load(Relaxed)).show(dc);
            EndPaint(hwnd, &ps);
            return true;
        }
        WM_ERASEBKGND => return true,
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            let mut corner = POINT { x: 0, y: SIZE };
            ClientToScreen(hwnd, &mut corner);
            mapper::tileset_menu(hwnd, corner);
            BUTTON_HOVER.store(false, Relaxed);
            mapper::focus_view();
        }
        WM_MOUSEMOVE => {
            if BUTTON_HOVER.swap(true, Relaxed) {
                return true;
            }
            let mut track = TRACKMOUSEEVENT { size: core::mem::size_of::<TRACKMOUSEEVENT>() as u32, flags: TME_LEAVE, hwnd, hover_time: 0 };
            TrackMouseEvent(&mut track);
        }
        WM_MOUSELEAVE => BUTTON_HOVER.store(false, Relaxed),
        _ => return false,
    }
    InvalidateRect(hwnd, core::ptr::null(), 0);
    true
}

fn render(on: bool, hover: bool) -> Canvas {
    let mut canvas = Canvas::new(SIZE, SIZE);
    let [top, bottom] = if on { CHECKED } else { FILL };
    for y in 0..SIZE {
        for x in 0..SIZE {
            let edge = x == 0 || y == 0 || x == SIZE - 1 || y == SIZE - 1;
            let fill = mix(top, bottom, y as f32 / (SIZE - 1) as f32);
            canvas.put(x, y, if edge { BORDER } else { mix(fill, 0xffffff, if hover { HOVER_WHITE } else { 0.0 }) });
        }
    }
    icons::draw(&mut canvas, Icon::More, 2, 1, true);
    canvas
}
