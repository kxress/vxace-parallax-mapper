// The mapper's buttons on the editor's toolbar, right after its last button.
// In maps that do not use the mapper, they show the layers below and above
// the player, and start to use it. In the others, the mapper's tools and
// commands take the place of that last one. Redo is beside the editor's Undo.
//
// They are two windows of this DLL placed on the toolbar: the toolbar's own
// buttons are saved to the registry, which the Steam editor shares, so none
// are added there. native.rs moves those after Undo to make room for Redo.

use crate::mapper::{self, Status, Tool};
use crate::native;
use crate::overlay;
use crate::sys::*;
use crate::ui::{self, add_tips, mix, move_tips, register, Canvas, Font, Icon};
use std::cell::{Cell, RefCell};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};

const CLASS_NAME: &str = "VxAceParallaxMapperButtons";

// The layout copies the toolbar's, in its client area: the buttons start
// where its last button, Playtest, ends; a separator is
// 2 pixels wide with 3 on each side; buttons are 26 by 24 pixels, side by
// side, with the icon 5 pixels in from the button's left and 4 below the
// toolbar's top.
const SEPARATOR_PAD: i32 = 3;
const SEPARATOR_W: i32 = 8;
const BUTTON_H: i32 = 24;
const ICON: i32 = 16;
const ICON_LEFT: i32 = 5;
const ICON_TOP: i32 = 4;
/// The arrow at the right end of a button.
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

#[derive(Clone, Copy, PartialEq, Debug)]
enum Command {
    Below,
    Above,
    Use,
    Blocked,
    /// Shows or hides the reference images.
    Reference,
    /// The arrow on that button, which opens their panel.
    ReferencePanel,
    Tool(Tool),
    /// Opens the menu with all the commands.
    Mapper,
    Snap,
    Redo,
    Group,
    Ungroup,
    /// Stops moving the reference images.
    Done,
}

struct Item {
    command: Command,
    icon: Option<Icon>,
    /// Shows in a wide toolbar, and the labels of `kept` also in a narrower
    /// one.
    label: &'static str,
    kept: bool,
    tip: &'static str,
}

const fn item(command: Command, icon: Option<Icon>, label: &'static str, kept: bool, tip: &'static str) -> Item {
    Item { command, icon, label, kept, tip }
}

const ITEMS: [Item; 15] = [
    item(Command::Below, Some(Icon::Below), "", false, "Show layers below the player (F2)"),
    item(Command::Above, Some(Icon::Above), "", false, "Show layers above the player (F3)"),
    item(Command::Use, Some(Icon::Place), "Use mapper...", true, "Use the parallax mapper in this map\nPut tiles anywhere on the map, off the grid, and have them block the player."),
    item(Command::Blocked, Some(Icon::Blocked), "", false, "Show blocked cells (B)\nThe cells the objects block in game, by the X in the tileset."),
    item(Command::Reference, Some(Icon::Picture), "", false, "Show or hide the reference image (R)\nOnly the editor shows it, never the game."),
    item(Command::ReferencePanel, None, "", false, "Add a reference image, or change its opacity, size and position"),
    item(Command::Tool(Tool::Place), Some(Icon::Place), "Place", true, "Place (P)\nPuts the tiles selected in the palette anywhere on the map, as one object."),
    item(Command::Tool(Tool::Select), Some(Icon::Select), "Select", true, "Select (S)\nClick an object to select it and drag to move it.\nDrag from empty ground for a rectangle."),
    item(Command::Tool(Tool::Lasso), Some(Icon::Lasso), "Lasso", true, "Lasso (L)
Draw a line around the objects to select. Alt+drag does it with any tool."),
    item(Command::Mapper, None, "Mapper", true, "All the mapper's commands, and help"),
    item(Command::Snap, Some(Icon::Grid), "Snap", false, "Snap to grid (G)\nWhat you place or move lines up with the map's grid.\nHold Shift to do the opposite."),
    item(Command::Redo, Some(Icon::Redo), "", false, "Redo (Ctrl+Y)"),
    item(Command::Group, Some(Icon::Group), "Group", false, "Group (Ctrl+G)\nJoins the selected objects, so that they are selected and moved together."),
    item(Command::Ungroup, Some(Icon::Ungroup), "Ungroup", false, "Ungroup (Ctrl+Shift+G)\nMakes the selected group separate objects again."),
    item(Command::Done, Some(Icon::Done), "Done", true, "Done (Esc)\nBack to the tool from before."),
];

fn item_of(command: Command) -> &'static Item {
    ITEMS.iter().find(|i| i.command == command).unwrap_or(&ITEMS[0])
}

/// The buttons, in groups with a line between them. Those of the tool in use
/// come last, so that the others stay where they are.
fn groups(s: &Status) -> Vec<Vec<Command>> {
    if !s.open {
        return Vec::new();
    }
    if !s.tagged {
        return vec![vec![Command::Below, Command::Above], vec![Command::Use]];
    }
    let mut groups = vec![
        vec![Command::Below, Command::Above, Command::Blocked, Command::Reference, Command::ReferencePanel],
        vec![Command::Tool(Tool::Place), Command::Tool(Tool::Select), Command::Tool(Tool::Lasso)],
        vec![Command::Mapper],
    ];
    match s.tool {
        Tool::Paint => {}
        Tool::Reference => groups.push(vec![Command::Snap, Command::Done]),
        _ => {
            let mut own = vec![Command::Snap];
            if s.can_group() {
                own.push(Command::Group);
            } else if s.groups > 0 {
                own.push(Command::Ungroup);
            }
            groups.push(own);
        }
    }
    groups
}

#[derive(Clone, Copy)]
struct Button {
    command: Command,
    x: i32,
    w: i32,
    labeled: bool,
}

#[derive(Default)]
struct Layout {
    buttons: Vec<Button>,
    separators: Vec<i32>,
    width: i32,
}

/// What goes away first on a narrow toolbar. The tools stay as long as they
/// can, and the menu, which is not here, always does. What is not in the menu
/// has a key.
const LEAST_NEEDED: [Command; 13] = [
    Command::Group,
    Command::Ungroup,
    Command::Snap,
    Command::ReferencePanel,
    Command::Reference,
    Command::Blocked,
    Command::Above,
    Command::Below,
    Command::Tool(Tool::Lasso),
    Command::Tool(Tool::Select),
    Command::Tool(Tool::Place),
    Command::Done,
    Command::Use,
];

/// Places the buttons for `s` in at most `width` pixels. Labels go away
/// first, then buttons.
fn layout(s: &Status, width: i32, text_width: impl Fn(&str) -> i32) -> Layout {
    let mut groups = groups(s);
    for level in 0..3 {
        let l = place(&groups, level, &text_width);
        if l.width <= width {
            return l;
        }
    }
    let mut l = place(&groups, 3, &text_width);
    for command in LEAST_NEEDED {
        if l.width <= width {
            break;
        }
        groups.iter_mut().for_each(|g| g.retain(|&c| c != command));
        l = place(&groups, 3, &text_width);
    }
    l
}

/// Places the buttons of `groups`, with fewer labels for a higher `level`.
fn place(groups: &[Vec<Command>], level: usize, text_width: impl Fn(&str) -> i32) -> Layout {
    let mut l = Layout::default();
    let mut x = 0;
    for group in groups.iter().filter(|g| !g.is_empty()) {
        l.separators.push(x + SEPARATOR_PAD);
        x += SEPARATOR_W;
        for &command in group {
            let item = item_of(command);
            let labeled = !item.label.is_empty()
                && match level {
                    0 => true,
                    1 => item.kept,
                    // The rest have icons.
                    2 => item.icon.is_none(),
                    _ => false,
                };
            let w = match (command, labeled) {
                (Command::ReferencePanel, _) => ARROW_W,
                (Command::Mapper, true) => 6 + text_width(item.label) + 2 + ICON,
                (Command::Mapper, false) => ICON + 4,
                (_, true) => ICON_LEFT + ICON + 4 + text_width(item.label) + 6,
                (_, false) => ICON_LEFT * 2 + ICON,
            };
            l.buttons.push(Button { command, x, w, labeled });
            x += w;
        }
    }
    l.width = x + SEPARATOR_PAD;
    l
}

/// The layout of the window beside Undo.
fn redo_layout() -> Layout {
    let width = ICON_LEFT * 2 + ICON;
    Layout { buttons: vec![Button { command: Command::Redo, x: 0, w: width, labeled: false }], separators: Vec::new(), width }
}

fn enabled(command: Command, s: &Status) -> bool {
    command != Command::Redo || s.can_redo
}

fn checked(command: Command, s: &Status) -> bool {
    match command {
        Command::Below => s.shown.0,
        Command::Above => s.shown.1,
        Command::Blocked => s.blocked,
        Command::Reference => s.references_shown,
        Command::Tool(tool) => s.tool == tool,
        Command::Snap => s.snap,
        _ => false,
    }
}

fn render(l: &Layout, height: i32, s: &Status, hover: Option<Command>, pressed: Option<Command>) -> Canvas {
    let mut c = Canvas::new(l.width, height);
    for y in 0..height {
        let color = BACKGROUND[(y as usize).min(BACKGROUND.len() - 1)];
        c.fill(0, y, l.width, 1, color);
    }
    for &x in &l.separators {
        for y in SEPARATOR_ROWS {
            c.put(x, y, SEPARATOR[0]);
            c.put(x + 1, y, SEPARATOR[1]);
        }
    }
    for b in &l.buttons {
        let on = enabled(b.command, s);
        let over = on && hover == Some(b.command) && (pressed.is_none() || pressed == Some(b.command));
        if on && (checked(b.command, s) || (over && pressed.is_some())) {
            frame(&mut c, b.x, b.w, 0.0);
        } else if over {
            frame(&mut c, b.x, b.w, HOVER_WHITE);
        }
        let item = item_of(b.command);
        let text_x = match item.icon {
            Some(icon) => {
                ui::icon(&mut c, icon, b.x + ICON_LEFT, ICON_TOP, on);
                b.x + ICON_LEFT + ICON + 4
            }
            None => b.x + 6,
        };
        if b.labeled {
            c.text(text_x, BUTTON_H / 2, item.label, Font::Normal, if on { ui::TEXT } else { ui::TEXT_OFF });
        }
        if item.icon.is_none() {
            ui::icon(&mut c, Icon::More, b.x + b.w - ICON, ICON_TOP, true);
        }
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

/// The window after the last button, and the one with Redo.
static WINDOW: AtomicUsize = AtomicUsize::new(0);
static REDO: AtomicUsize = AtomicUsize::new(0);
static TIPS: AtomicUsize = AtomicUsize::new(0);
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
    if register(CLASS_NAME, window_proc) {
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
    let window = WINDOW.load(Relaxed) as HWND;
    if !window.is_null() && IsWindow(window) != 0 {
        return;
    }
    let Some(toolbar) = native::toolbar() else { return };
    let mut client = RECT::default();
    GetClientRect(toolbar, &mut client);
    let class = wide(CLASS_NAME);
    let create = |width: i32| {
        CreateWindowExW(
            WS_EX_NOPARENTNOTIFY,
            class.as_ptr(),
            core::ptr::null(),
            WS_CHILD | WS_VISIBLE,
            0,
            0,
            width,
            client.bottom,
            toolbar,
            core::ptr::null_mut(),
            crate::self_module(),
            core::ptr::null(),
        )
    };
    let redo = redo_layout();
    let windows = [create(redo.width), create(0)];
    if windows.contains(&core::ptr::null_mut()) {
        GAVE_UP.store(true, Relaxed);
        crate::log!("could not add the buttons to toolbar {:x}", toolbar as usize);
        return;
    }
    REDO.store(windows[0] as usize, Relaxed);
    WINDOW.store(windows[1] as usize, Relaxed);
    TIPS.store(0, Relaxed);
    let button = RECT { left: 0, top: 0, right: redo.width, bottom: BUTTON_H };
    add_tips(windows[0], &[(button, item_of(Command::Redo).tip)]);
    TOOLBAR.store(toolbar as usize, Relaxed);
    TOOLBAR_PROC.store(SetWindowLongW(toolbar, GWL_WNDPROC, toolbar_proc as *const () as usize as i32) as u32 as usize, Relaxed);
    crate::log!("buttons {:x} and {:x} on toolbar {:x}", windows[0] as usize, windows[1] as usize, toolbar as usize);
    arrange();
    update();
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

/// Puts Redo right after the editor's Undo, and the other buttons after its
/// last one.
unsafe fn arrange() {
    let Some((undo_end, end)) = native::make_room(redo_layout().width) else { return };
    let toolbar = TOOLBAR.load(Relaxed) as HWND;
    for (window, left) in [(&REDO, undo_end), (&WINDOW, end)] {
        let window = window.load(Relaxed) as HWND;
        if left_of(window, toolbar) != left {
            SetWindowPos(window, core::ptr::null_mut(), left, 0, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        }
    }
}

/// Where `window` starts in `toolbar`.
unsafe fn left_of(window: HWND, toolbar: HWND) -> i32 {
    let mut origin = POINT::default();
    ClientToScreen(toolbar, &mut origin);
    let mut rect = RECT::default();
    GetWindowRect(window, &mut rect);
    rect.left - origin.x
}

unsafe fn current_layout(hwnd: HWND, s: &Status) -> Layout {
    if hwnd as usize == REDO.load(Relaxed) {
        return redo_layout();
    }
    let toolbar = GetParent(hwnd);
    let mut client = RECT::default();
    GetClientRect(toolbar, &mut client);
    let c = Canvas::new(1, 1);
    layout(s, client.right - left_of(hwnd, toolbar), |t| c.text_width(t, Font::Normal))
}

/// Shows the buttons and the status bar as things are now, if that changed.
pub fn update() {
    let hwnd = WINDOW.load(Relaxed) as HWND;
    if hwnd.is_null() {
        return;
    }
    let status = mapper::status();
    unsafe {
        native::write_status(GetAncestor(hwnd, GA_ROOT), &crate::hints::text(&status));
        let l = current_layout(hwnd, &status);
        let mut client = RECT::default();
        GetClientRect(hwnd, &mut client);
        if client.right != l.width {
            SetWindowPos(hwnd, core::ptr::null_mut(), 0, 0, l.width, client.bottom, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
        }
        if LAST.with(|last| last.borrow_mut().replace(status.clone())) != Some(status) {
            place_tips(hwnd, &l);
            InvalidateRect(hwnd, core::ptr::null(), 0);
            InvalidateRect(REDO.load(Relaxed) as HWND, core::ptr::null(), 0);
        }
    }
}

/// Puts the tooltips over the buttons. Those that do not show have none.
unsafe fn place_tips(hwnd: HWND, l: &Layout) {
    let area = |command: Command| l.buttons.iter().find(|b| b.command == command).map_or(RECT::default(), |b| RECT { left: b.x, top: 0, right: b.x + b.w, bottom: BUTTON_H });
    let areas: Vec<(RECT, &str)> = ITEMS.iter().map(|i| (area(i.command), i.tip)).collect();
    let tips = TIPS.load(Relaxed) as HWND;
    if tips.is_null() {
        TIPS.store(add_tips(hwnd, &areas) as usize, Relaxed);
    } else {
        move_tips(tips, hwnd, &areas);
    }
}

/// The button at the mouse position in `lparam`.
unsafe fn button_at(hwnd: HWND, lparam: isize) -> Option<Button> {
    let (x, y) = (lparam as i16 as i32, (lparam >> 16) as i16 as i32);
    let l = current_layout(hwnd, &mapper::status());
    l.buttons.into_iter().find(|b| (b.x..b.x + b.w).contains(&x) && (0..BUTTON_H).contains(&y))
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wparam: usize, lparam: isize) -> isize {
    match catch_unwind(AssertUnwindSafe(|| handle(hwnd, msg, lparam))) {
        Ok(Some(result)) => result,
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe fn handle(hwnd: HWND, msg: u32, lparam: isize) -> Option<isize> {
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
            let status = mapper::status();
            render(&current_layout(hwnd, &status), client.bottom, &status, HOVER.get(), PRESSED.get()).show(dc);
            EndPaint(hwnd, &ps);
        }
        WM_ERASEBKGND => return Some(1),
        WM_MOUSEMOVE => {
            if !TRACKING.replace(true) {
                let mut track = TRACKMOUSEEVENT { size: core::mem::size_of::<TRACKMOUSEEVENT>() as u32, flags: TME_LEAVE, hwnd, hover_time: 0 };
                TrackMouseEvent(&mut track);
            }
            set(&HOVER, button_at(hwnd, lparam).map(|b| b.command));
        }
        WM_MOUSELEAVE => {
            TRACKING.set(false);
            set(&HOVER, None);
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => match button_at(hwnd, lparam) {
            // Like any menu, these open on the press.
            Some(Button { command: Command::Mapper, x, .. }) => {
                set(&HOVER, None);
                mapper::menu(hwnd, corner(hwnd, x));
                mapper::focus_view();
                update();
            }
            Some(Button { command: Command::ReferencePanel, .. }) => {
                // The same press closes the panel when it is open.
                if !crate::reference_panel::just_closed() {
                    open_reference_panel();
                }
            }
            Some(b) => {
                SetCapture(hwnd);
                set(&HOVER, Some(b.command));
                set(&PRESSED, Some(b.command));
            }
            None => {}
        },
        WM_LBUTTONUP => {
            if let Some(command) = PRESSED.replace(None) {
                ReleaseCapture();
                InvalidateRect(hwnd, core::ptr::null(), 0);
                if button_at(hwnd, lparam).is_some_and(|b| b.command == command) && enabled(command, &mapper::status()) {
                    run(command);
                }
            }
        }
        WM_CAPTURECHANGED => set(&PRESSED, None),
        _ => return None,
    }
    Some(0)
}

/// Where what opens under the button at `x` goes on the screen.
unsafe fn corner(hwnd: HWND, x: i32) -> POINT {
    let mut corner = POINT { x, y: BUTTON_H };
    ClientToScreen(hwnd, &mut corner);
    corner
}

/// Opens the panel for the reference images under their button.
pub unsafe fn open_reference_panel() {
    let hwnd = WINDOW.load(Relaxed) as HWND;
    let l = current_layout(hwnd, &mapper::status());
    if let Some(b) = l.buttons.iter().find(|b| b.command == Command::Reference) {
        crate::reference_panel::open(GetAncestor(hwnd, GA_ROOT), corner(hwnd, b.x));
    }
}

/// Shows or hides the reference images. Without one there is nothing to show
/// yet, and their panel opens.
pub unsafe fn press_reference() {
    run(Command::Reference);
}

unsafe fn run(command: Command) {
    match command {
        Command::Below => overlay::show(!overlay::shown().0, overlay::shown().1),
        Command::Above => overlay::show(overlay::shown().0, !overlay::shown().1),
        Command::Use => mapper::use_in_map(true),
        Command::Blocked => overlay::toggle_blocked(),
        Command::Reference if mapper::status().references > 0 => mapper::toggle_references(),
        // The panel has the keyboard until it closes.
        Command::Reference | Command::ReferencePanel => return open_reference_panel(),
        // A click on the tool in use goes back to the editor's.
        Command::Tool(tool) => mapper::set_tool(if mapper::tool() == tool { Tool::Paint } else { tool }),
        Command::Snap => mapper::toggle_snap(),
        Command::Redo => mapper::undo(false),
        Command::Group => mapper::group(true),
        Command::Ungroup => mapper::group(false),
        Command::Done => mapper::stop_moving_references(),
        Command::Mapper => {}
    }
    // The keys go on working on the map.
    mapper::focus_view();
    update();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text_width(text: &str) -> i32 {
        text.len() as i32 * 6
    }

    fn commands(l: &Layout) -> Vec<Command> {
        l.buttons.iter().map(|b| b.command).collect()
    }

    fn selecting() -> Status {
        Status { open: true, tagged: true, tool: Tool::Select, selected: 2, ..Default::default() }
    }

    #[test]
    fn a_map_without_the_mapper_has_three_buttons() {
        let l = layout(&Status { open: true, ..Default::default() }, 1000, text_width);
        assert_eq!(commands(&l), [Command::Below, Command::Above, Command::Use]);
        assert!(layout(&Status::default(), 1000, text_width).buttons.is_empty());
    }

    #[test]
    fn what_all_tools_share_stays_where_it_is() {
        let of = |tool| layout(&Status { tool, ..selecting() }, 1000, text_width);
        let paint = of(Tool::Paint);
        for tool in [Tool::Place, Tool::Select, Tool::Lasso, Tool::Reference] {
            assert!(paint.buttons.iter().zip(&of(tool).buttons).all(|(a, b)| (a.command, a.x) == (b.command, b.x)));
        }
        assert_eq!(commands(&of(Tool::Reference)).last(), Some(&Command::Done));
        // One button groups or ungroups, whichever the selection allows.
        assert_eq!(commands(&of(Tool::Select)).last(), Some(&Command::Group));
        let group = Status { groups: 1, whole_group: true, ..selecting() };
        assert_eq!(commands(&layout(&group, 1000, text_width)).last(), Some(&Command::Ungroup));
        assert_eq!(commands(&layout(&Status { selected: 1, ..selecting() }, 1000, text_width)).last(), Some(&Command::Snap));
    }

    #[test]
    fn a_narrow_toolbar_loses_labels_and_then_the_least_needed_buttons() {
        let labels = |width| layout(&selecting(), width, text_width).buttons.iter().filter(|b| b.labeled).count();
        assert_eq!((labels(1000), labels(480), labels(400), labels(320)), (6, 4, 1, 0));
        let tools = [Tool::Place, Tool::Select, Tool::Lasso].map(Command::Tool);
        for width in [130, 187, 230] {
            let narrow = commands(&layout(&selecting(), width, text_width));
            assert!(tools.iter().all(|tool| narrow.contains(tool)) && !narrow.contains(&Command::Group), "{width}");
        }
        for width in [60, 150, 187, 230, 340, 420, 1000] {
            let l = layout(&selecting(), width, text_width);
            assert!(l.width <= width && l.buttons.windows(2).all(|w| w[0].x + w[0].w <= w[1].x), "{width}");
            assert!(commands(&l).contains(&Command::Mapper), "{width}");
        }
    }

    /// cargo test preview_toolbar -- --ignored
    #[test]
    #[ignore]
    fn preview_toolbar() {
        let paint = Status { open: true, tagged: true, shown: (true, true), ..Default::default() };
        let place = Status { tool: Tool::Place, references: 1, references_shown: true, ..paint.clone() };
        let group = Status { tool: Tool::Select, selected: 3, groups: 1, whole_group: true, can_redo: true, ..paint.clone() };
        let rows = [
            (Status { tagged: false, ..paint.clone() }, 1000, Some(Command::Use)),
            (paint.clone(), 1000, None),
            (place.clone(), 1000, Some(Command::ReferencePanel)),
            (group.clone(), 1000, None),
            (Status { tool: Tool::Lasso, selected: 2, blocked: true, snap: true, ..paint.clone() }, 1000, Some(Command::Group)),
            (Status { tool: Tool::Reference, ..place }, 1000, None),
            (group.clone(), 420, None),
            (group.clone(), 340, None),
            (group, 230, None),
        ];
        let measure = Canvas::new(1, 1);
        for (i, (status, width, hover)) in rows.into_iter().enumerate() {
            render(&layout(&status, width, |t| measure.text_width(t, Font::Normal)), 27, &status, hover, None).save(&format!("target/toolbar{i}.png"));
        }
    }
}
