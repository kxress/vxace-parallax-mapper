// The mapper's bar, over the map view in maps that use the mapper. Its first
// row has the tools and commands, and its second row says what the mouse and
// the keys do at the moment. The map view gives up its top rows for the bar:
// the editor's splitter still sizes the view as if it were alone, and
// `resize` takes the bar's height off that size.

use crate::layer_buttons::add_tips;
use crate::mapper::{self, Brush, Status, Tool};
use crate::overlay;
use crate::sys::*;
use crate::ui::{self, Canvas, Font, Icon};
use std::cell::RefCell;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicUsize, Ordering::Relaxed};

const CLASS_NAME: &str = "VxAceParallaxMapperBar";
const ROW: i32 = 32;
const HINT_ROW: i32 = 23;
pub const HEIGHT: i32 = ROW + HINT_ROW;
const BUTTON_TOP: i32 = 4;
const BUTTON_H: i32 = 24;
const MARGIN: i32 = 6;
/// The frame the editor draws around the map view, from the outside in.
const FRAME_COLORS: [u32; 2] = [0x8698a8, 0xffffff];
const FRAME: i32 = FRAME_COLORS.len() as i32;
/// The space around the line between two groups of buttons.
const GAP: i32 = 5;
const ICON: i32 = 16;
const ICON_PAD: i32 = 5;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Command {
    Tool(Tool),
    Snap,
    Undo,
    Redo,
    Group,
    Ungroup,
    Delete,
    Below,
    Above,
    Blocked,
    /// Shows or hides the reference images.
    Reference,
    /// Opens their panel.
    ReferencePanel,
    /// Stops moving them.
    Done,
    Help,
    More,
    Tileset,
}

struct Item {
    command: Command,
    icon: Icon,
    label: &'static str,
    /// The label shows while the bar's `level` is at most this, or never
    /// when it is negative. See `layout`.
    level: i32,
    tip: &'static str,
}

const fn item(command: Command, icon: Icon, label: &'static str, level: i32, tip: &'static str) -> Item {
    Item { command, icon, label, level, tip }
}

/// The groups of buttons from left to right. The last one goes at the right
/// end. A button's place counts from the first group on, with the buttons
/// that do not show.
const GROUPS: [&[Item]; 7] = [
    &[
        item(Command::Tool(Tool::Paint), Icon::Paint, "Paint map", 2, "Paint map (M)\nThe editor's own tools: tiles on the grid, events and regions."),
        item(Command::Tool(Tool::Place), Icon::Place, "Place", 2, "Place (P)\nPuts the tiles selected in the palette anywhere on the map, as one object."),
        item(Command::Tool(Tool::Select), Icon::Select, "Select", 2, "Select (S)\nClick an object to select it and drag to move it.\nDrag from empty ground to select with a rectangle."),
        item(Command::Tool(Tool::Lasso), Icon::Lasso, "Lasso", 2, "Lasso (L)\nDraw a line around the objects to select."),
    ],
    &[
        item(Command::Below, Icon::Below, "Below", 1, "Layers below the player (F2)"),
        item(Command::Above, Icon::Above, "Above", 1, "Layers above the player (F3)\nTiles with the star in the tileset go there."),
        item(Command::Blocked, Icon::Blocked, "Blocked", 1, "Blocked cells (B)\nThe cells the objects block in game, by the X in the tileset."),
        item(Command::Reference, Icon::Picture, "Reference", 1, "Reference image (R)\nOnly the editor shows it, never the game."),
    ],
    &[item(Command::Snap, Icon::Grid, "Snap", 1, "Snap to grid (G)\nWhat you place or move lines up with the map's grid.\nHold Shift to do the opposite.")],
    &[
        item(Command::Undo, Icon::Undo, "Undo", -1, "Undo (Ctrl+Z)\nTakes back the last change to the objects."),
        item(Command::Redo, Icon::Redo, "Redo", -1, "Redo (Ctrl+Y)"),
    ],
    &[
        item(Command::Group, Icon::Group, "Group", 0, "Group (Ctrl+G)\nJoins the selected objects, so that they are selected and moved together."),
        item(Command::Ungroup, Icon::Ungroup, "Ungroup", 0, "Ungroup (Ctrl+Shift+G)\nMakes the selected group separate objects again."),
        item(Command::Delete, Icon::Delete, "Delete", 0, "Delete (Del)\nRemoves the selected objects."),
    ],
    &[item(Command::Done, Icon::Done, "Done", 2, "Done (Esc)\nBack to the tool from before.")],
    &[
        item(Command::Help, Icon::Help, "Help", 1, "How to use the parallax mapper"),
        item(Command::More, Icon::More, "", -1, "More"),
    ],
];
const TOOLS: usize = 0;
const SHOW: usize = 1;
const SNAP: usize = 2;
const UNDO: usize = 3;
const EDIT: usize = 4;
const DONE: usize = 5;
const END: usize = GROUPS.len() - 1;
const SHOW_LABEL: &str = "Show";
/// The list that chooses the tileset, after the group EDIT: its label, its
/// tooltip, its widest text at each level, and its place among the buttons.
const TILESET_LABEL: &str = "Tiles from";
const TILESET_TIP: &str = "Tileset for new objects\nThe palette shows its tiles until you go back to Paint map.\nThe map keeps its own tileset.";
const TILESET_TEXT: [i32; 4] = [200, 170, 110, 60];
const TILESET: i32 = 1000;
/// The arrow at the right end of the Reference button, which opens the
/// panel: its width, its tooltip and its place among the buttons.
const ARROW_W: i32 = 17;
const ARROW_TIP: &str = "Add an image, or change its opacity, size and position";
const ARROW: i32 = 1001;
const CHECKBOX_PAD: i32 = 6;

/// What the bar has besides the tools and what shows.
#[derive(Clone, PartialEq)]
enum Context {
    /// The editor's own tools have their buttons on its toolbar.
    Paint,
    /// The commands for objects, and the tileset list with this text.
    Objects(String),
    /// The user moves the reference images.
    Reference,
}

impl Context {
    fn has(&self, group: usize) -> bool {
        match group {
            SNAP | UNDO => *self != Context::Paint,
            EDIT => matches!(self, Context::Objects(_)),
            DONE => *self == Context::Reference,
            _ => true,
        }
    }
}

/// True for what is on or off by itself. It has a checkbox, unlike the tools,
/// of which one is always on.
fn is_switch(command: Command) -> bool {
    matches!(command, Command::Below | Command::Above | Command::Blocked | Command::Reference | Command::Snap)
}

struct Button {
    item: &'static Item,
    place: i32,
    x: i32,
    w: i32,
    labeled: bool,
}

struct Layout {
    buttons: Vec<Button>,
    lines: Vec<i32>,
    /// Where SHOW_LABEL and TILESET_LABEL go, when there is space for them.
    show_label: Option<i32>,
    tileset_label: Option<i32>,
    /// The tileset list: its left, its width and its text.
    tileset: Option<(i32, i32, String)>,
    /// The left of the arrow on the Reference button.
    arrow: i32,
}

impl Layout {
    fn button(&self, place: i32) -> Option<&Button> {
        self.buttons.iter().find(|b| b.place == place)
    }

    /// What is at `x`, as its place among the buttons, or -1.
    fn at(&self, x: i32) -> i32 {
        if (self.arrow..self.arrow + ARROW_W).contains(&x) {
            return ARROW;
        }
        if self.tileset.as_ref().is_some_and(|(left, w, _)| (*left..left + w).contains(&x)) {
            return TILESET;
        }
        self.buttons.iter().find(|b| (b.x..b.x + b.w).contains(&x)).map_or(-1, |b| b.place)
    }

    fn command(&self, place: i32) -> Option<Command> {
        match place {
            TILESET => Some(Command::Tileset),
            ARROW => Some(Command::ReferencePanel),
            _ => self.button(place).map(|b| b.item.command),
        }
    }
}

/// `text`, cut to fit in `width` pixels.
pub fn fit(text: &str, width: i32, text_width: impl Fn(&str) -> i32) -> String {
    if text_width(text) <= width {
        return text.to_string();
    }
    let mut cut: String = text.to_string();
    while cut.pop().is_some() {
        let short = format!("{}...", cut.trim_end());
        if text_width(&short) <= width {
            return short;
        }
    }
    String::new()
}

/// Places the buttons that `context` has in `width` pixels. When they do not
/// fit, labels go away in steps, from level 0 to 3.
fn layout(width: i32, context: &Context, text_width: impl Fn(&str) -> i32) -> Layout {
    let empty = || Layout { buttons: Vec::new(), lines: Vec::new(), show_label: None, tileset_label: None, tileset: None, arrow: 0 };
    let mut result = empty();
    for level in 0..=3 {
        let button_width = |item: &Item| {
            let arrow = if item.command == Command::Reference { ARROW_W } else { 0 };
            arrow
                + match item.level >= level {
                    true if is_switch(item.command) => CHECKBOX_PAD + ui::CHECKBOX + 5 + text_width(item.label) + 7,
                    true => ICON_PAD + ICON + 4 + text_width(item.label) + 7,
                    false => ICON_PAD * 2 + ICON,
                }
        };
        let mut l = empty();
        let mut x = MARGIN;
        let mut place = 0;
        for (g, group) in GROUPS.iter().enumerate() {
            let first = place;
            place += group.len() as i32;
            if !context.has(g) {
                continue;
            }
            if g == END {
                // At the right end, if that is not over the other buttons.
                let total: i32 = group.iter().map(button_width).sum();
                x = (x + GAP).max(width - MARGIN - total);
            } else if g > 0 {
                l.lines.push(x + GAP);
                x += 2 * GAP + 2;
            }
            if g == SHOW && level <= 1 {
                l.show_label = Some(x + 2);
                x += text_width(SHOW_LABEL) + 7;
            }
            for (item, place) in group.iter().zip(first..) {
                let w = button_width(item);
                l.buttons.push(Button { item, place, x, w, labeled: item.level >= level });
                x += w;
                if item.command == Command::Reference {
                    l.arrow = x - ARROW_W;
                }
            }
            if let (EDIT, Context::Objects(name)) = (g, context) {
                if name.is_empty() {
                    continue;
                }
                l.lines.push(x + GAP);
                x += 2 * GAP + 2;
                if level <= 1 {
                    l.tileset_label = Some(x + 2);
                    x += text_width(TILESET_LABEL) + 8;
                }
                let text = fit(name, TILESET_TEXT[level as usize], &text_width);
                let w = text_width(&text) + 8 + 20;
                l.tileset = Some((x, w, text));
                x += w;
            }
        }
        let fits = x <= width - MARGIN;
        result = l;
        if fits {
            break;
        }
    }
    result
}

fn enabled(command: Command, s: &Status) -> bool {
    match command {
        Command::Undo => s.can_undo,
        Command::Redo => s.can_redo,
        Command::Group => s.can_group(),
        Command::Ungroup => s.groups > 0,
        Command::Delete => s.selected > 0,
        _ => true,
    }
}

fn checked(command: Command, s: &Status) -> bool {
    match command {
        Command::Tool(tool) => s.tool == tool,
        Command::Snap => s.snap,
        Command::Below => s.shown.0,
        Command::Above => s.shown.1,
        Command::Blocked => s.blocked,
        Command::Reference => s.references_shown,
        _ => false,
    }
}

fn context(s: &Status) -> Context {
    match s.tool {
        Tool::Paint => Context::Paint,
        Tool::Reference => Context::Reference,
        _ => Context::Objects(s.tileset.clone()),
    }
}

fn objects(n: usize) -> String {
    if n == 1 { "1 object".into() } else { format!("{n} objects") }
}

/// What is going on, and what the user can do now. Text in brackets is keys.
fn hint(s: &Status) -> (String, Vec<&'static str>) {
    if s.tool == Tool::Reference {
        let hints = vec!["Drag to move, or a corner to resize", if s.snap { "[Shift] off the grid" } else { "[Shift] on the grid" }, "[Arrows] move 1 pixel", "[Del] remove", "[Esc] done"];
        return ("Moving the reference image".into(), hints);
    }
    if let Some((x, y)) = s.moving {
        return (format!("Moving {} to {x}, {y}", objects(s.selected)), vec![if s.snap { "[Shift] off the grid" } else { "[Shift] on the grid" }]);
    }
    if s.selecting {
        return (format!("{} selected", objects(s.selected)), vec!["Release the button to finish"]);
    }
    if s.tool == Tool::Paint {
        return ("Painting the map".into(), vec!["Choose Place to put tiles anywhere, off the grid"]);
    }
    if s.leaving_out {
        return ("Leaving tiles out".into(), vec!["In the palette, click or drag over the selected tiles you don't want", "Click one again to put it back"]);
    }
    // In Place, the object just placed is selected, which needs no words.
    if s.selected > 1 || s.groups > 0 || (s.selected == 1 && s.tool != Tool::Place) {
        let title = match (s.groups, s.whole_group) {
            (1, true) => format!("Group of {} selected", s.selected),
            (0, _) => format!("{} selected", objects(s.selected)),
            _ => format!("{} selected, some in groups", objects(s.selected)),
        };
        let mut hints = vec!["Drag to move"];
        if s.can_group() {
            hints.push("[Ctrl+G] group them");
        }
        if s.groups > 0 {
            hints.push("[Ctrl+Shift+G] ungroup");
        }
        hints.extend(["[Del] delete", "[Arrows] move 1 pixel", "[Shift+Arrows] 1 tile", "[Esc] deselect"]);
        return (title, hints);
    }
    match s.tool {
        Tool::Select => ("Select".into(), vec!["Click an object, or drag from empty ground for a rectangle", "[Shift+Click] add or remove", "[Ctrl+A] all", "Right-click for more"]),
        Tool::Lasso => ("Lasso".into(), vec!["Draw a line around the objects to select", "[Shift] add to the selection", "Right-click for more"]),
        _ => match s.brush {
            Brush::None => ("Place".into(), vec!["Select tiles in the palette first, in A5 or in tabs B to E"]),
            Brush::Region => ("Place".into(), vec!["The palette shows regions", "[F5] go back to the tiles"]),
            Brush::Autotile => ("Place".into(), vec!["These tiles are autotiles, which only go on the grid", "Select tiles in A5 or in tabs B to E"]),
            Brush::Tiles(w, h) => {
                let mut hints = vec!["Click the map to place them", if s.snap { "[Shift] off the grid" } else { "[Shift] on the grid" }, "[Ctrl+Click] select an object"];
                if w * h > 1 {
                    hints.push("Unwanted tiles? Use the button beside the palette's E tab");
                }
                (if w * h == 1 { "Placing 1 tile".into() } else { format!("Placing {w} by {h} tiles") }, hints)
            }
        },
    }
}

fn render(width: i32, s: &Status, hover: Option<Command>, pressed: Option<Command>) -> Canvas {
    let mut c = Canvas::new(width, HEIGHT);
    c.gradient(0, 0, width, ROW, 0xe9f2ff, 0xc3dbfb);
    c.fill(0, ROW - 1, width, 1, ui::LINE);
    c.fill(0, ROW, width, HINT_ROW - 1, 0xf7faff);
    c.fill(0, HEIGHT - 1, width, 1, ui::LINE);
    let l = layout(width, &context(s), |t| c.text_width(t, Font::Normal));
    for &x in &l.lines {
        c.fill(x, 7, 1, 18, 0x8fb0dc);
        c.fill(x + 1, 7, 1, 18, 0xffffff);
    }
    if let Some(x) = l.show_label {
        c.text(x, BUTTON_TOP + BUTTON_H / 2, SHOW_LABEL, Font::Normal, ui::TEXT_SOFT);
    }
    if let Some(x) = l.tileset_label {
        c.text(x, BUTTON_TOP + BUTTON_H / 2, TILESET_LABEL, Font::Normal, ui::TEXT_SOFT);
    }
    if let Some((x, w, text)) = &l.tileset {
        // Orange, like what is on, when it is not the map's.
        let (top, bottom, edge) = match (s.other_tileset, hover == Some(Command::Tileset)) {
            (true, false) => (0xffe9c8, 0xffd597, 0xc58b46),
            (true, true) => (0xfff1dc, 0xffe0b0, 0xc58b46),
            (false, false) => (0xffffff, 0xf4f8fe, 0x9db9de),
            (false, true) => (0xfff9ec, 0xffeecb, 0xdcb679),
        };
        c.round_rect(*x as f32, BUTTON_TOP as f32 + 1.0, *w as f32, BUTTON_H as f32 - 2.0, 3.0, top, bottom);
        c.round_frame(*x as f32, BUTTON_TOP as f32 + 1.0, *w as f32, BUTTON_H as f32 - 2.0, 3.0, edge);
        c.text(x + 7, BUTTON_TOP + BUTTON_H / 2, text, Font::Normal, ui::TEXT);
        ui::icon(&mut c, Icon::More, x + w - 19, BUTTON_TOP + (BUTTON_H - ICON) / 2, true);
    }
    // The tools are one choice, so they share a frame.
    let tools = &l.buttons[..GROUPS[TOOLS].len()];
    let (first, last) = (&tools[0], &tools[tools.len() - 1]);
    let (x, w) = (first.x as f32 - 1.0, (last.x + last.w - first.x) as f32 + 2.0);
    c.round_rect(x, BUTTON_TOP as f32 - 1.0, w, BUTTON_H as f32 + 2.0, 4.0, 0xffffff, 0xe6effb);
    c.round_frame(x, BUTTON_TOP as f32 - 1.0, w, BUTTON_H as f32 + 2.0, 4.0, 0x9db9de);
    for b in &l.buttons {
        let command = b.item.command;
        let on = enabled(command, s);
        let checkbox = b.labeled && is_switch(command);
        let over = hover == Some(command);
        // The arrow is part of the button's frame.
        let over_arrow = command == Command::Reference && hover == Some(Command::ReferencePanel);
        let look = if !on {
            None
        } else if over && pressed == Some(command) {
            Some((0xf9a94a, 0xfdc57f, 0xb06f27))
        } else if checked(command, s) && !checkbox {
            Some(if over || over_arrow { (0xffdca6, 0xfcbf6a, 0xc58b46) } else { (0xfed498, 0xfdb354, 0xc58b46) })
        } else if (over || over_arrow) && pressed.is_none() {
            Some((0xfff4dc, 0xffe3ab, 0xdcb679))
        } else {
            None
        };
        if let Some((top, bottom, edge)) = look {
            let (x, w) = (b.x as f32, b.w as f32);
            c.round_rect(x, BUTTON_TOP as f32, w, BUTTON_H as f32, 3.0, top, bottom);
            c.round_frame(x, BUTTON_TOP as f32, w, BUTTON_H as f32, 3.0, edge);
            if command == Command::Reference {
                c.fill(l.arrow, BUTTON_TOP + 1, 1, BUTTON_H - 2, edge);
            }
        }
        let text_x = if checkbox {
            c.checkbox(b.x + CHECKBOX_PAD, BUTTON_TOP + (BUTTON_H - ui::CHECKBOX) / 2, checked(command, s));
            b.x + CHECKBOX_PAD + ui::CHECKBOX + 5
        } else {
            ui::icon(&mut c, b.item.icon, b.x + ICON_PAD, BUTTON_TOP + (BUTTON_H - ICON) / 2, on);
            b.x + ICON_PAD + ICON + 4
        };
        if b.labeled {
            c.text(text_x, BUTTON_TOP + BUTTON_H / 2, b.item.label, Font::Normal, if on { ui::TEXT } else { ui::TEXT_OFF });
        }
    }
    ui::icon(&mut c, Icon::More, l.arrow, BUTTON_TOP + (BUTTON_H - ICON) / 2, true);
    let middle = ROW + HINT_ROW / 2 - 1;
    let end = width - MARGIN - 2;
    let (title, hints) = hint(s);
    let mut x = c.text(MARGIN + 4, middle, &title, Font::Bold, ui::TEXT) + 12;
    for hint in hints {
        // Whole hints only; the first ones matter most.
        if x + c.rich_width(hint) > end {
            break;
        }
        c.fill(x - 6, middle - 5, 1, 11, 0xc3d3e8);
        x = c.rich_text(x + 1, middle, hint, ui::TEXT_SOFT) + 14;
    }
    c
}

static WINDOW: AtomicUsize = AtomicUsize::new(0);
static TIPS: AtomicUsize = AtomicUsize::new(0);
/// The bar shows.
static SHOWN: AtomicBool = AtomicBool::new(false);
static TRACKING: AtomicBool = AtomicBool::new(false);
/// The places of the buttons under the mouse and held down, or -1.
static HOVER: AtomicI32 = AtomicI32::new(-1);
static PRESSED: AtomicI32 = AtomicI32::new(-1);

thread_local! {
    /// The status the bar last showed.
    static LAST: RefCell<Option<Status>> = const { RefCell::new(None) };
    /// The map view's rectangle as the editor wants it: left, top, width and
    /// height in its parent.
    static WANTED: RefCell<Option<[i32; 4]>> = const { RefCell::new(None) };
}

/// Registers the bar's window class.
pub unsafe fn install() {
    crate::layer_buttons::register(CLASS_NAME, window_proc);
}

/// Shows the bar over the map view's window `view`, or hides it.
pub unsafe fn show(view: HWND, on: bool) {
    let mut window = WINDOW.load(Relaxed) as HWND;
    let parent = GetParent(view);
    if on && (window.is_null() || IsWindow(window) == 0) {
        let class = wide(CLASS_NAME);
        window = CreateWindowExW(WS_EX_NOPARENTNOTIFY, class.as_ptr(), core::ptr::null(), WS_CHILD, 0, 0, 0, HEIGHT, parent, core::ptr::null_mut(), crate::self_module(), core::ptr::null());
        if window.is_null() {
            crate::log!("could not make the mapper's bar");
            return;
        }
        WINDOW.store(window as usize, Relaxed);
        TIPS.store(0, Relaxed);
        crate::log!("mapper bar {:x}", window as usize);
    }
    if SHOWN.swap(on, Relaxed) == on && !(on && IsWindowVisible(window) == 0) {
        return;
    }
    let rect = WANTED.with(|w| *w.borrow_mut().get_or_insert_with(|| place_in_parent(view, parent)));
    // The view's own handling of this message, `resize`, makes the space.
    SetWindowPos(view, core::ptr::null_mut(), rect[0], rect[1], rect[2], rect[3], SWP_NOZORDER | SWP_NOACTIVATE);
    if !window.is_null() {
        ShowWindow(window, if on { SW_SHOWNA } else { SW_HIDE });
    }
    update(true);
}

unsafe fn place_in_parent(view: HWND, parent: HWND) -> [i32; 4] {
    let mut r = RECT::default();
    GetWindowRect(view, &mut r);
    let mut corner = POINT { x: r.left, y: r.top };
    ScreenToClient(parent, &mut corner);
    [corner.x, corner.y, r.right - r.left, r.bottom - r.top]
}

/// Takes the bar's height off the size and place the map view is about to
/// get, `pos`.
pub unsafe fn resize(view: HWND, pos: &mut WINDOWPOS) {
    if pos.flags & SWP_NOMOVE != 0 && pos.flags & SWP_NOSIZE != 0 {
        return;
    }
    let rect = WANTED.with(|w| {
        let mut w = w.borrow_mut();
        let rect = w.get_or_insert_with(|| place_in_parent(view, GetParent(view)));
        if pos.flags & SWP_NOMOVE == 0 {
            (rect[0], rect[1]) = (pos.x, pos.y);
        }
        if pos.flags & SWP_NOSIZE == 0 {
            (rect[2], rect[3]) = (pos.cx, pos.cy);
        }
        *rect
    });
    if !SHOWN.load(Relaxed) {
        return;
    }
    let window = WINDOW.load(Relaxed) as HWND;
    pos.flags &= !(SWP_NOMOVE | SWP_NOSIZE);
    (pos.x, pos.y, pos.cx, pos.cy) = (rect[0], rect[1] + HEIGHT, rect[2], (rect[3] - HEIGHT).max(0));
    // The editor draws a frame around the view, FRAME pixels wide, which is
    // now lower. The bar covers where it was, and draws it there.
    SetWindowPos(window, core::ptr::null_mut(), rect[0] - FRAME, rect[1] - FRAME, rect[2] + 2 * FRAME, HEIGHT + FRAME, SWP_NOZORDER | SWP_NOACTIVATE);
}

/// Paints the bar again when something it shows changed, or in any case with
/// `force`.
pub fn update(force: bool) {
    let window = WINDOW.load(Relaxed) as HWND;
    if window.is_null() || !SHOWN.load(Relaxed) {
        return;
    }
    let status = mapper::status();
    let before = LAST.with(|last| last.borrow_mut().replace(status.clone()));
    if before.as_ref().map(context) != Some(context(&status)) {
        unsafe { place_tips(window) };
    }
    let changed = before != Some(status);
    if changed || force {
        unsafe { InvalidateRect(window, core::ptr::null(), 0) };
    }
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wparam: usize, lparam: isize) -> isize {
    match catch_unwind(AssertUnwindSafe(|| handle(hwnd, msg, lparam))) {
        Ok(Some(result)) => result,
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// The bar's width without its frame.
fn inner_width(hwnd: HWND) -> i32 {
    let mut client = RECT::default();
    unsafe { GetClientRect(hwnd, &mut client) };
    client.right - 2 * FRAME
}

fn current_layout(hwnd: HWND) -> Layout {
    let c = Canvas::new(1, 1);
    layout(inner_width(hwnd), &context(&mapper::status()), |t| c.text_width(t, Font::Normal))
}

/// `inner` with the top and the sides of the frame around it.
fn framed(inner: &Canvas) -> Canvas {
    let (width, height) = (inner.width + 2 * FRAME, inner.height + FRAME);
    let mut c = Canvas::new(width, height);
    for (i, color) in (0..).zip(FRAME_COLORS) {
        c.fill(i, i, width - 2 * i, height - i, color);
    }
    c.copy(inner, FRAME, FRAME);
    c
}

fn button_at(hwnd: HWND, lparam: isize) -> i32 {
    let (x, y) = (lparam as i16 as i32 - FRAME, (lparam >> 16) as i16 as i32 - FRAME);
    if !(BUTTON_TOP..BUTTON_TOP + BUTTON_H).contains(&y) {
        return -1;
    }
    current_layout(hwnd).at(x)
}

/// Opens the panel for the reference images under their button.
pub unsafe fn open_reference_panel() {
    let hwnd = WINDOW.load(Relaxed) as HWND;
    let l = current_layout(hwnd);
    let Some(b) = l.buttons.iter().find(|b| b.item.command == Command::Reference) else { return };
    crate::reference_panel::open(GetAncestor(hwnd, GA_ROOT), corner(hwnd, b.x));
}

/// Where what opens under the button at `x` goes on the screen.
unsafe fn corner(hwnd: HWND, x: i32) -> POINT {
    let mut corner = POINT { x: x + FRAME, y: BUTTON_TOP + BUTTON_H + FRAME };
    ClientToScreen(hwnd, &mut corner);
    corner
}

unsafe fn handle(hwnd: HWND, msg: u32, lparam: isize) -> Option<isize> {
    let set = |state: &AtomicI32, button: i32| {
        if state.swap(button, Relaxed) != button {
            InvalidateRect(hwnd, core::ptr::null(), 0);
        }
    };
    match msg {
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = core::mem::zeroed();
            let dc = BeginPaint(hwnd, &mut ps);
            let l = current_layout(hwnd);
            let command = |state: &AtomicI32| l.command(state.load(Relaxed));
            framed(&render(inner_width(hwnd), &mapper::status(), command(&HOVER), command(&PRESSED))).show(dc);
            EndPaint(hwnd, &ps);
        }
        WM_ERASEBKGND => return Some(1),
        WM_SIZE => {
            place_tips(hwnd);
            InvalidateRect(hwnd, core::ptr::null(), 0);
        }
        WM_MOUSEMOVE => {
            if !TRACKING.swap(true, Relaxed) {
                let mut track = TRACKMOUSEEVENT { size: core::mem::size_of::<TRACKMOUSEEVENT>() as u32, flags: TME_LEAVE, hwnd, hover_time: 0 };
                TrackMouseEvent(&mut track);
            }
            set(&HOVER, button_at(hwnd, lparam));
        }
        WM_MOUSELEAVE => {
            TRACKING.store(false, Relaxed);
            set(&HOVER, -1);
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            let button = button_at(hwnd, lparam);
            // Like any list, these open on the press.
            if button == TILESET {
                if let Some((x, ..)) = current_layout(hwnd).tileset {
                    run(hwnd, Command::Tileset, x);
                }
            } else if button == ARROW {
                // The same press closes the panel when it is open.
                if !crate::reference_panel::just_closed() {
                    open_reference_panel();
                }
            } else if button >= 0 {
                SetCapture(hwnd);
                set(&HOVER, button);
                set(&PRESSED, button);
            }
        }
        WM_LBUTTONUP => {
            let button = PRESSED.swap(-1, Relaxed);
            if button >= 0 {
                ReleaseCapture();
                InvalidateRect(hwnd, core::ptr::null(), 0);
                if button_at(hwnd, lparam) == button {
                    let l = current_layout(hwnd);
                    if let Some(b) = l.button(button).filter(|b| enabled(b.item.command, &mapper::status())) {
                        run(hwnd, b.item.command, b.x);
                    }
                }
            }
        }
        WM_CAPTURECHANGED => set(&PRESSED, -1),
        _ => return None,
    }
    Some(0)
}

/// Does what a click on the Reference button does.
pub unsafe fn press_reference() {
    run(WINDOW.load(Relaxed) as HWND, Command::Reference, 0);
}

/// Runs `command`. A menu opens under the button at `x`.
unsafe fn run(hwnd: HWND, command: Command, x: i32) {
    match command {
        Command::Tool(tool) => mapper::set_tool(tool),
        Command::Snap => mapper::toggle_snap(),
        Command::Undo => mapper::undo(true),
        Command::Redo => mapper::undo(false),
        Command::Group => mapper::group(true),
        Command::Ungroup => mapper::group(false),
        Command::Delete => mapper::delete(),
        Command::Below => overlay::show(!overlay::shown().0, overlay::shown().1),
        Command::Above => overlay::show(overlay::shown().0, !overlay::shown().1),
        Command::Blocked => overlay::toggle_blocked(),
        // Without an image there is nothing to show yet.
        Command::Reference if mapper::status().references > 0 => mapper::toggle_references(),
        // The panel has the keyboard until it closes.
        Command::Reference | Command::ReferencePanel => return open_reference_panel(),
        Command::Done => mapper::stop_moving_references(),
        Command::Help => crate::help::show(GetAncestor(hwnd, GA_ROOT)),
        Command::More => mapper::more_menu(hwnd, corner(hwnd, x)),
        Command::Tileset => mapper::tileset_menu(hwnd, corner(hwnd, x)),
    }
    // The keys go on working on the map.
    mapper::focus_view();
    update(false);
}

/// Puts the tooltips over the buttons.
unsafe fn place_tips(hwnd: HWND) {
    let l = current_layout(hwnd);
    let area = |x: i32, w: i32| RECT { left: x + FRAME, top: BUTTON_TOP + FRAME, right: x + w + FRAME, bottom: BUTTON_TOP + BUTTON_H + FRAME };
    // All of them, also those that do not show, so that the tooltips keep
    // their numbers.
    let mut areas: Vec<(RECT, &str)> = GROUPS
        .iter()
        .flat_map(|group| group.iter())
        .zip(0..)
        .map(|(item, place)| {
            // The arrow has its own.
            let arrow = if item.command == Command::Reference { ARROW_W } else { 0 };
            (l.button(place).map_or(RECT::default(), |b| area(b.x, b.w - arrow)), item.tip)
        })
        .collect();
    areas.push((area(l.arrow, ARROW_W), ARROW_TIP));
    areas.push((l.tileset.map_or(RECT::default(), |(x, w, _)| area(x, w)), TILESET_TIP));
    let tips = TIPS.load(Relaxed) as HWND;
    if tips.is_null() {
        TIPS.store(add_tips(hwnd, &areas) as usize, Relaxed);
        return;
    }
    for (i, &(rect, _)) in areas.iter().enumerate() {
        let info = TOOLINFOW {
            size: core::mem::size_of::<TOOLINFOW>() as u32,
            flags: TTF_SUBCLASS,
            hwnd,
            id: i,
            rect,
            instance: core::ptr::null_mut(),
            text: core::ptr::null(),
        };
        SendMessageW(tips, TTM_NEWTOOLRECTW, 0, &info as *const TOOLINFOW as isize);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text_width(text: &str) -> i32 {
        text.len() as i32 * 6
    }

    #[test]
    fn labels_go_away_as_the_bar_gets_narrow() {
        let list = |name: &str| Context::Objects(name.into());
        let labels = |width| layout(width, &list(""), text_width).buttons.iter().filter(|b| b.labeled).map(|b| b.item.label).collect::<Vec<_>>();
        assert_eq!(labels(1600).len(), 13);
        let narrow = labels(820);
        assert!(narrow.contains(&"Place") && !narrow.contains(&"Ungroup"), "{narrow:?}");
        assert!(labels(300).is_empty());
        for (width, context) in [(330, Context::Paint), (1600, Context::Paint), (500, list("")), (820, list("")), (1600, list("")), (620, list("010: A long tileset name")), (1600, list("010: Snow")), (450, Context::Reference), (1600, Context::Reference)] {
            let l = layout(width, &context, text_width);
            assert!(l.buttons.windows(2).all(|w| w[0].x + w[0].w <= w[1].x), "buttons overlap at {width}");
            assert_eq!(l.tileset.is_some(), matches!(&context, Context::Objects(name) if !name.is_empty()));
            if let Some((x, w, _)) = l.tileset {
                let free = l.buttons.iter().all(|b| b.x + b.w <= x || x + w <= b.x);
                assert!(free && x + w <= width, "the list overlaps at {width}");
            }
            let last = l.buttons.last().unwrap();
            assert!(last.x + last.w <= width, "the bar does not fit {width}");
        }
    }

    #[test]
    fn the_bar_has_what_the_tool_needs() {
        let bar = |context: Context| layout(1600, &context, text_width);
        let commands = |l: &Layout| l.buttons.iter().map(|b| b.item.command).collect::<Vec<_>>();
        let (paint, objects, reference) = (bar(Context::Paint), bar(Context::Objects("013".into())), bar(Context::Reference));
        assert!(!commands(&paint).contains(&Command::Undo) && !commands(&paint).contains(&Command::Done));
        assert!(commands(&objects).contains(&Command::Group) && !commands(&objects).contains(&Command::Done));
        assert!(commands(&reference).contains(&Command::Done) && !commands(&reference).contains(&Command::Group));
        // What they share stays where it is.
        for l in [&objects, &reference] {
            assert!(paint.buttons[..8].iter().zip(&l.buttons).all(|(a, b)| (a.place, a.x) == (b.place, b.x)));
        }
        // The arrow is not the rest of its button.
        let b = paint.buttons.iter().find(|b| b.item.command == Command::Reference).unwrap();
        assert_eq!((paint.command(paint.at(b.x + 3)), paint.command(paint.at(b.x + b.w - 3))), (Some(Command::Reference), Some(Command::ReferencePanel)));
        assert_eq!(paint.command(paint.at(b.x + b.w + 3)), None);
    }

    #[test]
    fn long_names_are_cut_to_fit() {
        assert_eq!(fit("013: Town", 60, text_width), "013: Town");
        assert_eq!(fit("013: A very long name", 60, text_width), "013: A...");
    }

    #[test]
    fn hints_follow_what_can_be_done() {
        let all = |s: &Status| hint(s).1.join("|");
        let placing = Status { tool: Tool::Place, brush: Brush::Tiles(3, 5), ..Default::default() };
        assert_eq!(hint(&placing).0, "Placing 3 by 5 tiles");
        assert!(all(&placing).contains("[Shift] on the grid"));
        assert!(all(&Status { snap: true, ..placing.clone() }).contains("[Shift] off the grid"));
        assert!(all(&Status { brush: Brush::Autotile, ..placing }).contains("autotiles"));
        let two = Status { tool: Tool::Select, selected: 2, ..Default::default() };
        assert!(all(&two).contains("[Ctrl+G]") && !all(&two).contains("ungroup"));
        let group = Status { groups: 1, whole_group: true, ..two };
        assert_eq!(hint(&group).0, "Group of 2 selected");
        assert!(!all(&group).contains("[Ctrl+G]") && all(&group).contains("ungroup"));
        assert!(all(&Status { tool: Tool::Reference, ..Default::default() }).contains("[Esc] done"));
    }

    /// cargo test preview_bar -- --ignored
    #[test]
    #[ignore]
    fn preview_bar() {
        let base = Status { shown: (true, true), tileset: "013: Town".into(), ..Default::default() };
        let placing = Status { tool: Tool::Place, brush: Brush::Tiles(3, 5), can_undo: true, ..base.clone() };
        let traced = Status { references: 1, references_shown: true, reference_opacity: Some(50), ..base.clone() };
        let group = Status { tool: Tool::Select, selected: 3, groups: 1, whole_group: true, can_undo: true, blocked: true, ..base.clone() };
        let two = Status { groups: 0, whole_group: false, selected: 2, snap: true, tool: Tool::Lasso, ..group.clone() };
        for (i, (width, status, hover)) in [
            (1636, base, None),
            (1636, placing.clone(), Some(Command::Tool(Tool::Select))),
            (1100, group, Some(Command::Ungroup)),
            (860, two, None),
            (1636, Status { tileset: "010: Snowy forest".into(), other_tileset: true, ..placing.clone() }, None),
            (675, placing.clone(), None),
            (530, placing, None),
            (1636, traced.clone(), Some(Command::ReferencePanel)),
            (1636, Status { tool: Tool::Reference, can_undo: true, ..traced }, Some(Command::Done)),
        ]
        .into_iter()
        .enumerate()
        {
            framed(&render(width, &status, hover, None)).save(&format!("target/bar{i}.png"));
        }
    }
}
