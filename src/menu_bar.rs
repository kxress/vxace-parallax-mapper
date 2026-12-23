// The Parallax menu, in the editor's menu bar before Help. Its item is a window
// of this DLL placed on the menu bar, for the reason that toolbar.rs gives.
// native.rs moves Help to make room.

use crate::commands::Command;
use crate::mapper::{self, Tool};
use crate::menu::{self, Bar, End, Entry};
use crate::native;
use crate::sys::*;
use crate::ui::{mix, register, Canvas, Font};
use std::cell::Cell;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

const CLASS_NAME: &str = "VxAceParallaxMapperMenuBar";
const NAME: &str = "Parallax";
/// Asks the item to open its menu.
const WM_OPEN: u32 = WM_APP + 0x2b3;

// Sizes and colors copied from the menu bar. An item is 22 pixels high, and
// has its text 7 pixels from its left.
const HEIGHT: i32 = 22;
const TEXT_LEFT: i32 = 7;
const PADDING: i32 = 15;
const TEXT: u32 = 0x15428b;
const BACKGROUND: u32 = 0xbfdbff;
/// The item under the mouse: its frame, and its inside from the top down.
const HOT: [u32; 3] = [0xffbd69, 0xfff5cc, 0xffdf84];
/// The item while its menu is open, and the shadow on its right.
const OPEN_ITEM: [u32; 3] = [menu::BORDER, 0xe3effe, 0xa3c5f2];
const SHADOW: [u32; 3] = [0x9bb1cd, 0xa8c1e0, 0xb6d0f2];
const SHADOW_TOP: i32 = 4;

/// The menu, where None is a line.
const MENU: [Option<Command>; 20] = [
    Some(Command::Mode),
    None,
    Some(Command::Tool(Tool::Place)),
    Some(Command::Tool(Tool::Select)),
    Some(Command::Tool(Tool::Lasso)),
    None,
    Some(Command::Snap),
    Some(Command::Anchor),
    Some(Command::Group),
    Some(Command::Ungroup),
    Some(Command::SelectAll),
    None,
    Some(Command::Below),
    Some(Command::Above),
    Some(Command::Blocked),
    Some(Command::Reference),
    Some(Command::ReferencePanel),
    None,
    Some(Command::Help),
    Some(Command::Stop),
];

static ITEM: AtomicUsize = AtomicUsize::new(0);
/// The menu bar, and its procedure before this one.
static BAR: AtomicUsize = AtomicUsize::new(0);
static BAR_PROC: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    static HOVER: Cell<bool> = const { Cell::new(false) };
    static OPEN: Cell<bool> = const { Cell::new(false) };
}

pub unsafe fn install() {
    register(CLASS_NAME, 0, window_proc);
}

fn width() -> i32 {
    Canvas::new(1, 1).text_width(NAME, Font::Normal) + PADDING
}

/// Adds the item, once the editor has its menu bar.
pub unsafe fn add() {
    let Some(bar) = native::menu_bar() else {
        crate::log!("no menu bar; the menu Parallax is missing");
        return;
    };
    let item = CreateWindowExW(
        WS_EX_NOPARENTNOTIFY,
        wide(CLASS_NAME).as_ptr(),
        core::ptr::null(),
        WS_CHILD | WS_VISIBLE,
        0,
        0,
        width(),
        HEIGHT,
        bar,
        core::ptr::null_mut(),
        crate::self_module(),
        core::ptr::null(),
    );
    if item.is_null() {
        return;
    }
    ITEM.store(item as usize, Relaxed);
    BAR.store(bar as usize, Relaxed);
    BAR_PROC.store(SetWindowLongW(bar, GWL_WNDPROC, bar_proc as *const () as usize as i32) as u32 as usize, Relaxed);
    crate::log!("menu item {:x} on menu bar {:x}", item as usize, bar as usize);
    arrange();
}

/// The editor lays its menu bar out again when it changes size.
unsafe extern "system" fn bar_proc(hwnd: HWND, msg: u32, wparam: usize, lparam: isize) -> isize {
    if [WM_PAINT, WM_MOUSEMOVE, WM_LBUTTONDOWN].contains(&msg) {
        let _ = catch_unwind(AssertUnwindSafe(|| arrange()));
    }
    let result = CallWindowProcW(BAR_PROC.load(Relaxed), hwnd, msg, wparam, lparam);
    if [WM_SIZE, WM_WINDOWPOSCHANGED].contains(&msg) {
        let _ = catch_unwind(AssertUnwindSafe(|| arrange()));
    }
    result
}

/// Puts the item before Help, and gives the editor's items on each side.
unsafe fn arrange() -> Option<(Vec<RECT>, Vec<RECT>)> {
    let (left, before, after) = native::make_room_in_menu_bar(width())?;
    let (item, bar) = (ITEM.load(Relaxed) as HWND, BAR.load(Relaxed) as HWND);
    if native::left_of(item, bar) != left {
        SetWindowPos(item, core::ptr::null_mut(), left, 0, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
    }
    Some((before, after))
}

/// Opens the menu, from a key.
pub unsafe fn open_soon() {
    PostMessageW(ITEM.load(Relaxed) as HWND, WM_OPEN, 0, 0);
}

unsafe fn open(item: HWND) {
    let Some((before, after)) = arrange() else { return };
    let bar = BAR.load(Relaxed) as HWND;
    let on_screen = |rects: Vec<RECT>| {
        let mut origin = POINT::default();
        ClientToScreen(bar, &mut origin);
        rects.into_iter().map(|r| RECT { left: r.left + origin.x, top: r.top + origin.y, right: r.right + origin.x, bottom: r.bottom + origin.y }).collect()
    };
    let s = mapper::status();
    let entry = |command: &Option<Command>| {
        let Some(command) = command else { return Entry::line() };
        let info = command.info();
        Entry::new(info.icon, info.name, info.key, command.enabled(&s), command.checked(&s))
    };
    // The menu covers the item's last row.
    let mut at = POINT { x: 0, y: HEIGHT - 1 };
    ClientToScreen(item, &mut at);
    show(item, true);
    let end = menu::open(item, at, Some(Bar { item: width(), before: on_screen(before), after: on_screen(after) }), MENU.iter().map(entry).collect());
    show(item, false);
    match end {
        End::Chosen(i) => {
            if let Some(command) = MENU[i] {
                command.run();
            }
        }
        End::Other(mut at) => {
            let mut origin = POINT::default();
            ClientToScreen(bar, &mut origin);
            (at.x, at.y) = (at.x - origin.x, at.y - origin.y);
            let place = (at.y as isize) << 16 | at.x as isize;
            PostMessageW(bar, WM_LBUTTONDOWN, MK_LBUTTON, place);
            PostMessageW(bar, WM_LBUTTONUP, 0, place);
        }
        End::Closed => {}
    }
}

/// Shows the item as it is while its menu is open. It is wider then, for the
/// shadow.
unsafe fn show(item: HWND, open: bool) {
    OPEN.set(open);
    HOVER.set(false);
    let shadow = if open { SHADOW.len() as i32 } else { 0 };
    SetWindowPos(item, core::ptr::null_mut(), 0, 0, width() + shadow, HEIGHT, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
    InvalidateRect(item, core::ptr::null(), 0);
}

fn render(width: i32, hover: bool, open: bool) -> Canvas {
    let mut c = Canvas::new(width + SHADOW.len() as i32, HEIGHT);
    c.fill(0, 0, c.width, HEIGHT, BACKGROUND);
    if hover || open {
        let [edge, top, bottom] = if open { OPEN_ITEM } else { HOT };
        c.fill(1, 0, width - 2, HEIGHT, edge);
        // The open item has no bottom edge: the menu starts there.
        let inside = if open { HEIGHT - 1 } else { HEIGHT - 2 };
        c.fill(0, 1, width, inside, edge);
        c.gradient(1, 1, width - 2, inside, top, bottom);
    }
    if open {
        for (i, color) in SHADOW.into_iter().enumerate() {
            for y in SHADOW_TOP + i as i32..HEIGHT {
                let fade = if y < SHADOW_TOP + 2 + i as i32 { 0.5 } else { 0.0 };
                c.put(width + i as i32, y, mix(color, BACKGROUND, fade));
            }
        }
    }
    c.text(TEXT_LEFT, HEIGHT / 2, NAME, Font::Normal, TEXT);
    c
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wparam: usize, lparam: isize) -> isize {
    match catch_unwind(AssertUnwindSafe(|| handle(hwnd, msg))) {
        Ok(Some(result)) => result,
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe fn handle(hwnd: HWND, msg: u32) -> Option<isize> {
    match msg {
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = core::mem::zeroed();
            let dc = BeginPaint(hwnd, &mut ps);
            render(width(), HOVER.get(), OPEN.get()).show(dc);
            EndPaint(hwnd, &ps);
        }
        WM_ERASEBKGND => return Some(1),
        WM_MOUSEMOVE => {
            if let Some(other) = native::open_menu() {
                // The mouse goes from one open menu to the next.
                PostMessageW(other, WM_CLOSE, 0, 0);
                PostMessageW(hwnd, WM_OPEN, 0, 0);
            } else if !HOVER.replace(true) {
                let mut track = TRACKMOUSEEVENT { size: core::mem::size_of::<TRACKMOUSEEVENT>() as u32, flags: TME_LEAVE, hwnd, hover_time: 0 };
                TrackMouseEvent(&mut track);
                InvalidateRect(hwnd, core::ptr::null(), 0);
            }
        }
        WM_MOUSELEAVE => {
            HOVER.set(false);
            InvalidateRect(hwnd, core::ptr::null(), 0);
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK | WM_OPEN => {
            if !OPEN.get() {
                open(hwnd);
            }
        }
        _ => return None,
    }
    Some(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// cargo test preview_menu_item -- --ignored
    #[test]
    #[ignore]
    fn preview_menu_item() {
        for (name, hover, open) in [("plain", false, false), ("hot", true, false), ("open", false, true)] {
            render(width(), hover, open).save(&format!("target/item_{name}.png"));
        }
    }
}
