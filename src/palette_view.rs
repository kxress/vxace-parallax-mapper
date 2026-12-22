// Leaves tiles out of the palette's selection, so that an object that does
// not fill a rectangle can be placed without its neighbors. A button after
// the palette's tabs turns this on. Then a click or a drag on selected tiles
// leaves them out or puts them back, and the palette shows the left out ones
// dark with an X. Outside the selection the palette selects as usual, and a
// new selection has all its tiles. The tiles stay out after the button is
// turned off.

use crate::layer_buttons::{add_tips, mix_white, Canvas};
use crate::palette::{self, LeftOut};
use crate::sys::*;
use crate::tileset::TILE;
use std::cell::RefCell;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};

const TABS_CLASS: &str = "TilePalTab";
const CLASS_NAME: &str = "VxAceParallaxMapperTilePicker";
const TIP: &str = "Leave tiles out of the selection (click or drag over them)";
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
const HOVER_WHITE: u32 = 45;
/// The icon, four tiles with one left out.
const ICON: [&str; 13] = [
    "bbbbbb.bbbbbb",
    "bttttb.bttttb",
    "bttttb.bttttb",
    "bttttb.bttttb",
    "bttttb.bttttb",
    "bbbbbb.bbbbbb",
    ".............",
    "bbbbbb.x....x",
    "bttttb.xx..xx",
    "bttttb..xxxx.",
    "bttttb...xx..",
    "bttttb..xxxx.",
    "bbbbbb.xx..xx",
];
const TILE_BORDER: u32 = 0x1f4e8c;
const TILE_FILL: u32 = 0x7eb6f0;
const CROSS: u32 = 0xd23a2a;
/// A left out tile, as premultiplied ARGB: black over the tile, and the X.
const SHADE: u32 = 0xa000_0000;
const X_COLOR: u32 = 0xffff_5a46;
/// How far the X is from the tile's edges.
const X_INSET: i32 = 9;
/// BLENDFUNCTION: source over, opaque but for the source's own alpha.
const BLEND: u32 = u32::from_le_bytes([0, 0, 255, 1]);

/// Clicks on the selection leave tiles out.
static ON: AtomicBool = AtomicBool::new(false);
/// The palette view: its C++ object, its window and the window's procedure
/// before this one.
static PALETTE: AtomicUsize = AtomicUsize::new(0);
static WINDOW: AtomicUsize = AtomicUsize::new(0);
static ORIG_PROC: AtomicUsize = AtomicUsize::new(0);
static BUTTON_HOVER: AtomicBool = AtomicBool::new(false);

#[derive(Default)]
struct State {
    out: LeftOut,
    /// While the mouse drags over the selection: whether it leaves tiles out
    /// or puts them back.
    drag: Option<bool>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

/// Registers the button's window class.
pub unsafe fn install() {
    let name = wide(CLASS_NAME);
    let class = WNDCLASSW {
        style: 0,
        wnd_proc: button_proc,
        cls_extra: 0,
        wnd_extra: 0,
        instance: crate::self_module(),
        icon: core::ptr::null_mut(),
        cursor: LoadCursorW(core::ptr::null_mut(), IDC_ARROW as *const u16),
        background: core::ptr::null_mut(),
        menu_name: core::ptr::null(),
        class_name: name.as_ptr(),
    };
    if RegisterClassW(&class) == 0 {
        crate::log!("could not register the tile picker button's window class");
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
    add_button(hwnd);
}

unsafe fn add_button(palette: HWND) {
    let mut tabs = GetWindow(GetParent(palette), GW_CHILD);
    while !tabs.is_null() && class_name(tabs) != TABS_CLASS {
        tabs = GetWindow(tabs, GW_HWNDNEXT);
    }
    if tabs.is_null() {
        crate::log!("no tabs under the palette, so no tile picker button");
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
        crate::log!("could not add the tile picker button");
        return;
    }
    add_tips(button, &[(RECT { left: 0, top: 0, right: SIZE, bottom: SIZE }, TIP)]);
    crate::log!("tile picker button {:x} by palette {:x}", button as usize, palette as usize);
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
            // The editor paints only what changed. Left out tiles are always
            // painted whole, or they would get darker each time.
            forget_replaced(hwnd, palette);
            for tile in with(|s| s.out.shown(palette)) {
                InvalidateRect(hwnd, &tile_rect(hwnd, tile), 0);
            }
            false
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK if ON.load(Relaxed) => {
            forget_replaced(hwnd, palette);
            let (x, y) = tile_at(hwnd, lparam);
            let hit = with(|s| {
                let hit = s.out.hit(palette, x, y)?;
                s.drag = Some(!s.out.contains(hit));
                Some(())
            });
            if hit.is_none() {
                return false;
            }
            SetCapture(hwnd);
            drag_over(hwnd, palette, lparam);
            true
        }
        WM_MOUSEMOVE => drag_over(hwnd, palette, lparam),
        WM_LBUTTONUP => {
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
    match msg {
        WM_PAINT => {
            let tiles = with(|s| s.out.shown(palette));
            if !tiles.is_empty() {
                mark(hwnd, &tiles);
            }
        }
        WM_LBUTTONDOWN | WM_LBUTTONUP | WM_MOUSEMOVE => forget_replaced(hwnd, palette),
        _ => {}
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

/// Draws the mark of a left out tile over each of `tiles`.
unsafe fn mark(hwnd: HWND, tiles: &[(i32, i32)]) {
    let dc = GetDC(hwnd);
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
        for &tile in tiles {
            let r = tile_rect(hwnd, tile);
            GdiAlphaBlend(dc, r.left, r.top, T, T, source, 0, 0, T, T, BLEND);
        }
        SelectObject(source, old);
    }
    DeleteObject(bitmap);
    DeleteDC(source);
    ReleaseDC(hwnd, dc);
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
            render(ON.load(Relaxed), BUTTON_HOVER.load(Relaxed)).show(dc);
            EndPaint(hwnd, &ps);
            return true;
        }
        WM_ERASEBKGND => return true,
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            let on = !ON.fetch_xor(true, Relaxed);
            crate::log!("leave tiles out: {on}");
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
            let fill = mix(top, bottom, y as u32, SIZE as u32 - 1);
            canvas.put(x, y, if edge { BORDER } else { mix_white(fill, if hover { HOVER_WHITE } else { 0 }) });
        }
    }
    let inset = (SIZE - ICON.len() as i32) / 2;
    for (y, row) in (inset..).zip(ICON) {
        for (x, pixel) in (inset..).zip(row.bytes()) {
            match pixel {
                b'b' => canvas.put(x, y, TILE_BORDER),
                b't' => canvas.put(x, y, TILE_FILL),
                b'x' => canvas.put(x, y, CROSS),
                _ => {}
            }
        }
    }
    canvas
}

/// The color `part` of `whole` of the way from `a` to `b`.
fn mix(a: u32, b: u32, part: u32, whole: u32) -> u32 {
    let channel = |shift: u32| (((a >> shift) & 0xff) * (whole - part) + ((b >> shift) & 0xff) * part) / whole << shift;
    channel(16) | channel(8) | channel(0)
}
