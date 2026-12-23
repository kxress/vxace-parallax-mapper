// Menus that look like the editor's own, which it draws itself. A menu runs
// its own message loop until the user chooses something or leaves it. The
// keyboard stays with the window that had it. One of them is not a list: it
// is a square of nine points to choose one from.

use crate::icons::{self, Icon};
use crate::sys::*;
use crate::ui::{mix, register, Canvas, Font};
use std::cell::RefCell;
use std::panic::{catch_unwind, AssertUnwindSafe};

const CLASS_NAME: &str = "VxAceParallaxMapperMenu";

// Sizes and colors copied from the editor's menus. The border is one pixel
// wide, and the entries start at row 3.
const TOP: i32 = 3;
const BOTTOM: i32 = 3;
const ENTRY_H: i32 = 24;
const LINE_H: i32 = 8;
/// The column with the icons, and the line on its right.
const ICONS: i32 = 26;
const ICON_LEFT: i32 = 6;
const ICON_TOP: i32 = 4;
const TEXT_LEFT: i32 = 32;
/// How far from the right the shortcuts end.
const KEY_RIGHT: i32 = 13;
/// How much wider a menu is than its widest text and shortcut.
const EXTRA_W: i32 = 106;
pub const BORDER: u32 = 0x6593cf;
const BACKGROUND: u32 = 0xfafafa;
const ICONS_BACKGROUND: u32 = 0xe9eeee;
const LINE: [u32; 2] = [0xc5c5c5, 0xf5f5f5];
const TEXT: u32 = 0x00156e;
const TEXT_OFF: u32 = 0xa7a7a7;
/// The entry under the mouse, row by row: its frame and its inside, near the
/// frame's sides and farther in.
const HOT_EDGE: [u32; ENTRY_H as usize] = [
    0xdbce99, 0xd9cb96, 0xd7c793, 0xd4c38f, 0xd1be8b, 0xceba87, 0xcab583, 0xcab583, 0xc8b180, 0xc5ae7c, 0xc3aa79, 0xc1a877,
    0xc0a776, 0xc0a776, 0xc0a777, 0xc1a978, 0xc2ab7a, 0xc2ab7a, 0xc3ae7d, 0xc6b182, 0xcab88a, 0xcec098, 0xd3c8a6, 0xd7d0b3,
];
const HOT_SIDE: [u32; ENTRY_H as usize] = [
    0xdbce99, 0xfffffb, 0xfffce4, 0xfffadd, 0xfff9d5, 0xfff6cb, 0xfff4c1, 0xfff4c1, 0xfff2b8, 0xffefae, 0xffeda5, 0xffeb9d,
    0xffd639, 0xffd63a, 0xffd73c, 0xffd740, 0xffd944, 0xffd944, 0xffda49, 0xffdb4e, 0xffdd54, 0xffde59, 0xfff8b5, 0xd7d0b3,
];
const HOT_MIDDLE: [u32; ENTRY_H as usize] = [
    0xdbce99, 0xfffffb, 0xfffdec, 0xfffce7, 0xfffae0, 0xfff8d8, 0xfff6d0, 0xfff6d0, 0xfff3c7, 0xfff0bf, 0xffeeb7, 0xffebb0,
    0xffd66b, 0xffd76e, 0xffd771, 0xffd978, 0xffdc7f, 0xffdc7f, 0xffde86, 0xffe08e, 0xffe396, 0xffe59c, 0xfff8b5, 0xd7d0b3,
];
/// The frame around the icon of an entry with a mark.
const MARK: (i32, i32, i32, i32) = (4, 1, 20, 22);
const MARK_CORNER: u32 = 0xead7c0;
const MARK_EDGE: u32 = 0xf29536;
const MARK_FILL: [u32; 2] = [0xfbc875, 0xffe395];

/// In a menu that is too tall for the screen, the strip with an arrow at each
/// end that has more. The mouse on it scrolls.
const SCROLL_H: i32 = 16;

/// The square of nine points: the space around it, and the side of a cell.
/// Lines one pixel wide are around and between the cells.
const GRID_PAD: i32 = 6;
const CELL: i32 = 26;
const GRID: i32 = 2 * GRID_PAD + 3 * (CELL + 1) + 1;

/// How often a menu checks whether the user went to another program, and
/// scrolls.
const WATCH_TIME: u32 = 100;
/// How far the mouse goes before a release chooses an entry, when the press
/// was what opened the menu.
const DRAG: i32 = 4;

pub struct Entry {
    icon: Option<Icon>,
    text: String,
    key: &'static str,
    on: bool,
    marked: bool,
}

impl Entry {
    pub fn new(icon: Option<Icon>, text: &str, key: &'static str, on: bool, marked: bool) -> Entry {
        Entry { icon, text: text.to_string(), key, on, marked }
    }

    /// A line between entries.
    pub fn line() -> Entry {
        Entry::new(None, "", "", false, false)
    }

    fn height(&self) -> i32 {
        if self.text.is_empty() { LINE_H } else { ENTRY_H }
    }
}

/// What a menu of the menu bar needs to know about it.
pub struct Bar {
    /// The width of the menu's own item.
    pub item: i32,
    /// The items before and after it, on the screen.
    pub before: Vec<RECT>,
    pub after: Vec<RECT>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum End {
    Closed,
    /// The entry the user chose.
    Chosen(usize),
    /// The user went to the item of the menu bar at this point of the screen.
    Other(POINT),
}

struct Menu {
    window: HWND,
    entries: Vec<Entry>,
    /// The window's size, how tall all the entries are, and how many rows of
    /// them are above the window.
    size: (i32, i32),
    full: i32,
    scroll: i32,
    bar: Option<Bar>,
    /// For the square of nine points, the one that is chosen now. The entries
    /// are the points, row by row.
    grid: Option<usize>,
    /// The entry under the mouse, or that the arrow keys are on.
    hot: Option<usize>,
    /// Where the mouse was. Windows also says that it moves when it does not,
    /// and that must not take the menu from the arrow keys.
    mouse: Option<POINT>,
    /// Where the mouse was when the menu opened. None once a release can
    /// choose an entry.
    start: Option<POINT>,
    /// The window that was in front when the menu opened.
    front: HWND,
    end: Option<End>,
}

thread_local! {
    static MENU: RefCell<Option<Menu>> = const { RefCell::new(None) };
}

/// Runs `f` on the open menu, if there is one.
fn with<R>(f: impl FnOnce(&mut Menu) -> R) -> Option<R> {
    MENU.with(|m| m.try_borrow_mut().ok()?.as_mut().map(f))
}

/// True while a menu is open, which has the keyboard then.
pub fn is_open() -> bool {
    with(|_| ()).is_some()
}

pub unsafe fn install() {
    register(CLASS_NAME, CS_DROPSHADOW, window_proc);
}

fn size(entries: &[Entry], text_width: impl Fn(&str) -> i32) -> (i32, i32) {
    let width = entries.iter().map(|e| text_width(&e.text) + text_width(e.key)).max().unwrap_or(0);
    (width + EXTRA_W, TOP + entries.iter().map(Entry::height).sum::<i32>() + BOTTOM)
}

impl Menu {
    /// The ends that have more: -1 is the top, and 1 the bottom.
    fn more(&self, end: i32) -> bool {
        if end < 0 { self.scroll > 0 } else { self.scroll < self.full - self.size.1 }
    }

    /// The end whose arrow is at (`x`, `y`).
    fn arrow_at(&self, x: i32, y: i32) -> Option<i32> {
        let inside = |end: i32| if end < 0 { (0..SCROLL_H).contains(&y) } else { (self.size.1 - SCROLL_H..self.size.1).contains(&y) };
        [-1, 1].into_iter().find(|&end| (0..self.size.0).contains(&x) && self.more(end) && inside(end))
    }

    fn entry_at(&self, x: i32, y: i32) -> Option<usize> {
        if self.grid.is_some() {
            return cell_at(x, y);
        }
        let inside = (0..self.size.1).contains(&y) && self.arrow_at(x, y).is_none();
        inside.then(|| entry_at(&self.entries, self.size.0, x, y + self.scroll)).flatten()
    }

    fn scroll_to(&mut self, scroll: i32) {
        let scroll = scroll.clamp(0, self.full - self.size.1);
        if scroll != self.scroll {
            self.scroll = scroll;
            unsafe { InvalidateRect(self.window, core::ptr::null(), 0) };
        }
    }

    /// Scrolls so that the entry at `place` shows.
    fn show(&mut self, place: usize) {
        let top = self.entries[..place].iter().map(Entry::height).sum::<i32>();
        let bottom = top + ENTRY_H + 2 * SCROLL_H;
        self.scroll_to(self.scroll.min(top - SCROLL_H).max(bottom - self.size.1));
    }
}

/// The entry at (`x`, `y`) that the user can choose, in a menu that shows all
/// of them.
fn entry_at(entries: &[Entry], width: i32, x: i32, y: i32) -> Option<usize> {
    let mut top = TOP;
    let found = entries.iter().position(|e| {
        top += e.height();
        y < top
    })?;
    ((1..width - 1).contains(&x) && y >= TOP && entries[found].on).then_some(found)
}

/// The point of the square of nine whose cell is at (`x`, `y`).
fn cell_at(x: i32, y: i32) -> Option<usize> {
    let place = |v: i32| Some((v - GRID_PAD).div_euclid(CELL + 1)).filter(|cell| (0..3).contains(cell));
    Some((place(y)? * 3 + place(x)?) as usize)
}

/// The next entry that can be chosen after `from`, or before it, with
/// `step` -1.
fn next(entries: &[Entry], from: Option<usize>, step: isize) -> Option<usize> {
    let count = entries.len() as isize;
    let from = from.map_or(if step > 0 { -1 } else { count }, |i| i as isize);
    (1..=count).map(|i| (from + step * i).rem_euclid(count) as usize).find(|&i| entries[i].on)
}

fn render(entries: &[Entry], (width, height): (i32, i32), scroll: i32, more: [bool; 2], item: i32, hot: Option<usize>) -> Canvas {
    let mut c = Canvas::new(width, height);
    c.fill(0, 0, width, height, BORDER);
    c.fill(1, 1, width - 2, height - 2, BACKGROUND);
    // The item in the menu bar opens into the menu.
    c.fill(1, 0, item - 2, 1, ICONS_BACKGROUND);
    c.fill(1, 1, 1, height - 3, ICONS_BACKGROUND);
    c.fill(1, TOP, ICONS - 1, height - TOP - BOTTOM, ICONS_BACKGROUND);
    c.fill(ICONS, TOP, 1, height - TOP - BOTTOM, LINE[0]);
    c.fill(ICONS + 1, TOP, 1, height - TOP - BOTTOM, LINE[1]);
    let mut y = TOP - scroll;
    for (i, e) in entries.iter().enumerate() {
        if y + ENTRY_H < 0 || y > height {
            y += e.height();
            continue;
        }
        if e.text.is_empty() {
            for (row, color) in LINE.into_iter().enumerate() {
                c.fill(TEXT_LEFT + 1, y + 3 + row as i32, width - TEXT_LEFT - 3, 1, color);
            }
            y += LINE_H;
            continue;
        }
        if hot == Some(i) {
            highlight(&mut c, y, width);
        }
        if e.marked {
            mark(&mut c, y);
        }
        // Where the editor has a check mark.
        if let Some(icon) = e.icon.or(e.marked.then_some(Icon::Done)) {
            icons::draw(&mut c, icon, ICON_LEFT, y + ICON_TOP, e.on);
        }
        let color = if e.on { TEXT } else { TEXT_OFF };
        c.text(TEXT_LEFT, y + ENTRY_H / 2, &e.text, Font::Normal, color);
        let key = width - KEY_RIGHT - c.text_width(e.key, Font::Normal);
        c.text(key, y + ENTRY_H / 2, e.key, Font::Normal, color);
        y += ENTRY_H;
    }
    for (more, top) in more.into_iter().zip([0, height - SCROLL_H]) {
        if more {
            c.fill(1, top + 1, width - 2, SCROLL_H - 2, ICONS_BACKGROUND);
            let up = top == 0;
            for row in 0..4 {
                let half = if up { row } else { 3 - row };
                c.fill(width / 2 - half, top + SCROLL_H / 2 - 2 + row, 2 * half + 1, 1, TEXT);
            }
        }
    }
    // Entries that show in part can go over the edge.
    if more != [false; 2] {
        c.fill(0, 0, width, 1, BORDER);
        c.fill(0, height - 1, width, 1, BORDER);
    }
    c
}

fn render_grid(chosen: usize, hot: Option<usize>) -> Canvas {
    let mut c = Canvas::new(GRID, GRID);
    c.fill(0, 0, GRID, GRID, BORDER);
    c.gradient(1, 1, GRID - 2, GRID - 2, 0xffffff, 0xeef5ff);
    c.fill(GRID_PAD, GRID_PAD, GRID - 2 * GRID_PAD, GRID - 2 * GRID_PAD, 0x9db9de);
    for i in 0..9 {
        let (x, y) = (GRID_PAD + 1 + i % 3 * (CELL + 1), GRID_PAD + 1 + i / 3 * (CELL + 1));
        let (is_chosen, is_hot) = (chosen == i as usize, hot == Some(i as usize));
        let (top, bottom) = match (is_chosen, is_hot) {
            (true, _) => (0xffe9c0, 0xffd694),
            (_, true) => (0xfff4dc, 0xffe3ab),
            _ => (0xffffff, 0xf1f6fd),
        };
        c.gradient(x, y, CELL, CELL, top, bottom);
        let middle = (x as f32 + CELL as f32 / 2.0, y as f32 + CELL as f32 / 2.0);
        let (r, color) = if is_chosen { (4.5, 0x27578a) } else { (2.5, 0x9db9de) };
        c.round_rect(middle.0 - r, middle.1 - r, 2.0 * r, 2.0 * r, r, color, color);
        if is_chosen {
            c.round_rect(middle.0 - 3.0, middle.1 - 3.0, 6.0, 6.0, 3.0, 0x6bceee, 0x3faae1);
        }
    }
    c
}

fn highlight(c: &mut Canvas, y: i32, width: i32) {
    let (left, right) = (2, width - 3);
    for row in 0..ENTRY_H as usize {
        let (edge, at) = (HOT_EDGE[row], y + row as i32);
        let corner = (row == 0 || row == ENTRY_H as usize - 1) as i32;
        for x in left + corner..=right - corner {
            let inside = (x - left).min(right - x);
            let color = match inside {
                0 => edge,
                1 => mix(HOT_SIDE[row], 0xffffff, 0.7),
                _ => mix(HOT_SIDE[row], HOT_MIDDLE[row], (inside as f32 / 20.0).min(1.0)),
            };
            c.put(x, at, if corner == 1 { edge } else { color });
        }
    }
}

fn mark(c: &mut Canvas, y: i32) {
    let (x, top, w, h) = MARK;
    let y = y + top;
    c.fill(x, y, w, h, MARK_EDGE);
    c.gradient(x + 1, y + 1, w - 2, h - 2, MARK_FILL[0], MARK_FILL[1]);
    c.fill(x + 1, y + 2, w - 2, h - 3, MARK_FILL[1]);
    for (cx, cy) in [(x, y), (x + w - 1, y), (x, y + h - 1), (x + w - 1, y + h - 1)] {
        c.put(cx, cy, MARK_CORNER);
    }
}

/// Opens a menu with its top left corner at the point `at` of the screen,
/// and waits until it closes. `bar` is for a menu of the menu bar.
pub unsafe fn open(owner: HWND, at: POINT, bar: Option<Bar>, entries: Vec<Entry>) -> End {
    if entries.is_empty() {
        return End::Closed;
    }
    let measure = Canvas::new(1, 1);
    let size = size(&entries, |t| measure.text_width(t, Font::Normal));
    run(owner, at, size, bar, entries, None)
}

/// Opens the square of nine points in the same way, where `chosen` is the one
/// chosen now. Returns the one the user chooses, row by row from 0.
pub unsafe fn pick_point(owner: HWND, at: POINT, chosen: usize) -> Option<usize> {
    let entries = (0..9).map(|_| Entry::new(None, "", "", true, false)).collect();
    match run(owner, at, (GRID, GRID), None, entries, Some(chosen)) {
        End::Chosen(point) => Some(point),
        _ => None,
    }
}

unsafe fn run(owner: HWND, at: POINT, (width, full): (i32, i32), bar: Option<Bar>, entries: Vec<Entry>, grid: Option<usize>) -> End {
    if is_open() {
        return End::Closed;
    }
    let mut monitor = MONITORINFO { size: core::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    GetMonitorInfoW(MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST), &mut monitor);
    let work = monitor.work;
    let height = full.min(work.bottom - work.top);
    let x = at.x.min(work.right - width).max(work.left);
    // Below the point, or above it, or else where it fits.
    let y = match at.y {
        y if y + height <= work.bottom => y,
        y if y - height >= work.top && bar.is_none() => y - height,
        _ => work.bottom - height,
    };
    let mut mouse = POINT::default();
    GetCursorPos(&mut mouse);
    let window = CreateWindowExW(
        WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
        wide(CLASS_NAME).as_ptr(),
        core::ptr::null(),
        WS_POPUP,
        x,
        y,
        width,
        height,
        owner,
        core::ptr::null_mut(),
        crate::self_module(),
        core::ptr::null(),
    );
    if window.is_null() {
        return End::Closed;
    }
    let size = (width, height);
    let menu = Menu { window, entries, size, full, scroll: 0, bar, grid, hot: None, mouse: None, start: Some(mouse), front: GetForegroundWindow(), end: None };
    MENU.with(|m| *m.borrow_mut() = Some(menu));
    ShowWindow(window, SW_SHOWNA);
    SetCapture(window);
    SetTimer(window, 1, WATCH_TIME, core::ptr::null());
    let mut msg: MSG = core::mem::zeroed();
    while with(|m| m.end).flatten().is_none() {
        if GetMessageW(&mut msg, core::ptr::null_mut(), 0, 0) <= 0 {
            // The editor's own loop gets it next.
            PostQuitMessage(msg.wparam as i32);
            break;
        }
        match msg.message {
            WM_KEYDOWN | WM_SYSKEYDOWN => on_key(msg.wparam),
            WM_KEYUP | WM_SYSKEYUP => {}
            WM_MOUSEWHEEL => {
                let notches = (msg.wparam >> 16) as i16 as i32 / 120;
                with(|m| m.scroll_to(m.scroll - notches * 3 * ENTRY_H));
            }
            _ => {
                DispatchMessageW(&msg);
            }
        }
    }
    let end = MENU.with(|m| m.borrow_mut().take()).and_then(|m| m.end).unwrap_or(End::Closed);
    if GetCapture() == window {
        ReleaseCapture();
    }
    DestroyWindow(window);
    end
}

fn set_hot(m: &mut Menu, hot: Option<usize>) {
    if m.hot != hot {
        m.hot = hot;
        unsafe { InvalidateRect(m.window, core::ptr::null(), 0) };
    }
}

fn on_key(key: usize) {
    with(|m| {
        let step = |m: &mut Menu, by: isize| {
            let hot = next(&m.entries, m.hot, by);
            set_hot(m, hot);
            if let Some(place) = hot {
                m.show(place);
            }
        };
        let middle = |r: &RECT| End::Other(POINT { x: (r.left + r.right) / 2, y: (r.top + r.bottom) / 2 });
        if let (Some(chosen), VK_LEFT | VK_UP | VK_RIGHT | VK_DOWN) = (m.grid, key) {
            let at = m.hot.unwrap_or(chosen);
            let to = match key {
                VK_LEFT if at % 3 > 0 => at - 1,
                VK_RIGHT if at % 3 < 2 => at + 1,
                VK_UP if at > 2 => at - 3,
                VK_DOWN if at < 6 => at + 3,
                _ => at,
            };
            return set_hot(m, Some(to));
        }
        match key {
            VK_UP => step(m, -1),
            VK_DOWN => step(m, 1),
            VK_LEFT => m.end = m.bar.as_ref().and_then(|b| b.before.last()).map(middle),
            VK_RIGHT => m.end = m.bar.as_ref().and_then(|b| b.after.first()).map(middle),
            VK_RETURN => m.end = m.hot.map(End::Chosen),
            VK_ESCAPE | VK_MENU => m.end = Some(End::Closed),
            _ => {}
        }
    });
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wparam: usize, lparam: isize) -> isize {
    match catch_unwind(AssertUnwindSafe(|| handle(hwnd, msg, lparam))) {
        Ok(Some(result)) => result,
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe fn handle(hwnd: HWND, msg: u32, lparam: isize) -> Option<isize> {
    let (x, y) = (lparam as i16 as i32, (lparam >> 16) as i16 as i32);
    match msg {
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = core::mem::zeroed();
            let dc = BeginPaint(hwnd, &mut ps);
            with(|m| match m.grid {
                Some(chosen) => render_grid(chosen, m.hot).show(dc),
                None => render(&m.entries, m.size, m.scroll, [m.more(-1), m.more(1)], m.bar.as_ref().map_or(0, |b| b.item), m.hot).show(dc),
            });
            EndPaint(hwnd, &ps);
        }
        WM_ERASEBKGND => return Some(1),
        // The menu has the mouse, wherever it is.
        WM_MOUSEMOVE => {
            let mut at = POINT { x, y };
            ClientToScreen(hwnd, &mut at);
            with(|m| {
                if m.mouse.replace(at) == Some(at) {
                    return;
                }
                m.start = m.start.filter(|s| (s.x - at.x).abs().max((s.y - at.y).abs()) <= DRAG);
                set_hot(m, m.entry_at(x, y));
                let over = |r: &&RECT| (r.left..r.right).contains(&at.x) && (r.top..r.bottom).contains(&at.y);
                if m.bar.as_ref().is_some_and(|b| b.before.iter().chain(&b.after).find(over).is_some()) {
                    m.end = Some(End::Other(at));
                }
            });
        }
        WM_LBUTTONDOWN | WM_RBUTTONDOWN => {
            with(|m| {
                m.start = None;
                if !((0..m.size.0).contains(&x) && (0..m.size.1).contains(&y)) {
                    m.end = Some(End::Closed);
                }
            });
        }
        WM_LBUTTONUP | WM_RBUTTONUP => {
            with(|m| {
                if m.start.take().is_none() {
                    m.end = m.entry_at(x, y).map(End::Chosen);
                }
            });
        }
        // With its owner, when the user goes to another program.
        WM_CAPTURECHANGED | WM_DESTROY => {
            with(|m| m.end = m.end.or(Some(End::Closed)));
        }
        WM_TIMER => {
            with(|m| {
                if GetForegroundWindow() != m.front {
                    m.end = Some(End::Closed);
                }
                let mut at = POINT::default();
                ClientToScreen(hwnd, &mut at);
                if let Some(end) = m.mouse.and_then(|mouse| m.arrow_at(mouse.x - at.x, mouse.y - at.y)) {
                    m.scroll_to(m.scroll + end * ENTRY_H);
                }
            });
        }
        _ => return None,
    }
    Some(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entries() -> Vec<Entry> {
        vec![
            Entry::new(Some(Icon::Map), "Map", "F5", true, true),
            Entry::line(),
            Entry::new(None, "Event", "F6", false, false),
            Entry::new(None, "Region", "F7", true, false),
        ]
    }

    #[test]
    fn has_the_size_of_the_editors() {
        let sizes = [("Map", 25), ("Event", 31), ("Region", 37), ("F5", 12), ("F6", 12), ("F7", 12)];
        let width = |text: &str| sizes.iter().find(|s| s.0 == text).map_or(0, |s| s.1);
        assert_eq!(size(&entries(), width), (155, 3 + 3 * 24 + 8 + 3));
    }

    #[test]
    fn only_what_is_on_can_be_chosen() {
        let e = entries();
        let at = |y| entry_at(&e, 155, 20, y);
        assert_eq!((at(2), at(3), at(26), at(30), at(40), at(59), at(82), at(83)), (None, Some(0), Some(0), None, None, Some(3), Some(3), None));
        assert_eq!((entry_at(&e, 155, 0, 10), entry_at(&e, 155, 154, 10), entry_at(&e, 155, -5, 10)), (None, None, None));
        assert_eq!((next(&e, None, 1), next(&e, None, -1), next(&e, Some(0), 1), next(&e, Some(3), 1)), (Some(0), Some(3), Some(3), Some(0)));
        assert_eq!(next(&[Entry::line()], None, 1), None);
    }

    #[test]
    fn the_square_has_nine_points() {
        let at = |col: i32, row: i32| cell_at(GRID_PAD + 1 + col * (CELL + 1) + CELL / 2, GRID_PAD + 1 + row * (CELL + 1) + CELL / 2);
        assert_eq!([at(0, 0), at(2, 0), at(1, 1), at(0, 2), at(2, 2)], [Some(0), Some(2), Some(4), Some(6), Some(8)]);
        assert_eq!((at(3, 0), at(0, -1), cell_at(1, 40)), (None, None, None));
    }

    #[test]
    fn a_tall_menu_scrolls_to_what_the_keys_are_on() {
        let entries: Vec<Entry> = (0..20).map(|_| Entry::new(None, "a", "", true, false)).collect();
        let full = size(&entries, |_| 0).1;
        let null = core::ptr::null_mut();
        let mut m = Menu { window: null, entries, size: (100, 200), full, scroll: 0, bar: None, grid: None, hot: None, mouse: None, start: None, front: null, end: None };
        assert_eq!((m.more(-1), m.more(1), m.arrow_at(50, 195), m.entry_at(50, 195), m.entry_at(50, 10)), (false, true, Some(1), None, Some(0)));
        m.show(12);
        // The entry is whole, above the arrow.
        let top = TOP + 12 * ENTRY_H - m.scroll;
        assert!(top >= SCROLL_H && top + ENTRY_H <= 200 - SCROLL_H);
        assert_eq!(m.entry_at(50, top + 5), Some(12));
        m.show(19);
        assert_eq!((m.scroll, m.more(1)), (full - 200, false));
        m.show(0);
        assert_eq!((m.scroll, m.more(-1)), (0, false));
    }

    /// cargo test preview_menu -- --ignored
    #[test]
    #[ignore]
    fn preview_menu() {
        let e = entries();
        let measure = Canvas::new(1, 1);
        render(&e, size(&e, |t| measure.text_width(t, Font::Normal)), 0, [false; 2], 46, Some(3)).save("target/menu.png");
        render_grid(4, Some(2)).save("target/menu_grid.png");
        let many: Vec<Entry> = (1..40).map(|i| Entry::new(None, &format!("{i:03}: Tileset"), "", true, i == 5)).collect();
        let (width, _) = size(&many, |t| measure.text_width(t, Font::Normal));
        render(&many, (width, 200), 50, [true, true], 0, Some(6)).save("target/menu_tall.png");
    }
}
