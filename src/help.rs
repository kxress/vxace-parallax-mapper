// The window that says how to use the mapper. The Parallax menu opens it.

use crate::icons::{self, Icon};
use crate::sys::*;
use crate::ui::{self, register, Canvas, Font};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

const CLASS_NAME: &str = "VxAceParallaxMapperHelp";
const TITLE: &str = "How to use the parallax mapper";
const WIDTH: i32 = 780;
const HEIGHT: i32 = 596;
const MARGIN: i32 = 22;
const COLUMN: i32 = (WIDTH - 3 * MARGIN) / 2;
const ROW: i32 = 23;
/// Where the text of a row starts, after its keys.
const TEXT_LEFT: i32 = 132;

enum Row {
    Title(&'static str),
    /// A tool: its icon, name, key and what it does.
    Tool(Icon, &'static str, &'static str, &'static str),
    /// Keys, or the mouse, and what they do.
    Keys(&'static str, &'static str),
}

const LEFT: &[Row] = &[
    Row::Title("Modes"),
    Row::Tool(Icon::Map, "Map", "[F5]", "The editor's drawing tools"),
    Row::Tool(Icon::Mode, "Parallax", "[F8]", "Objects anywhere, with these tools:"),
    Row::Tool(Icon::Place, "Place", "[P]", "Puts the palette's tiles anywhere"),
    Row::Tool(Icon::Select, "Select", "[S]", "Click, or drag a rectangle"),
    Row::Tool(Icon::Lasso, "Lasso", "[L]", "Or [Alt+Drag] with any tool"),
    Row::Title("Selecting objects"),
    Row::Keys("[Shift+Click]", "Add or remove an object"),
    Row::Keys("[Ctrl+Click]", "Select while you place tiles"),
    Row::Keys("[Ctrl+A]", "Select everything"),
    Row::Keys("[Esc]", "Deselect"),
    Row::Keys("Right-click", "Menu for the selection"),
];

const RIGHT: &[Row] = &[
    Row::Title("Moving and changing them"),
    Row::Keys("Drag", "Move the selection"),
    Row::Keys("[Shift] and drag", "On the grid, or off it with Snap on"),
    Row::Keys("[Arrows]", "Move 1 pixel, or 1 tile with [Shift]"),
    Row::Keys("[Del]", "Delete"),
    Row::Keys("[Ctrl+Z] [Ctrl+Y]", "Undo and redo"),
    Row::Title("Groups"),
    Row::Keys("[Ctrl+G]", "Join the selection into a group"),
    Row::Keys("[Ctrl+Shift+G]", "Split the group"),
    Row::Keys("", "A group has an orange frame and moves as one"),
    Row::Title("Showing"),
    Row::Keys("[F2] [F3] [F4]", "Layers below, above, or all"),
    Row::Keys("[B]", "Cells that block the player"),
    Row::Keys("[R]", "The reference image"),
];

const NOTES: &[(Icon, &str)] = &[
    (Icon::Above, "Tiles with the star in the tileset's passage settings go above the player, and the others below. Tiles with the X block."),
    (Icon::Place, "Tiles from another tileset: choose it with the arrow beside the palette's E tab. The map keeps its own tileset, which Map mode shows."),
    (Icon::Anchor, "The square of nine points chooses which point of an object goes at the mouse when you place it."),
    (Icon::Delete, "To leave tiles out of the selection, right-click or right-drag them in the palette. Do it again to put them back."),
    (Icon::Blocked, "Blocked cells become region 19, which stops the player. When a cell is free again, the region you painted there comes back."),
    (Icon::Done, "The tile with a ring after region 63 keeps objects from blocking the cell. Painting the gray tile or another region takes that back."),
];

/// Draws `rows` with their left at `x`, from `y` down. Returns where they
/// end.
fn column(c: &mut Canvas, x: i32, mut y: i32, rows: &[Row]) -> i32 {
    for (i, row) in rows.iter().enumerate() {
        if let Row::Title(title) = row {
            y += if i > 0 { 12 } else { 0 };
            c.text(x, y + 10, title, Font::Title, ui::INK);
            c.fill(x, y + 24, COLUMN, 1, 0xc9d9ee);
            y += 31;
            continue;
        }
        let middle = y + ROW / 2;
        match row {
            Row::Tool(icon, name, key, text) => {
                icons::draw(c, *icon, x, middle - 8, true);
                c.text(x + 23, middle, name, Font::Bold, ui::TEXT);
                c.rich_text(x + 92, middle, key, ui::TEXT);
                c.rich_text(x + TEXT_LEFT, middle, text, ui::TEXT);
            }
            Row::Keys(keys, text) => {
                c.rich_text(x, middle, keys, ui::TEXT);
                let left = if keys.is_empty() { x } else { x + TEXT_LEFT };
                c.rich_text(left, middle, text, if keys.is_empty() { ui::TEXT_SOFT } else { ui::TEXT });
            }
            Row::Title(_) => {}
        }
        y += ROW;
    }
    y
}

fn render() -> Canvas {
    let mut c = Canvas::new(WIDTH, HEIGHT);
    c.gradient(0, 0, WIDTH, HEIGHT, 0xffffff, 0xf3f8ff);
    let left = column(&mut c, MARGIN, 16, LEFT);
    let right = column(&mut c, 2 * MARGIN + COLUMN, 16, RIGHT);
    let mut y = left.max(right) + 14;
    let height = NOTES.len() as i32 * 27 + 18;
    let (x, w) = (MARGIN - 6, WIDTH - 2 * MARGIN + 12);
    c.round_rect(x as f32, y as f32, w as f32, height as f32, 5.0, 0xeaf3ff, 0xdfecfd);
    c.round_frame(x as f32, y as f32, w as f32, height as f32, 5.0, 0xb7cfee);
    y += 22;
    for (icon, note) in NOTES {
        icons::draw(&mut c, *icon, x + 10, y - 8, true);
        c.rich_text(x + 34, y, note, ui::TEXT);
        y += 27;
    }
    c
}

static WINDOW: AtomicUsize = AtomicUsize::new(0);

pub unsafe fn install() {
    register(CLASS_NAME, 0, window_proc);
}

/// Opens the window over the main window `frame`, or closes it when it is
/// open.
pub unsafe fn show(frame: HWND) {
    let window = WINDOW.load(Relaxed) as HWND;
    if !window.is_null() && IsWindow(window) != 0 {
        DestroyWindow(window);
        return;
    }
    let style = WS_POPUP | WS_CAPTION | WS_SYSMENU;
    let mut size = RECT { left: 0, top: 0, right: WIDTH, bottom: HEIGHT };
    AdjustWindowRect(&mut size, style, 0);
    let (w, h) = (size.right - size.left, size.bottom - size.top);
    let mut over = RECT::default();
    GetWindowRect(frame, &mut over);
    let (x, y) = ((over.left + over.right - w) / 2, (over.top + over.bottom - h) / 2);
    let window = CreateWindowExW(0, wide(CLASS_NAME).as_ptr(), wide(TITLE).as_ptr(), style | WS_VISIBLE, x, y.max(0), w, h, frame, core::ptr::null_mut(), crate::self_module(), core::ptr::null());
    WINDOW.store(window as usize, Relaxed);
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wparam: usize, lparam: isize) -> isize {
    match msg {
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = core::mem::zeroed();
            let dc = BeginPaint(hwnd, &mut ps);
            let _ = catch_unwind(AssertUnwindSafe(|| render().show(dc)));
            EndPaint(hwnd, &ps);
            0
        }
        WM_ERASEBKGND => 1,
        WM_KEYDOWN if wparam == VK_ESCAPE => {
            DestroyWindow(hwnd);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// cargo test preview_help -- --ignored
    #[test]
    #[ignore]
    fn preview_help() {
        render().save("target/help.png");
    }
}
