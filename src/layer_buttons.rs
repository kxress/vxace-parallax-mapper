// Four buttons on the editor's toolbar, right after its last button. The
// first shows or hides the layers below the player, like F2, the second
// those above it, like F3. The third turns the mapper's mode on or off, and
// the fourth the passage view. They are a window of this DLL placed on the
// toolbar: the toolbar's own buttons are saved to the registry, which the
// Steam editor shares, so none are added there.

use crate::overlay;
use crate::sys::*;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicUsize, Ordering::Relaxed};

/// The toolbar's control ID, AFX_IDW_TOOLBAR.
const TOOLBAR_ID: i32 = 59392;
const TOOLBAR_CLASS: &str = "BCGPToolBar:";
const CLASS_NAME: &str = "VxAceParallaxMapperButtons";
const BUTTONS: i32 = 4;
const TIPS: [&str; BUTTONS as usize] = [
    "Layers below the player (F2)",
    "Layers above the player (F3)",
    "Place tiles (Shift: grid, Ctrl: move)",
    "Cells the placed tiles block in game",
];

// The layout copies the toolbar's, in its client area: the buttons start
// where its last button, Playtest, ends (see overlay::Build); a separator is
// 2 pixels wide with 3 on each side; buttons are 26 by 24 pixels, side by
// side, with the icon 5 pixels in from the button's left and 4 below the
// toolbar's top. A second separator comes before the place button.
const SEPARATOR_X: i32 = 3;
const FIRST_BUTTON: i32 = 8;
const BUTTON_W: i32 = 26;
const BUTTON_H: i32 = 24;
const BUTTON_TOP: i32 = 0;
const ICON_LEFT: i32 = 5;
const ICON_TOP: i32 = 4;
const WIDTH: i32 = 2 * FIRST_BUTTON + BUTTONS * BUTTON_W;

// Colors copied from the toolbar, as 0xRRGGBB.
/// The background, from the top row of the toolbar's client area down.
const BACKGROUND: [u32; 24] = [
    0xe3efff, 0xe3efff, 0xe3efff, 0xe3efff, 0xe3efff, 0xe3efff, 0xe2eeff, 0xdfedff, 0xdcebff,
    0xdaeaff, 0xd7e8ff, 0xd4e7ff, 0xd1e5ff, 0xcfe4ff, 0xcce2ff, 0xc9e0ff, 0xc6dfff, 0xc3ddff,
    0xc1dcff, 0xbedaff, 0xbbd9ff, 0xb8d7ff, 0xb6d6ff, 0xb3d4ff,
];
const SEPARATOR: [u32; 2] = [0x76a1da, 0xffffff];
const SEPARATOR_ROWS: core::ops::RangeInclusive<i32> = 4..=19;
/// A checked button's frame: its top and bottom rows, then its sides and its
/// inside for each row in between.
const CHECKED_TOP: u32 = 0xcbb499;
const CHECKED_BOTTOM: u32 = 0x84a7d5;
const CHECKED_SIDE: [u32; 22] = [
    0x87abda, 0x82a6d4, 0x7ca0ce, 0x769bca, 0x6f95c5, 0x698ebf, 0x6389ba, 0x6288ba, 0x5d83b6, 0x5980b2,
    0x557db0, 0x557baf, 0x567db0, 0x587fb2, 0x5c82b5, 0x6187b8, 0x6087b8, 0x668bbe, 0x6d92c1, 0x7398c8,
    0x799ecd, 0x80a3d2,
];
const CHECKED_FILL: [u32; 22] = [
    0xebd1b4, 0xfbdbb5, 0xfed9a9, 0xfed498, 0xfecd86, 0xfec778, 0xfeb456, 0xfeb456, 0xfdb354, 0xfdb759,
    0xfdbc60, 0xfdc268, 0xfdc972, 0xfdd07c, 0xfdd886, 0xfdde8f, 0xfdde8f, 0xfde497, 0xfde99c, 0xfdeb9f,
    0xffe47f, 0xe3edfb,
];
/// The inside's rounded bottom corners, as x and y in the button and color.
const CHECKED_CORNERS: [(i32, i32, u32); 4] =
    [(1, 21, 0xe0ebfa), (1, 22, 0xc7d1d4), (24, 21, 0xd6e5f8), (24, 22, 0xb8cde8)];
/// How much white a button under the mouse mixes into the checked frame's
/// inside.
const HOVER_WHITE: u32 = 60;

/// The layer buttons' icon is two stacked layers, each a diamond given as
/// the first and last pixel of each of its rows. The button's layer is blue
/// and the other grey. Colors are the outline, the lower half and the upper
/// half.
const DIAMOND: [(i32, i32); 8] = [(7, 8), (5, 10), (3, 12), (1, 14), (1, 14), (3, 12), (5, 10), (7, 8)];
const UPPER_LAYER_TOP: i32 = 2;
const LOWER_LAYER_TOP: i32 = 7;
const LIT: [u32; 3] = [0x1f4e8c, 0x4a8fdc, 0x7eb6f0];
const DIM: [u32; 3] = [0x808ca0, 0xe2e8f2, 0xf4f7fc];
/// The place button's layers are orange, and a plus at their bottom right
/// says that clicks add to them.
const PLACE: [u32; 3] = [0x8c4a1f, 0xe8873a, 0xf6b26b];
const PLUS_CENTER: (i32, i32) = (14, 13);
const PLUS_ARM: i32 = 2;
/// The passage button's icon is the passage editor's marks, a blue O and a
/// red X side by side, with their top at MARK_TOP in the icon.
const PASSABLE: [&str; 7] = ["..###..", ".#####.", "##...##", "##...##", "##...##", ".#####.", "..###.."];
const BLOCKS: [&str; 7] = ["##...##", "###.###", ".#####.", "..###..", ".#####.", "###.###", "##...##"];
const MARK_TOP: i32 = 4;
const MARK_GAP: i32 = 2;
const PASSABLE_COLOR: u32 = 0x2e6fd0;
const BLOCKS_COLOR: u32 = 0xd23a2a;

static WINDOW: AtomicUsize = AtomicUsize::new(0);
static GAVE_UP: AtomicBool = AtomicBool::new(false);
static TRACKING: AtomicBool = AtomicBool::new(false);
/// The button under the mouse and the one held down, or -1.
static HOVER: AtomicI32 = AtomicI32::new(-1);
static PRESSED: AtomicI32 = AtomicI32::new(-1);

/// Registers the buttons' window class and adds them to the toolbar once it
/// exists. Call it from the editor's UI thread.
pub unsafe fn install() {
    let name = wide(CLASS_NAME);
    let class = WNDCLASSW {
        style: 0,
        wnd_proc: window_proc,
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
        crate::log!("could not register the layer buttons' window class");
        return;
    }
    SetWindowsHookExW(WH_GETMESSAGE, on_message, core::ptr::null_mut(), GetCurrentThreadId());
}

/// Repaints the buttons after the layers shown change.
pub fn redraw() {
    let window = WINDOW.load(Relaxed) as HWND;
    if !window.is_null() {
        unsafe { InvalidateRect(window, core::ptr::null(), 0) };
    }
}

/// Adds the buttons when the toolbar first gets a message, and again if the
/// editor makes a new toolbar.
unsafe extern "system" fn on_message(code: i32, wparam: usize, lparam: isize) -> isize {
    if code == HC_ACTION && wparam == PM_REMOVE && !GAVE_UP.load(Relaxed) {
        let hwnd = (*(lparam as *const MSG)).hwnd;
        let _ = catch_unwind(AssertUnwindSafe(|| add_to_toolbar(hwnd)));
    }
    CallNextHookEx(core::ptr::null_mut(), code, wparam, lparam)
}

unsafe fn add_to_toolbar(hwnd: HWND) {
    let window = WINDOW.load(Relaxed) as HWND;
    if hwnd.is_null() || (!window.is_null() && IsWindow(window) != 0) {
        return;
    }
    let (Some(toolbar), Some(build)) = (find_toolbar(GetAncestor(hwnd, GA_ROOT)), overlay::build()) else {
        return;
    };
    let mut client = RECT::default();
    GetClientRect(toolbar, &mut client);
    let window = CreateWindowExW(
        WS_EX_NOPARENTNOTIFY,
        wide(CLASS_NAME).as_ptr(),
        core::ptr::null(),
        WS_CHILD | WS_VISIBLE,
        build.toolbar_end,
        0,
        WIDTH,
        client.bottom,
        toolbar,
        core::ptr::null_mut(),
        crate::self_module(),
        core::ptr::null(),
    );
    if window.is_null() {
        GAVE_UP.store(true, Relaxed);
        crate::log!("could not add the layer buttons to toolbar {:x}", toolbar as usize);
        return;
    }
    WINDOW.store(window as usize, Relaxed);
    let tips: Vec<(RECT, &str)> = (0..).map(button_rect).zip(TIPS).collect();
    add_tips(window, &tips);
    crate::log!("layer buttons {:x} on toolbar {:x}", window as usize, toolbar as usize);
}

unsafe fn find_toolbar(frame: HWND) -> Option<HWND> {
    let mut child = GetWindow(frame, GW_CHILD);
    while !child.is_null() {
        if GetDlgCtrlID(child) == TOOLBAR_ID && class_name(child).starts_with(TOOLBAR_CLASS) {
            return Some(child);
        }
        child = GetWindow(child, GW_HWNDNEXT);
    }
    None
}

/// Shows each text of `areas` as a tooltip over its part of `window`.
pub unsafe fn add_tips(window: HWND, areas: &[(RECT, &str)]) {
    let init = INITCOMMONCONTROLSEX { size: core::mem::size_of::<INITCOMMONCONTROLSEX>() as u32, icc: ICC_BAR_CLASSES };
    InitCommonControlsEx(&init);
    let tips = CreateWindowExW(
        WS_EX_TOPMOST,
        wide("tooltips_class32").as_ptr(),
        core::ptr::null(),
        WS_POPUP | TTS_ALWAYSTIP | TTS_NOPREFIX,
        CW_USEDEFAULT,
        CW_USEDEFAULT,
        CW_USEDEFAULT,
        CW_USEDEFAULT,
        window,
        core::ptr::null_mut(),
        crate::self_module(),
        core::ptr::null(),
    );
    if tips.is_null() {
        return;
    }
    for (i, &(rect, tip)) in areas.iter().enumerate() {
        // The tooltip control keeps its own copy of the text.
        let text = wide(tip);
        let info = TOOLINFOW {
            size: core::mem::size_of::<TOOLINFOW>() as u32,
            flags: TTF_SUBCLASS,
            hwnd: window,
            id: i,
            rect,
            instance: core::ptr::null_mut(),
            text: text.as_ptr(),
        };
        SendMessageW(tips, TTM_ADDTOOLW, 0, &info as *const TOOLINFOW as isize);
    }
}

fn button_rect(button: i32) -> RECT {
    let left = FIRST_BUTTON + button * BUTTON_W + if button >= 2 { FIRST_BUTTON } else { 0 };
    RECT { left, top: BUTTON_TOP, right: left + BUTTON_W, bottom: BUTTON_TOP + BUTTON_H }
}

/// The button at the mouse position in `lparam`, or -1.
fn button_at(lparam: isize) -> i32 {
    let (x, y) = (lparam as i16 as i32, (lparam >> 16) as i16 as i32);
    (0..BUTTONS)
        .find(|&i| {
            let r = button_rect(i);
            (r.left..r.right).contains(&x) && (r.top..r.bottom).contains(&y)
        })
        .unwrap_or(-1)
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wparam: usize, lparam: isize) -> isize {
    match catch_unwind(AssertUnwindSafe(|| handle(hwnd, msg, lparam))) {
        Ok(Some(result)) => result,
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe fn handle(hwnd: HWND, msg: u32, lparam: isize) -> Option<isize> {
    let set = |state: &AtomicI32, button: i32| {
        if state.swap(button, Relaxed) != button {
            InvalidateRect(hwnd, core::ptr::null(), 0);
        }
    };
    match msg {
        WM_PAINT => paint(hwnd),
        WM_ERASEBKGND => return Some(1),
        WM_MOUSEMOVE => {
            if !TRACKING.swap(true, Relaxed) {
                let mut track = TRACKMOUSEEVENT {
                    size: core::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    flags: TME_LEAVE,
                    hwnd,
                    hover_time: 0,
                };
                TrackMouseEvent(&mut track);
            }
            set(&HOVER, button_at(lparam));
        }
        WM_MOUSELEAVE => {
            TRACKING.store(false, Relaxed);
            set(&HOVER, -1);
        }
        WM_LBUTTONDOWN => {
            let button = button_at(lparam);
            if button >= 0 {
                SetCapture(hwnd);
                set(&PRESSED, button);
            }
        }
        WM_LBUTTONUP => {
            let button = PRESSED.swap(-1, Relaxed);
            if button >= 0 {
                ReleaseCapture();
                InvalidateRect(hwnd, core::ptr::null(), 0);
                if button_at(lparam) == button {
                    toggle(button);
                }
            }
        }
        WM_CAPTURECHANGED => set(&PRESSED, -1),
        _ => return None,
    }
    Some(0)
}

fn toggle(button: i32) {
    if button == 2 {
        let on = !crate::mapper::mode();
        crate::log!("buttons: mapper mode {on}");
        crate::mapper::set_mode(on);
        redraw();
        return;
    }
    if button == 3 {
        let on = !overlay::SHOW_PASSAGE.load(Relaxed);
        crate::log!("buttons: passage {on}");
        overlay::SHOW_PASSAGE.store(on, Relaxed);
        overlay::redraw();
        if on && !overlay::map_marks_regions() {
            crate::mapper::explain_no_tag();
        }
        return;
    }
    let (lower, upper) = overlay::shown();
    let (lower, upper) = if button == 0 { (!lower, upper) } else { (lower, !upper) };
    crate::log!("buttons: layers below the player {lower}, above it {upper}");
    overlay::show(lower, upper);
}

unsafe fn paint(hwnd: HWND) {
    let mut ps: PAINTSTRUCT = core::mem::zeroed();
    let dc = BeginPaint(hwnd, &mut ps);
    let mut client = RECT::default();
    GetClientRect(hwnd, &mut client);
    let (lower, upper) = overlay::shown();
    let checked = [lower, upper, crate::mapper::mode(), overlay::SHOW_PASSAGE.load(Relaxed)];
    let canvas = render(client.right, client.bottom, checked, HOVER.load(Relaxed), PRESSED.load(Relaxed));
    canvas.show(dc);
    EndPaint(hwnd, &ps);
}

pub struct Canvas {
    width: i32,
    height: i32,
    /// 0xRRGGBB, which is the byte order a 32-bit DIB wants.
    pixels: Vec<u32>,
}

impl Canvas {
    pub fn new(width: i32, height: i32) -> Canvas {
        let (width, height) = (width.max(1), height.max(1));
        Canvas { width, height, pixels: vec![0; (width * height) as usize] }
    }

    /// Copies the canvas to the top left corner of `dc`.
    pub unsafe fn show(&self, dc: HDC) {
        let (w, h) = (self.width as u32, self.height as u32);
        let header = BITMAPINFOHEADER::top_down(self.width, self.height);
        SetDIBitsToDevice(dc, 0, 0, w, h, 0, 0, 0, h, self.pixels.as_ptr().cast(), &header, DIB_RGB_COLORS);
    }

    pub fn put(&mut self, x: i32, y: i32, color: u32) {
        if (0..self.width).contains(&x) && (0..self.height).contains(&y) {
            self.pixels[(y * self.width + x) as usize] = color;
        }
    }
}

fn render(width: i32, height: i32, checked: [bool; BUTTONS as usize], hover: i32, pressed: i32) -> Canvas {
    let mut canvas = Canvas::new(width, height);
    for y in 0..height {
        let color = BACKGROUND[(y as usize).min(BACKGROUND.len() - 1)];
        for x in 0..width {
            canvas.put(x, y, color);
        }
    }
    for separator in [SEPARATOR_X, FIRST_BUTTON + 2 * BUTTON_W + SEPARATOR_X] {
        for y in SEPARATOR_ROWS {
            canvas.put(separator, y, SEPARATOR[0]);
            canvas.put(separator + 1, y, SEPARATOR[1]);
        }
    }
    for button in 0..BUTTONS {
        let left = button_rect(button).left;
        if checked[button as usize] || pressed == button {
            frame(&mut canvas, left, 0);
        } else if hover == button {
            frame(&mut canvas, left, HOVER_WHITE);
        }
        let (x, y) = (left + ICON_LEFT, ICON_TOP);
        match button {
            3 => marks(&mut canvas, x, y + MARK_TOP),
            _ => {
                let (lower, upper) = [(LIT, DIM), (DIM, LIT), (PLACE, PLACE)][button as usize];
                layer(&mut canvas, x, y + LOWER_LAYER_TOP, lower);
                layer(&mut canvas, x, y + UPPER_LAYER_TOP, upper);
                if button == 2 {
                    plus(&mut canvas, x + PLUS_CENTER.0, y + PLUS_CENTER.1);
                }
            }
        }
    }
    canvas
}

/// Draws an O and an X side by side with their top left at (`left`, `top`).
fn marks(canvas: &mut Canvas, left: i32, top: i32) {
    let x_left = left + PASSABLE[0].len() as i32 + MARK_GAP;
    for (mark, left, color) in [(PASSABLE, left, PASSABLE_COLOR), (BLOCKS, x_left, BLOCKS_COLOR)] {
        for (y, row) in (top..).zip(mark) {
            for (x, pixel) in (left..).zip(row.bytes()) {
                if pixel == b'#' {
                    canvas.put(x, y, color);
                }
            }
        }
    }
}

/// Draws a checked button's frame at `left`, with `white` percent of white
/// mixed into its inside.
fn frame(canvas: &mut Canvas, left: i32, white: u32) {
    let (top, bottom, right) = (BUTTON_TOP, BUTTON_TOP + BUTTON_H - 1, left + BUTTON_W - 1);
    for x in left + 1..right {
        canvas.put(x, top, CHECKED_TOP);
        canvas.put(x, bottom, CHECKED_BOTTOM);
    }
    for (row, y) in (top + 1..bottom).enumerate() {
        canvas.put(left, y, CHECKED_SIDE[row]);
        canvas.put(right, y, CHECKED_SIDE[row]);
        let fill = mix_white(CHECKED_FILL[row], white);
        for x in left + 1..right {
            canvas.put(x, y, fill);
        }
    }
    for (x, y, color) in CHECKED_CORNERS {
        canvas.put(left + x, top + y, mix_white(color, white));
    }
}

pub fn mix_white(color: u32, white: u32) -> u32 {
    let channel = |shift: u32| {
        let c = (color >> shift) & 0xff;
        (c + (0xff - c) * white / 100) << shift
    };
    channel(16) | channel(8) | channel(0)
}

/// Draws a plus centered at (`x`, `y`), dark with a white edge so that it
/// shows on either layer.
fn plus(canvas: &mut Canvas, x: i32, y: i32) {
    for d in -PLUS_ARM - 1..=PLUS_ARM + 1 {
        for side in [-1, 1] {
            canvas.put(x + d, y + side, 0xffffff);
            canvas.put(x + side, y + d, 0xffffff);
        }
    }
    for d in -PLUS_ARM..=PLUS_ARM {
        canvas.put(x + d, y, PLACE[0]);
        canvas.put(x, y + d, PLACE[0]);
    }
}

/// Draws one layer of the icon with its top row at `top`.
fn layer(canvas: &mut Canvas, left: i32, top: i32, [outline, lower, upper]: [u32; 3]) {
    let last = DIAMOND.len() as i32 - 1;
    for (row, &(first, end)) in (0..).zip(DIAMOND.iter()) {
        for x in first..=end {
            let edge = x <= first + 1 || x >= end - 1 || row == 0 || row == last;
            let color = if edge { outline } else if row < 4 { upper } else { lower };
            canvas.put(left + x, top + row, color);
        }
    }
}
