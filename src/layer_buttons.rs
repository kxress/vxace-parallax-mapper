// Buttons on the editor's toolbar, right after its last button, in maps that
// do not use the mapper. The first shows or hides the layers below the
// player, like F2, and the second those above it, like F3. The third starts
// to use the mapper in the map. In maps that use it, the bar over the map
// (strip.rs) has all of its buttons, and these hide.
//
// They are a window of this DLL placed on the toolbar: the toolbar's own
// buttons are saved to the registry, which the Steam editor shares, so none
// are added there.

use crate::overlay;
use crate::sys::*;
use crate::ui::{self, mix, Canvas, Font, Icon};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicUsize, Ordering::Relaxed};

/// The toolbar's control ID, AFX_IDW_TOOLBAR.
const TOOLBAR_ID: i32 = 59392;
const TOOLBAR_CLASS: &str = "BCGPToolBar:";
const CLASS_NAME: &str = "VxAceParallaxMapperButtons";
const BUTTONS: i32 = 3;
const ICONS: [Icon; BUTTONS as usize] = [Icon::Below, Icon::Above, Icon::Place];
const TIPS: [&str; BUTTONS as usize] = [
    "Show layers below the player (F2)",
    "Show layers above the player (F3)",
    "Use the parallax mapper in this map\nPut tiles anywhere on the map, off the grid, and have them block the player.",
];
const USE_LABEL: &str = "Use mapper...";

// The layout copies the toolbar's, in its client area: the buttons start
// where its last button, Playtest, ends (see overlay::Build); a separator is
// 2 pixels wide with 3 on each side; buttons are 26 by 24 pixels, side by
// side, with the icon 5 pixels in from the button's left and 4 below the
// toolbar's top. A second separator comes before the last button, which has
// a label.
const SEPARATOR_X: i32 = 3;
const FIRST_BUTTON: i32 = 8;
const BUTTON_W: i32 = 26;
const BUTTON_H: i32 = 24;
const BUTTON_TOP: i32 = 0;
const ICON_LEFT: i32 = 5;
const ICON_TOP: i32 = 4;
const WIDTH: i32 = 2 * FIRST_BUTTON + 2 * BUTTON_W + LABELED_W;
/// The width of the button with USE_LABEL.
const LABELED_W: i32 = 112;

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
/// The inside's rounded bottom corners: how far from the left or, when
/// negative, from the right, the row in the button, and the color.
const CHECKED_CORNERS: [(i32, i32, u32); 4] = [(1, 21, 0xe0ebfa), (1, 22, 0xc7d1d4), (-2, 21, 0xd6e5f8), (-2, 22, 0xb8cde8)];
/// How much white a button under the mouse mixes into the checked frame's
/// inside.
const HOVER_WHITE: f32 = 0.6;

static WINDOW: AtomicUsize = AtomicUsize::new(0);
static GAVE_UP: AtomicBool = AtomicBool::new(false);
static TRACKING: AtomicBool = AtomicBool::new(false);
/// The toolbar buttons show.
static SHOWN: AtomicBool = AtomicBool::new(true);
/// The button under the mouse and the one held down, or -1.
static HOVER: AtomicI32 = AtomicI32::new(-1);
static PRESSED: AtomicI32 = AtomicI32::new(-1);

/// Registers a window class of this DLL's.
pub unsafe fn register(name: &str, proc: WNDPROC) -> bool {
    let wide_name = wide(name);
    let class = WNDCLASSW {
        style: 0,
        wnd_proc: proc,
        cls_extra: 0,
        wnd_extra: 0,
        instance: crate::self_module(),
        icon: core::ptr::null_mut(),
        cursor: LoadCursorW(core::ptr::null_mut(), IDC_ARROW as *const u16),
        background: core::ptr::null_mut(),
        menu_name: core::ptr::null(),
        class_name: wide_name.as_ptr(),
    };
    let done = RegisterClassW(&class) != 0;
    if !done {
        crate::log!("could not register the window class {name}");
    }
    done
}

/// Shows the buttons, or hides them.
pub fn show(on: bool) {
    SHOWN.store(on, Relaxed);
    let window = WINDOW.load(Relaxed) as HWND;
    if !window.is_null() {
        unsafe { ShowWindow(window, if on { SW_SHOWNA } else { SW_HIDE }) };
    }
}

/// Registers the buttons' window class and adds them to the toolbar once it
/// exists. Call it from the editor's UI thread.
pub unsafe fn install() {
    if !register(CLASS_NAME, window_proc) {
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
        WS_CHILD | if SHOWN.load(Relaxed) { WS_VISIBLE } else { 0 },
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
/// Returns the tooltips' window, or null.
pub unsafe fn add_tips(window: HWND, areas: &[(RECT, &str)]) -> HWND {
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
        return tips;
    }
    // A width, however large, lets a tooltip have more than one line.
    SendMessageW(tips, TTM_SETMAXTIPWIDTH, 0, 420);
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
    tips
}

fn button_rect(button: i32) -> RECT {
    let left = FIRST_BUTTON + button * BUTTON_W + if button >= 2 { FIRST_BUTTON } else { 0 };
    let width = if button == 2 { LABELED_W } else { BUTTON_W };
    RECT { left, top: BUTTON_TOP, right: left + width, bottom: BUTTON_TOP + BUTTON_H }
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
    let (lower, upper) = overlay::shown();
    match button {
        0 => overlay::show(!lower, upper),
        1 => overlay::show(lower, !upper),
        _ => crate::mapper::use_in_map(true),
    }
}

unsafe fn paint(hwnd: HWND) {
    let mut ps: PAINTSTRUCT = core::mem::zeroed();
    let dc = BeginPaint(hwnd, &mut ps);
    let mut client = RECT::default();
    GetClientRect(hwnd, &mut client);
    let (lower, upper) = overlay::shown();
    render(client.right, client.bottom, [lower, upper, false], HOVER.load(Relaxed), PRESSED.load(Relaxed)).show(dc);
    EndPaint(hwnd, &ps);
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
            frame(&mut canvas, &button_rect(button), 0.0);
        } else if hover == button {
            frame(&mut canvas, &button_rect(button), HOVER_WHITE);
        }
        ui::icon(&mut canvas, ICONS[button as usize], left + ICON_LEFT, ICON_TOP, true);
        if button == 2 {
            canvas.text(left + ICON_LEFT + 21, BUTTON_TOP + BUTTON_H / 2, USE_LABEL, Font::Normal, ui::TEXT);
        }
    }
    canvas
}

/// Draws a checked button's frame at `rect`, with the part `white` of white
/// mixed into its inside.
fn frame(canvas: &mut Canvas, rect: &RECT, white: f32) {
    let (left, top, right, bottom) = (rect.left, rect.top, rect.right - 1, rect.bottom - 1);
    for x in left + 1..right {
        canvas.put(x, top, CHECKED_TOP);
        canvas.put(x, bottom, CHECKED_BOTTOM);
    }
    for (row, y) in (top + 1..bottom).enumerate() {
        canvas.put(left, y, CHECKED_SIDE[row]);
        canvas.put(right, y, CHECKED_SIDE[row]);
        let fill = mix(CHECKED_FILL[row], 0xffffff, white);
        for x in left + 1..right {
            canvas.put(x, y, fill);
        }
    }
    for (x, y, color) in CHECKED_CORNERS {
        let x = if x < 0 { rect.right + x } else { left + x };
        canvas.put(x, top + y, mix(color, 0xffffff, white));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// cargo test preview_buttons -- --ignored
    #[test]
    #[ignore]
    fn preview_buttons() {
        render(WIDTH, 27, [true, false, false], 2, -1).save("target/buttons.png");
    }
}
