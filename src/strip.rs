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
    Help,
    More,
    Tileset,
    ShowReferences,
    AddReference,
    MatchReference,
    StretchReference,
    /// The slider for a reference image's opacity.
    Opacity,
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
/// end.
const GROUPS: [&[Item]; 6] = [
    &[
        item(Command::Tool(Tool::Paint), Icon::Paint, "Paint map", 2, "Paint map (M)\nThe editor's own tools: tiles on the grid, events and regions."),
        item(Command::Tool(Tool::Place), Icon::Place, "Place", 2, "Place (P)\nPuts the tiles selected in the palette anywhere on the map, as one object."),
        item(Command::Tool(Tool::Select), Icon::Select, "Select", 2, "Select (S)\nClick an object to select it and drag to move it.\nDrag from empty ground to select with a rectangle."),
        item(Command::Tool(Tool::Lasso), Icon::Lasso, "Lasso", 2, "Lasso (L)\nDraw a line around the objects to select."),
        item(Command::Tool(Tool::Reference), Icon::Picture, "Reference", 2, "Reference (R)\nLays an image over the map to trace.\nOnly the editor shows it, never the game."),
    ],
    &[item(Command::Snap, Icon::Grid, "Snap", 1, "Snap to grid (G)\nObjects you place or move line up with the map's grid.\nHold Shift to do the opposite.")],
    &[
        item(Command::Undo, Icon::Undo, "Undo", -1, "Undo (Ctrl+Z)\nTakes back the last change to the objects."),
        item(Command::Redo, Icon::Redo, "Redo", -1, "Redo (Ctrl+Y)"),
    ],
    &[
        item(Command::Group, Icon::Group, "Group", 0, "Group (Ctrl+G)\nJoins the selected objects, so that they are selected and moved together."),
        item(Command::Ungroup, Icon::Ungroup, "Ungroup", 0, "Ungroup (Ctrl+Shift+G)\nMakes the selected group separate objects again."),
        item(Command::Delete, Icon::Delete, "Delete", 0, "Delete (Del)\nRemoves the selected objects."),
    ],
    &[
        item(Command::Below, Icon::Below, "Below", 1, "Show layers below the player (F2)"),
        item(Command::Above, Icon::Above, "Above", 1, "Show layers above the player (F3)\nTiles with the star in the tileset go there."),
        item(Command::Blocked, Icon::Blocked, "Blocked", 1, "Show blocked cells (B)\nThe cells the objects block in game, by the X in the tileset."),
        item(Command::ShowReferences, Icon::Picture, "Reference", 1, "Show the reference image (V)"),
    ],
    &[
        item(Command::Help, Icon::Help, "Help", 1, "How to use the parallax mapper"),
        item(Command::More, Icon::More, "", -1, "More"),
    ],
];
/// The group with the tools, and the one about what shows.
const TOOLS: usize = 0;
const SHOW: usize = 4;
const SHOW_LABEL: &str = "Show";
/// The list that chooses the tileset, after the group SHOW: its label, its
/// tooltip, its widest text at each level, and its place among the buttons
/// for HOVER and PRESSED.
const TILESET_LABEL: &str = "Tiles from";
const TILESET_TIP: &str = "Tileset for new objects\nThe palette shows its tiles until you go back to Paint map.\nThe map keeps its own tileset.";
const TILESET_TEXT: [i32; 4] = [200, 170, 110, 60];
const TILESET: i32 = 1000;
/// What takes the tileset list's place with the Reference tool: these
/// buttons, then the opacity of the image. EXTRA is the first button's place
/// for HOVER and PRESSED.
const REFERENCE_ITEMS: [Item; 3] = [
    item(Command::AddReference, Icon::AddPicture, "Add image...", 2, "Add a reference image\nPNG, JPEG, BMP, GIF or TIFF. The project keeps a copy, which does not go into the game."),
    item(Command::MatchReference, Icon::Actual, "1:1", 1, "Original size, from the map's top left corner\nThe size and place of a new image."),
    item(Command::StretchReference, Icon::Stretch, "Stretch to map", 1, "Make the image exactly as large as the map\nThe shape changes if it doesn't match the map's."),
];
const EXTRA: i32 = 2000;
const OPACITY: i32 = 3000;
const OPACITY_LABEL: &str = "Opacity";
const OPACITY_TIP: &str = "Opacity of the reference image";
const SLIDER_W: [i32; 4] = [120, 110, 90, 60];

struct Button {
    item: &'static Item,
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
    /// REFERENCE_ITEMS, where OPACITY_LABEL goes, and the slider's left and
    /// width.
    extras: Vec<Button>,
    opacity_label: Option<i32>,
    slider: Option<(i32, i32)>,
}

/// What follows the group SHOW.
#[derive(Clone, PartialEq)]
enum After {
    Nothing,
    /// The tileset list, with this text.
    Tileset(String),
    Reference,
}

/// `text`, cut to fit in `width` pixels.
fn fit(text: &str, width: i32, text_width: impl Fn(&str) -> i32) -> String {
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

/// Places the buttons in `width` pixels, with `after` after the group SHOW.
/// When they do not fit, labels go away in steps, from level
/// 0 to 3.
fn layout(width: i32, after: &After, text_width: impl Fn(&str) -> i32) -> Layout {
    let empty = || Layout { buttons: Vec::new(), lines: Vec::new(), show_label: None, tileset_label: None, tileset: None, extras: Vec::new(), opacity_label: None, slider: None };
    let mut result = empty();
    for level in 0..=3 {
        let button_width = |item: &Item| match item.level >= level {
            true => ICON_PAD + ICON + 4 + text_width(item.label) + 7,
            false => ICON_PAD * 2 + ICON,
        };
        let mut l = empty();
        let mut x = MARGIN;
        for (g, group) in GROUPS.iter().enumerate() {
            let total: i32 = group.iter().map(button_width).sum();
            if g == GROUPS.len() - 1 {
                // At the right end, if that is not over the other buttons.
                x = x.max(width - MARGIN - total);
            } else if g > 0 {
                l.lines.push(x + GAP);
                x += 2 * GAP + 2;
            }
            if g == SHOW && level <= 1 {
                l.show_label = Some(x + 2);
                x += text_width(SHOW_LABEL) + 7;
            }
            for item in group.iter() {
                let w = button_width(item);
                l.buttons.push(Button { item, x, w, labeled: item.level >= level });
                x += w;
            }
            if let (SHOW, After::Reference) = (g, after) {
                l.lines.push(x + GAP);
                x += 2 * GAP + 2;
                for item in &REFERENCE_ITEMS {
                    let w = button_width(item);
                    l.extras.push(Button { item, x, w, labeled: item.level >= level });
                    x += w;
                }
                x += 6;
                if level <= 1 {
                    l.opacity_label = Some(x);
                    x += text_width(OPACITY_LABEL) + 8;
                }
                l.slider = Some((x, SLIDER_W[level as usize]));
                x += SLIDER_W[level as usize] + 8 + text_width("100%");
            }
            if let (SHOW, After::Tileset(name)) = (g, after) {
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
            x += if g == GROUPS.len() - 2 { GAP } else { 0 };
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
        Command::Delete => s.selected > 0 || (s.tool == Tool::Reference && s.reference_opacity.is_some()),
        Command::ShowReferences => s.references > 0,
        Command::MatchReference | Command::StretchReference | Command::Opacity => s.reference_opacity.is_some(),
        Command::Snap => s.tool != Tool::Paint,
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
        Command::ShowReferences => s.references_shown,
        _ => false,
    }
}

fn after(s: &Status) -> After {
    match s.tool {
        Tool::Paint => After::Nothing,
        Tool::Reference => After::Reference,
        _ if s.tileset.is_empty() => After::Nothing,
        _ => After::Tileset(s.tileset.clone()),
    }
}

fn objects(n: usize) -> String {
    if n == 1 { "1 object".into() } else { format!("{n} objects") }
}

/// What is going on, and what the user can do now. Text in brackets is keys.
fn hint(s: &Status) -> (String, Vec<&'static str>) {
    if s.tool == Tool::Reference {
        let hints = match (s.references, s.reference_opacity) {
            (0, _) => vec!["Add image puts a picture over the map to trace", "Only the editor shows it, never the game"],
            (_, None) => vec!["Click an image to move or resize it"],
            _ => vec!["Drag to move, or a corner to resize", if s.snap { "[Shift] off the grid" } else { "[Shift] on the grid" }, "[Del] remove", "[V] show or hide it with any tool"],
        };
        return ("Reference image".into(), hints);
    }
    if let Some((x, y)) = s.moving {
        return (format!("Moving {} to {x}, {y}", objects(s.selected)), vec![if s.snap { "[Shift] off the grid" } else { "[Shift] on the grid" }]);
    }
    if s.selecting {
        return (format!("{} selected", objects(s.selected)), vec!["Release the button to finish"]);
    }
    if s.tool == Tool::Paint {
        return ("Painting the map".into(), vec!["The editor's own tools work as always", "Choose Place to put tiles anywhere, off the grid"]);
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
    let l = layout(width, &after(s), |t| c.text_width(t, Font::Normal));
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
    if let Some(x) = l.opacity_label {
        c.text(x, BUTTON_TOP + BUTTON_H / 2, OPACITY_LABEL, Font::Normal, ui::TEXT_SOFT);
    }
    if let Some((x, w)) = l.slider {
        let percent = s.reference_opacity.unwrap_or(50);
        let (low, high) = (*crate::references::OPACITY.start() as f32, *crate::references::OPACITY.end() as f32);
        let on = s.reference_opacity.is_some();
        c.slider(x, BUTTON_TOP + BUTTON_H / 2, w, (percent as f32 - low) / (high - low), on);
        if on {
            c.text(x + w + 7, BUTTON_TOP + BUTTON_H / 2, &format!("{percent}%"), Font::Normal, ui::TEXT);
        }
    }
    for b in l.buttons.iter().chain(&l.extras) {
        let command = b.item.command;
        let on = enabled(command, s);
        let down = pressed == Some(command) && hover == Some(command);
        let look = if !on {
            None
        } else if down {
            Some((0xf9a94a, 0xfdc57f, 0xb06f27))
        } else if checked(command, s) {
            Some(if hover == Some(command) { (0xffdca6, 0xfcbf6a, 0xc58b46) } else { (0xfed498, 0xfdb354, 0xc58b46) })
        } else if hover == Some(command) && pressed.is_none() {
            Some((0xfff4dc, 0xffe3ab, 0xdcb679))
        } else {
            None
        };
        if let Some((top, bottom, edge)) = look {
            let (x, w) = (b.x as f32, b.w as f32);
            c.round_rect(x, BUTTON_TOP as f32, w, BUTTON_H as f32, 3.0, top, bottom);
            c.round_frame(x, BUTTON_TOP as f32, w, BUTTON_H as f32, 3.0, edge);
        }
        ui::icon(&mut c, b.item.icon, b.x + ICON_PAD, BUTTON_TOP + (BUTTON_H - ICON) / 2, on);
        if b.labeled {
            c.text(b.x + ICON_PAD + ICON + 4, BUTTON_TOP + BUTTON_H / 2, b.item.label, Font::Normal, if on { ui::TEXT } else { ui::TEXT_OFF });
        }
    }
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
/// The buttons under the mouse and held down, as places in the layout, or
/// -1.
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
    if before.as_ref().map(after) != Some(after(&status)) {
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
    layout(inner_width(hwnd), &after(&mapper::status()), |t| c.text_width(t, Font::Normal))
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
    let l = current_layout(hwnd);
    if l.tileset.as_ref().is_some_and(|(left, w, _)| (*left..left + w).contains(&x)) {
        return TILESET;
    }
    if l.slider.is_some_and(|(left, w)| (left..left + w).contains(&x)) {
        return OPACITY;
    }
    if let Some(i) = l.extras.iter().position(|b| (b.x..b.x + b.w).contains(&x)) {
        return EXTRA + i as i32;
    }
    l.buttons.iter().position(|b| (b.x..b.x + b.w).contains(&x)).map_or(-1, |i| i as i32)
}

/// The opacity in percent that the slider has with the mouse where `lparam`
/// says.
fn opacity_at(hwnd: HWND, lparam: isize) -> Option<u8> {
    let (left, w) = current_layout(hwnd).slider?;
    let part = ((lparam as i16 as i32 - FRAME - left - 6) as f32 / (w - 12) as f32).clamp(0.0, 1.0);
    let (low, high) = (*crate::references::OPACITY.start() as f32, *crate::references::OPACITY.end() as f32);
    // In steps of 5, which are easy to find again.
    Some(((low + (high - low) * part) / 5.0).round() as u8 * 5)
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
            let command = |state: &AtomicI32| match state.load(Relaxed) {
                TILESET => Some(Command::Tileset),
                OPACITY => Some(Command::Opacity),
                i if i >= EXTRA => l.extras.get((i - EXTRA) as usize).map(|b| b.item.command),
                i => l.buttons.get(i as usize).map(|b| b.item.command),
            };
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
            if PRESSED.load(Relaxed) == OPACITY {
                if let Some(percent) = opacity_at(hwnd, lparam) {
                    mapper::set_reference_opacity(percent, false);
                    update(false);
                }
            }
        }
        WM_MOUSELEAVE => {
            TRACKING.store(false, Relaxed);
            set(&HOVER, -1);
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            let button = button_at(hwnd, lparam);
            if button == TILESET {
                // Like any list, it opens on the press.
                if let Some((x, ..)) = current_layout(hwnd).tileset {
                    run(hwnd, Command::Tileset, x);
                }
            } else if button >= 0 {
                SetCapture(hwnd);
                set(&HOVER, button);
                set(&PRESSED, button);
                if let (OPACITY, Some(percent)) = (button, opacity_at(hwnd, lparam)) {
                    mapper::set_reference_opacity(percent, true);
                    update(false);
                }
            }
        }
        WM_LBUTTONUP => {
            let button = PRESSED.swap(-1, Relaxed);
            if button >= 0 {
                ReleaseCapture();
                InvalidateRect(hwnd, core::ptr::null(), 0);
                if button == OPACITY {
                    mapper::save_references();
                    mapper::focus_view();
                } else if button_at(hwnd, lparam) == button {
                    let l = current_layout(hwnd);
                    let b = if button >= EXTRA { l.extras.get((button - EXTRA) as usize) } else { l.buttons.get(button as usize) };
                    if let Some(b) = b.filter(|b| enabled(b.item.command, &mapper::status())) {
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
        Command::ShowReferences => mapper::toggle_references(),
        Command::AddReference => mapper::add_reference(),
        Command::MatchReference => mapper::match_reference(),
        Command::StretchReference => mapper::stretch_reference(),
        Command::Opacity => {}
        Command::Help => crate::help::show(GetAncestor(hwnd, GA_ROOT)),
        Command::More => {
            let mut corner = POINT { x: x + FRAME, y: BUTTON_TOP + BUTTON_H + FRAME };
            ClientToScreen(hwnd, &mut corner);
            mapper::more_menu(hwnd, corner);
        }
        Command::Tileset => {
            let mut corner = POINT { x: x + FRAME, y: BUTTON_TOP + BUTTON_H + FRAME };
            ClientToScreen(hwnd, &mut corner);
            mapper::tileset_menu(hwnd, corner);
        }
    }
    // The keys go on working on the map.
    mapper::focus_view();
    update(false);
}

/// Puts the tooltips over the buttons.
unsafe fn place_tips(hwnd: HWND) {
    let l = current_layout(hwnd);
    let area = |x: i32, w: i32| RECT { left: x + FRAME, top: BUTTON_TOP + FRAME, right: x + w + FRAME, bottom: BUTTON_TOP + BUTTON_H + FRAME };
    let mut areas: Vec<(RECT, &str)> =
        l.buttons.iter().map(|b| (area(b.x, b.w), b.item.tip)).collect();
    // Always there, so that the tooltips keep their numbers.
    areas.push((l.tileset.map_or(RECT::default(), |(x, w, _)| area(x, w)), TILESET_TIP));
    for (i, item) in REFERENCE_ITEMS.iter().enumerate() {
        areas.push((l.extras.get(i).map_or(RECT::default(), |b| area(b.x, b.w)), item.tip));
    }
    areas.push((l.slider.map_or(RECT::default(), |(x, w)| area(x, w)), OPACITY_TIP));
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
        let labels = |width| layout(width, &After::Nothing, text_width).buttons.iter().filter(|b| b.labeled).map(|b| b.item.label).collect::<Vec<_>>();
        assert_eq!(labels(1600).len(), 14);
        let narrow = labels(820);
        assert!(narrow.contains(&"Place") && !narrow.contains(&"Ungroup"), "{narrow:?}");
        assert!(labels(300).is_empty());
        let list = |name: &str| After::Tileset(name.into());
        let nothing = After::Nothing;
        for (width, after) in [(530, nothing.clone()), (820, nothing.clone()), (1000, nothing.clone()), (1600, nothing), (660, list("010: A long tileset name")), (1600, list("010: Snow")), (750, After::Reference), (1600, After::Reference)] {
            let l = layout(width, &after, text_width);
            assert!(l.buttons.windows(2).all(|w| w[0].x + w[0].w <= w[1].x), "buttons overlap at {width}");
            assert_eq!(l.tileset.is_some(), matches!(after, After::Tileset(_)));
            assert_eq!((l.slider.is_some(), l.extras.len()), if after == After::Reference { (true, 3) } else { (false, 0) });
            if let Some((x, w)) = l.slider {
                let help = l.buttons.iter().find(|b| b.item.command == Command::Help).unwrap().x;
                assert!(l.extras.windows(2).all(|p| p[0].x + p[0].w <= p[1].x) && l.extras[2].x + l.extras[2].w <= x && x + w <= help, "the slider overlaps at {width}");
            }
            if let Some((x, w, _)) = l.tileset {
                let free = l.buttons.iter().all(|b| b.x + b.w <= x || x + w <= b.x);
                assert!(free && x + w <= width, "the list overlaps at {width}");
            }
            let last = l.buttons.last().unwrap();
            assert!(last.x + last.w <= width, "the bar does not fit {width}");
        }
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
        let empty = Status { tool: Tool::Reference, ..Default::default() };
        assert!(all(&empty).contains("Add image"));
        assert!(all(&Status { references: 1, reference_opacity: Some(50), ..empty }).contains("corner to resize"));
    }

    /// cargo test preview_bar -- --ignored
    #[test]
    #[ignore]
    fn preview_bar() {
        let base = Status { shown: (true, true), tileset: "013: Town".into(), ..Default::default() };
        let placing = Status { tool: Tool::Place, brush: Brush::Tiles(3, 5), can_undo: true, ..base.clone() };
        let reference = base.clone();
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
            (1636, Status { tool: Tool::Reference, references: 1, references_shown: true, reference_opacity: Some(50), can_undo: true, ..reference.clone() }, Some(Command::AddReference)),
            (1000, Status { tool: Tool::Reference, ..reference }, None),
        ]
        .into_iter()
        .enumerate()
        {
            framed(&render(width, &status, hover, None)).save(&format!("target/bar{i}.png"));
        }
    }
}
