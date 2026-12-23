// The mapper's buttons on the editor's toolbar, each among those it is like:
// Redo after Undo, the parallax mode after the Map, Event and Region modes,
// and what shows and hides things after the zooms. While the parallax mode is
// on, its tools take the place of the editor's five drawing tools.
//
// They are windows of this DLL placed on the toolbar: the toolbar's own
// buttons are saved to the registry, which the Steam editor shares, so none
// are added there. native.rs moves those to make room.

use crate::commands::{Command, Info, COMMANDS};
use crate::icons::{self, Icon};
use crate::mapper::{self, Status, Tool};
use crate::native;
use crate::sys::*;
use crate::ui::{add_tips, mix, move_tips, register, Canvas};
use std::cell::{Cell, RefCell};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};

const CLASS_NAME: &str = "VxAceParallaxMapperButtons";

// The layout copies the toolbar's, in its client area: a separator is
// 2 pixels wide with 3 on each side; buttons are 26 by 24 pixels, side by
// side, with the icon 5 pixels in from the button's left and top.
const SEPARATOR_PAD: i32 = 3;
const SEPARATOR_W: i32 = 8;
const BUTTON_W: i32 = 26;
const BUTTON_H: i32 = 24;
const ICON_PAD: i32 = 5;
/// The arrow beside a button.
const ARROW_W: i32 = 15;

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

/// Buttons that are side by side, in a window of their own.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Strip {
    Redo,
    Mode,
    View,
    /// Over the editor's drawing tools, and as wide.
    Tools,
}

const STRIPS: [Strip; 4] = [Strip::Redo, Strip::Mode, Strip::View, Strip::Tools];

impl Strip {
    /// The buttons. How much space they take does not change.
    fn commands(self, s: &Status) -> Vec<Command> {
        match self {
            Strip::Redo => vec![Command::Redo],
            Strip::Mode => vec![Command::Mode],
            Strip::View => vec![Command::Below, Command::Above, Command::Blocked, Command::Reference, Command::ReferencePanel],
            Strip::Tools => {
                let last = match s.tool {
                    // Each click makes one object, so there is nothing to
                    // group.
                    Tool::Place => Command::Anchor,
                    // One button groups or ungroups, whichever the selection
                    // allows.
                    _ if s.groups > 0 && !s.can_group() => Command::Ungroup,
                    _ => Command::Group,
                };
                vec![Command::Tool(Tool::Place), Command::Tool(Tool::Select), Command::Tool(Tool::Lasso), Command::Snap, last]
            }
        }
    }

    /// The strip that starts a group of its own has a separator first.
    fn left(self) -> i32 {
        if self == Strip::View { SEPARATOR_W } else { 0 }
    }

    /// Each button's command, left and width.
    fn buttons(self, s: &Status) -> Vec<(Command, i32, i32)> {
        let mut x = self.left();
        let place = |command| {
            let w = if command == Command::ReferencePanel { ARROW_W } else { BUTTON_W };
            x += w;
            (command, x - w, w)
        };
        self.commands(s).into_iter().map(place).collect()
    }

    fn width(self) -> i32 {
        self.buttons(&Status::default()).last().map_or(0, |&(_, x, w)| x + w)
    }

    fn window(self) -> HWND {
        WINDOWS[self as usize].load(Relaxed) as HWND
    }

    fn of(window: HWND) -> Option<Strip> {
        STRIPS.into_iter().find(|s| s.window() == window)
    }
}

fn render(strip: Strip, height: i32, s: &Status, hover: Option<Command>, pressed: Option<Command>) -> Canvas {
    let mut c = Canvas::new(strip.width(), height);
    for y in 0..height {
        let color = BACKGROUND[(y as usize).min(BACKGROUND.len() - 1)];
        c.fill(0, y, c.width, 1, color);
    }
    if strip.left() > 0 {
        for y in SEPARATOR_ROWS {
            c.put(SEPARATOR_PAD, y, SEPARATOR[0]);
            c.put(SEPARATOR_PAD + 1, y, SEPARATOR[1]);
        }
    }
    for (command, x, w) in strip.buttons(s) {
        let on = command.enabled(s);
        let over = on && hover == Some(command) && (pressed.is_none() || pressed == Some(command));
        if command.checked(s) || (over && pressed.is_some()) {
            frame(&mut c, x, w, 0.0);
        } else if over {
            frame(&mut c, x, w, HOVER_WHITE);
        }
        if command == Command::Anchor {
            icons::draw_anchor(&mut c, s.anchor, x + ICON_PAD, ICON_PAD, on);
            // A corner that says that it opens something.
            for row in 0..4 {
                c.fill(x + w - 3 - row, BUTTON_H - 6 + row, row + 1, 1, 0x1e395b);
            }
            continue;
        }
        let icon = command.info().icon.unwrap_or(Icon::More);
        icons::draw(&mut c, icon, x + if w == ARROW_W { 0 } else { ICON_PAD }, ICON_PAD, on);
    }
    c
}

/// Draws a checked button's frame at `left`, `width` pixels wide, with the
/// part `white` of white mixed into its inside.
fn frame(canvas: &mut Canvas, left: i32, width: i32, white: f32) {
    let (right, bottom) = (left + width - 1, BUTTON_H - 1);
    for x in left + 1..right {
        canvas.put(x, 0, CHECKED_TOP);
        canvas.put(x, bottom, CHECKED_BOTTOM);
    }
    for (row, y) in (1..bottom).enumerate() {
        canvas.put(left, y, CHECKED_SIDE[row]);
        canvas.put(right, y, CHECKED_SIDE[row]);
        let fill = mix(CHECKED_FILL[row], 0xffffff, white);
        for x in left + 1..right {
            canvas.put(x, y, fill);
        }
    }
    for (x, y, color) in CHECKED_CORNERS {
        let x = if x < 0 { left + width + x } else { left + x };
        canvas.put(x, y, mix(color, 0xffffff, white));
    }
}

/// The windows of STRIPS and of their tooltips.
static WINDOWS: [AtomicUsize; 4] = [const { AtomicUsize::new(0) }; 4];
static TIPS: [AtomicUsize; 4] = [const { AtomicUsize::new(0) }; 4];
/// The toolbar, and its procedure before this one.
static TOOLBAR: AtomicUsize = AtomicUsize::new(0);
static TOOLBAR_PROC: AtomicUsize = AtomicUsize::new(0);
static GAVE_UP: AtomicBool = AtomicBool::new(false);

thread_local! {
    static HOVER: Cell<Option<Command>> = const { Cell::new(None) };
    static PRESSED: Cell<Option<Command>> = const { Cell::new(None) };
    static TRACKING: Cell<bool> = const { Cell::new(false) };
    /// The status the buttons last showed.
    static LAST: RefCell<Option<Status>> = const { RefCell::new(None) };
}

/// Registers the buttons' window class and adds them to the toolbar once it
/// exists. Call it from the editor's UI thread.
pub unsafe fn install() {
    if register(CLASS_NAME, 0, window_proc) {
        SetWindowsHookExW(WH_GETMESSAGE, on_message, core::ptr::null_mut(), GetCurrentThreadId());
    }
}

/// Adds the buttons when the toolbar first gets a message, and again if the
/// editor makes a new toolbar.
unsafe extern "system" fn on_message(code: i32, wparam: usize, lparam: isize) -> isize {
    if code == HC_ACTION && wparam == PM_REMOVE && !GAVE_UP.load(Relaxed) {
        let _ = catch_unwind(AssertUnwindSafe(|| add_to_toolbar()));
    }
    CallNextHookEx(core::ptr::null_mut(), code, wparam, lparam)
}

unsafe fn add_to_toolbar() {
    let window = Strip::Redo.window();
    if !window.is_null() && IsWindow(window) != 0 {
        return;
    }
    let Some(toolbar) = native::toolbar() else { return };
    let mut client = RECT::default();
    GetClientRect(toolbar, &mut client);
    let class = wide(CLASS_NAME);
    let windows = STRIPS.map(|strip| {
        // update() shows the tools.
        let style = if strip == Strip::Tools { WS_CHILD } else { WS_CHILD | WS_VISIBLE };
        CreateWindowExW(
            WS_EX_NOPARENTNOTIFY,
            class.as_ptr(),
            core::ptr::null(),
            style,
            0,
            0,
            strip.width(),
            client.bottom,
            toolbar,
            core::ptr::null_mut(),
            crate::self_module(),
            core::ptr::null(),
        )
    });
    if windows.contains(&core::ptr::null_mut()) {
        GAVE_UP.store(true, Relaxed);
        crate::log!("could not add the buttons to toolbar {:x}", toolbar as usize);
        return;
    }
    for (strip, window) in STRIPS.into_iter().zip(windows) {
        WINDOWS[strip as usize].store(window as usize, Relaxed);
        let tips: Vec<String> = COMMANDS.iter().map(Info::tip).collect();
        let areas: Vec<(RECT, &str)> = areas(strip, &Status::default()).into_iter().zip(tips.iter().map(String::as_str)).collect();
        TIPS[strip as usize].store(add_tips(window, &areas) as usize, Relaxed);
    }
    LAST.with(|last| *last.borrow_mut() = None);
    TOOLBAR.store(toolbar as usize, Relaxed);
    TOOLBAR_PROC.store(SetWindowLongW(toolbar, GWL_WNDPROC, toolbar_proc as *const () as usize as i32) as u32 as usize, Relaxed);
    crate::log!("buttons {:x?} on toolbar {:x}", windows.map(|w| w as usize), toolbar as usize);
    arrange();
    update();
    crate::menu_bar::add();
}

/// The editor lays its toolbar out again when it changes size, and shows it
/// right after.
unsafe extern "system" fn toolbar_proc(hwnd: HWND, msg: u32, wparam: usize, lparam: isize) -> isize {
    if [WM_PAINT, WM_MOUSEMOVE, WM_LBUTTONDOWN].contains(&msg) {
        let _ = catch_unwind(AssertUnwindSafe(|| arrange()));
    }
    let result = CallWindowProcW(TOOLBAR_PROC.load(Relaxed), hwnd, msg, wparam, lparam);
    if [WM_SIZE, WM_WINDOWPOSCHANGED].contains(&msg) {
        let _ = catch_unwind(AssertUnwindSafe(|| arrange()));
    }
    result
}

/// Puts the strips where they go among the editor's buttons.
unsafe fn arrange() {
    let after = [(native::UNDO, Strip::Redo), (native::REGION_MODE, Strip::Mode), (native::ZOOM_1_8, Strip::View)];
    let Some((lefts, tools)) = native::make_room(after.map(|(id, strip)| (id, strip.width()))) else { return };
    let toolbar = TOOLBAR.load(Relaxed) as HWND;
    let strips = after.into_iter().map(|a| a.1).zip(lefts).chain([(Strip::Tools, tools)]);
    for (window, left) in strips.map(|(strip, left)| (strip.window(), left)) {
        if native::left_of(window, toolbar) != left {
            SetWindowPos(window, core::ptr::null_mut(), left, 0, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        }
    }
}

/// Shows the buttons and the status bar as things are now, if that changed.
pub fn update() {
    let toolbar = TOOLBAR.load(Relaxed) as HWND;
    if toolbar.is_null() {
        return;
    }
    let status = mapper::status();
    unsafe {
        native::write_status(GetAncestor(toolbar, GA_ROOT), &crate::hints::text(&status));
        if LAST.with(|last| last.borrow_mut().replace(status.clone())).as_ref() == Some(&status) {
            return;
        }
        ShowWindow(Strip::Tools.window(), if status.mode() { SW_SHOWNA } else { SW_HIDE });
        for strip in STRIPS {
            let areas: Vec<(RECT, &str)> = areas(strip, &status).into_iter().map(|area| (area, "")).collect();
            move_tips(TIPS[strip as usize].load(Relaxed) as HWND, strip.window(), &areas);
            InvalidateRect(strip.window(), core::ptr::null(), 0);
        }
        crate::reference_panel::refresh();
    }
}

/// Where `strip` has the button of each of COMMANDS. Those that it does not
/// have are nowhere, and so are their tooltips.
fn areas(strip: Strip, s: &Status) -> Vec<RECT> {
    let buttons = strip.buttons(s);
    let area = |info: &Info| buttons.iter().find(|b| b.0 == info.command).map_or(RECT::default(), |&(_, x, w)| RECT { left: x, top: 0, right: x + w, bottom: BUTTON_H });
    COMMANDS.iter().map(area).collect()
}

/// The button of `strip` at the mouse position in `lparam`.
fn button_at(strip: Strip, lparam: isize) -> Option<Command> {
    let (x, y) = (lparam as i16 as i32, (lparam >> 16) as i16 as i32);
    let found = strip.buttons(&mapper::status()).into_iter().find(|&(_, left, w)| (left..left + w).contains(&x))?;
    (0..BUTTON_H).contains(&y).then_some(found.0)
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wparam: usize, lparam: isize) -> isize {
    match catch_unwind(AssertUnwindSafe(|| handle(hwnd, msg, lparam))) {
        Ok(Some(result)) => result,
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe fn handle(hwnd: HWND, msg: u32, lparam: isize) -> Option<isize> {
    let strip = Strip::of(hwnd)?;
    let set = |state: &'static std::thread::LocalKey<Cell<Option<Command>>>, command: Option<Command>| {
        if state.replace(command) != command {
            InvalidateRect(hwnd, core::ptr::null(), 0);
        }
    };
    match msg {
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = core::mem::zeroed();
            let dc = BeginPaint(hwnd, &mut ps);
            let mut client = RECT::default();
            GetClientRect(hwnd, &mut client);
            render(strip, client.bottom, &mapper::status(), HOVER.get(), PRESSED.get()).show(dc);
            EndPaint(hwnd, &ps);
        }
        WM_ERASEBKGND => return Some(1),
        WM_MOUSEMOVE => {
            if !TRACKING.replace(true) {
                let mut track = TRACKMOUSEEVENT { size: core::mem::size_of::<TRACKMOUSEEVENT>() as u32, flags: TME_LEAVE, hwnd, hover_time: 0 };
                TrackMouseEvent(&mut track);
            }
            set(&HOVER, button_at(strip, lparam));
        }
        WM_MOUSELEAVE => {
            TRACKING.set(false);
            set(&HOVER, None);
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => match button_at(strip, lparam) {
            // Like a menu, the panel opens on the press. The same press
            // closes it when it is open.
            Some(Command::ReferencePanel) => {
                if Command::ReferencePanel.enabled(&mapper::status()) && !crate::reference_panel::just_closed() {
                    open_reference_panel();
                }
            }
            Some(Command::Anchor) => {
                if Command::Anchor.enabled(&mapper::status()) {
                    choose_anchor();
                }
            }
            Some(command) => {
                SetCapture(hwnd);
                set(&HOVER, Some(command));
                set(&PRESSED, Some(command));
            }
            None => {}
        },
        WM_LBUTTONUP => {
            if let Some(command) = PRESSED.replace(None) {
                ReleaseCapture();
                InvalidateRect(hwnd, core::ptr::null(), 0);
                if button_at(strip, lparam) == Some(command) && command.enabled(&mapper::status()) {
                    command.run();
                }
            }
        }
        WM_CAPTURECHANGED => set(&PRESSED, None),
        _ => return None,
    }
    Some(0)
}

/// Opens the square of nine points under its button.
pub unsafe fn choose_anchor() {
    let window = Strip::Tools.window();
    let s = mapper::status();
    let Some((_, x, _)) = Strip::Tools.buttons(&s).into_iter().find(|b| b.0 == Command::Anchor) else { return };
    let mut corner = POINT { x, y: BUTTON_H };
    ClientToScreen(window, &mut corner);
    PRESSED.set(Some(Command::Anchor));
    HOVER.set(Some(Command::Anchor));
    InvalidateRect(window, core::ptr::null(), 0);
    let chosen = crate::menu::pick_point(window, corner, s.anchor);
    PRESSED.set(None);
    HOVER.set(None);
    InvalidateRect(window, core::ptr::null(), 0);
    if let Some(point) = chosen {
        mapper::set_anchor(point);
    }
    mapper::focus_view();
    update();
}

/// Opens the panel for the reference images under their button.
pub unsafe fn open_reference_panel() {
    let window = Strip::View.window();
    if let Some((_, x, _)) = Strip::View.buttons(&mapper::status()).into_iter().find(|b| b.0 == Command::Reference) {
        let mut corner = POINT { x, y: BUTTON_H };
        ClientToScreen(window, &mut corner);
        crate::reference_panel::open(GetAncestor(window, GA_ROOT), corner);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn selecting() -> Status {
        Status { open: true, tagged: true, tool: Tool::Select, selected: 2, ..Default::default() }
    }

    #[test]
    fn the_buttons_never_change_how_much_space_they_take() {
        // The editor's five drawing tools.
        assert_eq!(Strip::Tools.width(), 5 * BUTTON_W);
        assert_eq!((Strip::Redo.width(), Strip::Mode.width(), Strip::View.width()), (26, 26, 8 + 4 * 26 + 15));
        let group = Status { groups: 1, whole_group: true, ..selecting() };
        for s in [selecting(), group, Status { tool: Tool::Reference, ..selecting() }] {
            for strip in STRIPS {
                assert_eq!(strip.buttons(&s).last().map(|b| b.1 + b.2), Some(strip.width()));
            }
        }
    }

    #[test]
    fn the_last_tool_button_does_what_the_selection_allows() {
        let last = |s: Status| Strip::Tools.commands(&s).pop();
        assert_eq!(last(selecting()), Some(Command::Group));
        assert_eq!(last(Status { tool: Tool::Place, ..selecting() }), Some(Command::Anchor));
        assert_eq!(last(Status { groups: 1, whole_group: true, ..selecting() }), Some(Command::Ungroup));
        // A group and another object can still become one group.
        assert_eq!(last(Status { groups: 1, selected: 3, ..selecting() }), Some(Command::Group));
    }

    #[test]
    fn each_button_has_a_tooltip_where_it_is() {
        for strip in STRIPS {
            let shown = areas(strip, &selecting()).into_iter().filter(|r| r.right > r.left).count();
            assert_eq!(shown, strip.commands(&selecting()).len());
        }
    }

    /// cargo test preview_toolbar -- --ignored
    #[test]
    #[ignore]
    fn preview_toolbar() {
        let paint = Status { open: true, tagged: true, shown: (true, true), ..Default::default() };
        let rows = [
            (Status { tagged: false, ..paint.clone() }, Some(Command::Mode)),
            (Status { tool: Tool::Place, references: 1, references_shown: true, ..paint.clone() }, Some(Command::ReferencePanel)),
            (Status { tool: Tool::Select, selected: 3, groups: 1, whole_group: true, can_redo: true, ..paint.clone() }, None),
            (Status { tool: Tool::Lasso, selected: 2, blocked: true, snap: true, ..paint }, Some(Command::Group)),
        ];
        for (i, (status, hover)) in rows.into_iter().enumerate() {
            for strip in STRIPS {
                render(strip, 27, &status, hover, None).save(&format!("target/toolbar{i}_{strip:?}.png"));
            }
        }
    }
}
