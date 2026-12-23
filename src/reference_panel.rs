// The panel under the toolbar's Reference button, laid out like the layers of
// image editors: the blend mode and the opacity of the selected reference image,
// the list of images with the topmost first, and a row of buttons for the
// selected one. It closes when the user clicks anywhere else.

use crate::fog_image::FogImage;
use crate::icons::{self, Icon};
use crate::mapper::{self, Tool};
use crate::menu::{self, End, Entry};
use crate::references::{Align, Blend, OPACITY};
use crate::sys::*;
use crate::toolbar;
use crate::ui::{self, add_tips, register, Canvas, Font};
use std::cell::Cell;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering::Relaxed};
use std::sync::Arc;

const CLASS_NAME: &str = "VxAceParallaxMapperReferences";
const PAD: i32 = 6;
const WIDTH: i32 = 306;
const INNER: i32 = WIDTH - 2 * PAD;
/// The space between the rows, and the height of the first one.
const GAP: i32 = 5;
const CONTROL: i32 = 26;
const BLEND_W: i32 = 88;
/// The rows of the list. More than fit scroll.
const ROW: i32 = 28;
const ROWS: usize = 5;
/// The size of an image's small picture.
const THUMB: (i32, i32) = (28, 18);
/// The buttons under the list, from the left. None is a line between groups.
/// Remove is at the right end.
const BUTTON: i32 = 24;
const LINE_W: i32 = 9;
const BUTTONS: [Option<(Part, Icon, &str)>; 13] = [
    Some((Part::Add, Icon::AddPicture, "Add image...")),
    None,
    Some((Part::Align(Align::Left), Icon::AlignLeft, "Align with the left edge of the map")),
    Some((Part::Align(Align::Center), Icon::AlignCenter, "Center on the map horizontally")),
    Some((Part::Align(Align::Right), Icon::AlignRight, "Align with the right edge of the map")),
    None,
    Some((Part::Align(Align::Top), Icon::AlignTop, "Align with the top edge of the map")),
    Some((Part::Align(Align::Middle), Icon::AlignMiddle, "Center on the map vertically")),
    Some((Part::Align(Align::Bottom), Icon::AlignBottom, "Align with the bottom edge of the map")),
    None,
    Some((Part::Actual, Icon::Actual, "Original size\nAt the map's top left corner")),
    Some((Part::Cover, Icon::Cover, "Cover map\nScales it to fill the map, keeping its shape")),
    Some((Part::Move, Icon::Move, "Move or resize\nDrag on the map. Esc to end")),
];
const REMOVE: (Part, Icon, &str) = (Part::Remove, Icon::Delete, "Remove (Del)");
/// Without images the panel has one button and says what it is for.
const ADD_W: i32 = 112;
const ABOUT: &str = "Images to trace over. Not in the game.";

/// What the mouse can click.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Part {
    Blend,
    Opacity,
    Image(usize),
    Add,
    Align(Align),
    Actual,
    Cover,
    Move,
    /// Takes the selected image off the map.
    Remove,
}

/// Left, top, width and height.
type Area = (i32, i32, i32, i32);

struct Layout {
    parts: Vec<(Part, Area)>,
    /// The list, and lines between buttons.
    list: Area,
    lines: Vec<Area>,
    size: (i32, i32),
}

/// Where everything goes with `images` images, when the list starts with the
/// row `first`.
fn layout(images: usize, first: usize) -> Layout {
    let mut l = Layout { parts: Vec::new(), list: (0, 0, 0, 0), lines: Vec::new(), size: (WIDTH, 0) };
    if images == 0 {
        l.parts.push((Part::Add, (PAD, PAD, ADD_W, CONTROL)));
        // The text is measured when it is drawn. This is its room.
        l.size = (PAD + ADD_W + 10 + ABOUT.len() as i32 * 6, CONTROL + 2 * PAD);
        return l;
    }
    l.parts.push((Part::Blend, (PAD, PAD, BLEND_W, CONTROL)));
    l.parts.push((Part::Opacity, (PAD + BLEND_W + 4, PAD, INNER - BLEND_W - 4, CONTROL)));
    let top = PAD + CONTROL + GAP;
    let shown = images.min(ROWS);
    l.list = (PAD, top, INNER, shown as i32 * ROW + 2);
    // The topmost image comes first.
    for (row, i) in (0..images).rev().skip(first).take(shown).enumerate() {
        l.parts.push((Part::Image(i), (PAD + 1, top + 1 + row as i32 * ROW, INNER - 2, ROW)));
    }
    let y = top + l.list.3 + GAP;
    let mut x = PAD;
    for button in BUTTONS {
        match button {
            Some((part, _, _)) => {
                l.parts.push((part, (x, y, BUTTON, BUTTON)));
                x += BUTTON;
            }
            None => {
                l.lines.push((x + LINE_W / 2, y + 3, 1, BUTTON - 6));
                x += LINE_W;
            }
        }
    }
    l.parts.push((REMOVE.0, (WIDTH - PAD - BUTTON, y, BUTTON, BUTTON)));
    l.size.1 = y + BUTTON + PAD;
    l
}

impl Layout {
    fn part_at(&self, x: i32, y: i32) -> Option<Part> {
        let inside = |(left, top, w, h): Area| (left..left + w).contains(&x) && (top..top + h).contains(&y);
        self.parts.iter().find(|&&(_, area)| inside(area)).map(|p| p.0)
    }

    fn area(&self, part: Part) -> Option<Area> {
        self.parts.iter().find(|p| p.0 == part).map(|p| p.1)
    }
}

/// The first row of a list of `images` that starts at `first`, scrolled just
/// far enough to show the image `selected`.
fn scrolled(images: usize, first: usize, selected: Option<usize>) -> usize {
    let last = images.saturating_sub(ROWS);
    let Some(row) = selected.filter(|&i| i < images).map(|i| images - 1 - i) else { return first.min(last) };
    first.clamp((row + 1).saturating_sub(ROWS), row).min(last)
}

/// The opacity in percent that the bar at `area` has with the mouse at `x`.
fn opacity_at((left, _, w, _): Area, x: i32) -> u8 {
    let part = ((x - left) as f32 / (w - 1) as f32).clamp(0.0, 1.0);
    // In steps of 5, which are easy to find again.
    ((part * 20.0).round() as u8 * 5).clamp(*OPACITY.start(), *OPACITY.end())
}

/// Draws `image` as large as `area` allows, in its middle.
fn thumbnail(c: &mut Canvas, image: &FogImage, (x, y, w, h): Area) {
    let full = image.at_zoom(0);
    let scale = (w as f32 / full.width as f32).min(h as f32 / full.height as f32);
    let (tw, th) = (((full.width as f32 * scale) as i32).max(1), ((full.height as f32 * scale) as i32).max(1));
    let picture = image.at_zoom(((1.0 / scale).max(1.0).log2() as usize).min(3));
    let step = (picture.width as f32 / tw as f32, picture.height as f32 / th as f32);
    let (left, top) = (x + (w - tw) / 2, y + (h - th) / 2);
    for (py, px) in (0..th).flat_map(|py| (0..tw).map(move |px| (py, px))) {
        // The middle of nine points in the pixel, over white.
        let mut sum = [0u32; 3];
        for i in 0..9 {
            let (dx, dy) = ((i % 3) as f32 / 3.0 + 1.0 / 6.0, (i / 3) as f32 / 3.0 + 1.0 / 6.0);
            let p = picture.sample((px as f32 + dx) * step.0, (py as f32 + dy) * step.1);
            for (total, shift) in sum.iter_mut().zip([16, 8, 0]) {
                *total += (p >> shift & 0xff) + 255 - (p >> 24);
            }
        }
        c.put(left + px, top + py, sum.iter().fold(0, |color, total| color << 8 | (total / 9).min(255)));
    }
    c.round_frame(left as f32 - 1.0, top as f32 - 1.0, tw as f32 + 2.0, th as f32 + 2.0, 0.0, 0x9db9de);
}

struct Image {
    name: String,
    image: Option<Arc<FogImage>>,
}

/// Draws the picture of `image` and its name, cut to fit in `area`. The kind of
/// file is left out: the tooltip has it.
fn named(c: &mut Canvas, image: &Image, (x, y, w, h): Area) {
    if let Some(picture) = &image.image {
        thumbnail(c, picture, (x, y + (h - THUMB.1) / 2, THUMB.0, THUMB.1));
    }
    let left = THUMB.0 + 9;
    let name = image.name.rsplit_once('.').map_or(&image.name[..], |n| n.0);
    let name = ui::fit(name, w - left, |t| c.text_width(t, Font::Normal));
    c.text(x + left, y + h / 2, &name, Font::Normal, if image.image.is_some() { ui::TEXT } else { ui::TEXT_OFF });
}

/// How the selected image shows, and the first row of the list.
struct Look {
    selected: Option<usize>,
    opacity: u8,
    blend: Blend,
    first: usize,
}

fn render(images: &[Image], look: &Look, hover: Option<Part>, pressed: Option<Part>) -> Canvas {
    let l = layout(images.len(), look.first);
    let (width, height) = l.size;
    let mut c = Canvas::new(width, height);
    c.fill(0, 0, width, height, ui::BORDER);
    c.gradient(1, 1, width - 2, height - 2, 0xffffff, 0xeef5ff);
    if images.is_empty() {
        c.text(PAD + ADD_W + 10, height / 2, ABOUT, Font::Normal, ui::TEXT_SOFT);
    } else {
        let (x, y, w, h) = l.list;
        c.fill(x, y, w, h, 0xb7cbe6);
        c.fill(x + 1, y + 1, w - 2, h - 2, 0xffffff);
    }
    for &(x, y, w, h) in &l.lines {
        c.fill(x, y, w, h, 0xb7cbe6);
    }
    for &(part, area) in &l.parts {
        let (x, y, w, h) = area;
        let over = hover == Some(part) && (pressed.is_none() || pressed == Some(part));
        let face = match () {
            _ if part == Part::Blend && pressed == Some(part) => Face::Open,
            _ if over && pressed == Some(part) => Face::Down,
            _ if over => Face::Over,
            _ => Face::Plain,
        };
        let (icon_y, middle) = (y + (h - 16) / 2, y + h / 2);
        match part {
            Part::Blend => {
                button(&mut c, area, face);
                c.text(x + 9, middle, look.blend.name(), Font::Normal, ui::TEXT);
                icons::draw(&mut c, Icon::More, x + w - 20, icon_y, true);
            }
            Part::Opacity => {
                button(&mut c, area, if over { Face::Over } else { Face::Plain });
                let (left, top, wide, high) = (x as f32 + 1.0, y as f32 + 1.0, w as f32 - 2.0, h as f32 - 2.0);
                c.round_rect(left, top, wide, high, 2.0, 0xffffff, 0xffffff);
                let filled = (w - 2) * look.opacity as i32 / 100;
                c.round_rect(left, top, filled.max(4) as f32, high, 2.0, 0xd3e6fc, 0xa2c8f4);
                c.text(x + 9, middle, "Opacity", Font::Normal, ui::TEXT);
                let percent = format!("{}%", look.opacity);
                c.text(x + w - 9 - c.text_width(&percent, Font::Normal), middle, &percent, Font::Normal, ui::TEXT);
            }
            Part::Image(i) => {
                if look.selected == Some(i) || over {
                    let (fill, edge) = if look.selected == Some(i) { (0xffe2b0, 0xdcb679) } else { (0xfff6e4, 0xf0dcb8) };
                    c.fill(x, y, w, h, edge);
                    c.fill(x + 1, y + 1, w - 2, h - 2, fill);
                }
                named(&mut c, &images[i], (x + 6, y, w - 6 - 10, h));
            }
            Part::Add if images.is_empty() => {
                button(&mut c, area, face);
                icons::draw(&mut c, Icon::AddPicture, x + 7, icon_y, true);
                c.text(x + 29, middle, "Add image...", Font::Normal, ui::TEXT);
            }
            _ => {
                // Like the toolbar's, these have no frame until the mouse is
                // on them.
                if face != Face::Plain {
                    button(&mut c, area, face);
                }
                if let Some((_, icon, _)) = info(part) {
                    icons::draw(&mut c, icon, x + 4, icon_y, true);
                }
            }
        }
    }
    if images.len() > ROWS {
        // How much of the list shows, and where in it that is.
        let (x, y, w, h) = l.list;
        let (track, all) = (h - 6, images.len() as i32);
        c.round_rect((x + w - 6) as f32, (y + 3 + track * look.first as i32 / all) as f32, 3.0, (track * ROWS as i32 / all) as f32, 1.5, 0x9db9de, 0x9db9de);
    }
    c
}

/// The button in the last row for `part`.
fn info(part: Part) -> Option<(Part, Icon, &'static str)> {
    BUTTONS.into_iter().flatten().chain([REMOVE]).find(|b| b.0 == part)
}

/// How a button looks.
#[derive(Clone, Copy, PartialEq)]
enum Face {
    Plain,
    Over,
    /// Its menu is open.
    Open,
    Down,
}

fn button(c: &mut Canvas, (x, y, w, h): Area, face: Face) {
    let (x, y, w, h) = (x as f32, y as f32, w as f32, h as f32);
    let (from, to, edge) = match face {
        Face::Plain => (0xffffff, 0xe8f0fc, 0x9db9de),
        Face::Over => (0xfff4dc, 0xffe3ab, 0xdcb679),
        Face::Open => (0xffe9c0, 0xffd694, 0xcf9f55),
        Face::Down => (0xf9a94a, 0xfdc57f, 0xb06f27),
    };
    c.round_rect(x, y, w, h, 3.0, from, to);
    c.round_frame(x, y, w, h, 3.0, edge);
}

fn layout_now() -> Layout {
    let (images, _) = mapper::reference_images();
    layout(images.len(), FIRST.get().min(images.len().saturating_sub(ROWS)))
}

fn render_now() -> Canvas {
    let (images, selected) = mapper::reference_images();
    let images: Vec<Image> = images.into_iter().map(|(name, image)| Image { name, image }).collect();
    let status = mapper::status();
    let look = Look { selected, opacity: status.reference_opacity.unwrap_or(50), blend: status.reference_blend, first: FIRST.get().min(images.len().saturating_sub(ROWS)) };
    render(&images, &look, HOVER.get(), PRESSED.get())
}

static WINDOW: AtomicUsize = AtomicUsize::new(0);
static TIPS: AtomicUsize = AtomicUsize::new(0);
/// When the panel last closed, in GetTickCount's milliseconds.
static CLOSED: AtomicU32 = AtomicU32::new(0);

thread_local! {
    /// The first row of the list that shows.
    static FIRST: Cell<usize> = const { Cell::new(0) };
    /// What is under the mouse, and what the mouse holds down.
    static HOVER: Cell<Option<Part>> = const { Cell::new(None) };
    static PRESSED: Cell<Option<Part>> = const { Cell::new(None) };
    static TRACKING: Cell<bool> = const { Cell::new(false) };
}

pub unsafe fn install() {
    register(CLASS_NAME, 0, window_proc);
}

/// True when the press that the caller handles closed the panel.
pub fn just_closed() -> bool {
    unsafe { GetTickCount() }.wrapping_sub(CLOSED.load(Relaxed)) < 200
}

/// Opens the panel for the main window `frame` with its top left corner at
/// `corner` on the screen, or farther left if it is too wide for `frame`.
pub unsafe fn open(frame: HWND, corner: POINT) {
    close();
    for state in [&HOVER, &PRESSED] {
        state.set(None);
    }
    TRACKING.set(false);
    show_selected();
    let (width, height) = layout_now().size;
    let mut over = RECT::default();
    GetWindowRect(frame, &mut over);
    let x = corner.x.min(over.right - width - 10).max(over.left);
    let window = CreateWindowExW(0, wide(CLASS_NAME).as_ptr(), core::ptr::null(), WS_POPUP, x, corner.y, width, height, frame, core::ptr::null_mut(), crate::self_module(), core::ptr::null());
    WINDOW.store(window as usize, Relaxed);
    arrange(window);
    ShowWindow(window, SW_SHOW);
}

/// Scrolls the list to the selected image.
fn show_selected() {
    let (images, selected) = mapper::reference_images();
    FIRST.set(scrolled(images.len(), FIRST.get(), selected));
}

/// Gives the window the size of the panel, and its parts their tooltips.
unsafe fn arrange(hwnd: HWND) {
    let l = layout_now();
    SetWindowPos(hwnd, core::ptr::null_mut(), 0, 0, l.size.0, l.size.1, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
    InvalidateRect(hwnd, core::ptr::null(), 0);
    let tips = TIPS.swap(0, Relaxed) as HWND;
    if !tips.is_null() {
        DestroyWindow(tips);
    }
    let (images, _) = mapper::reference_images();
    let tip = |part: Part| match part {
        // The button of an empty panel has its name in it.
        _ if images.is_empty() => "",
        Part::Blend => "Blend mode",
        Part::Image(i) => &images[i].0,
        _ => info(part).map_or("", |b| b.2),
    };
    let areas: Vec<(RECT, &str)> = l.parts.iter().map(|&(part, (x, y, w, h))| (RECT { left: x, top: y, right: x + w, bottom: y + h }, tip(part))).filter(|t| !t.1.is_empty()).collect();
    TIPS.store(add_tips(hwnd, &areas) as usize, Relaxed);
}

/// Shows the images as they are now, after a change from outside the panel,
/// such as undo.
pub unsafe fn refresh() {
    let hwnd = WINDOW.load(Relaxed) as HWND;
    if hwnd.is_null() || IsWindow(hwnd) == 0 {
        return;
    }
    let mut client = RECT::default();
    GetClientRect(hwnd, &mut client);
    if (client.right, client.bottom) == layout_now().size {
        InvalidateRect(hwnd, core::ptr::null(), 0);
    } else {
        show_selected();
        arrange(hwnd);
    }
}

/// Handles a key of the panel's before the editor, for which Del is a command
/// in all of its windows. True when the editor must not see it.
pub unsafe fn on_key(msg: &MSG) -> bool {
    let removes = msg.hwnd as usize == WINDOW.load(Relaxed) && !msg.hwnd.is_null() && msg.wparam == VK_DELETE;
    if removes && msg.message == WM_KEYDOWN {
        run(msg.hwnd, Part::Remove);
    }
    removes
}

/// Opens the list of blending modes under its button.
unsafe fn choose_blend(hwnd: HWND) {
    let Some((x, y, _, h)) = layout_now().area(Part::Blend) else { return };
    let mut at = POINT { x, y: y + h };
    ClientToScreen(hwnd, &mut at);
    let now = mapper::status().reference_blend;
    let entries = Blend::ALL.iter().map(|&b| Entry::new(None, b.name(), "", true, b == now)).collect();
    if let End::Chosen(i) = menu::open(hwnd, at, None, entries) {
        mapper::set_reference_blend(Blend::ALL[i]);
        toolbar::update();
    }
}

unsafe fn close() {
    let window = WINDOW.swap(0, Relaxed) as HWND;
    // It owns the tooltips, which go with it.
    TIPS.store(0, Relaxed);
    if !window.is_null() && IsWindow(window) != 0 {
        DestroyWindow(window);
    }
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wparam: usize, lparam: isize) -> isize {
    match catch_unwind(AssertUnwindSafe(|| handle(hwnd, msg, wparam, lparam))) {
        Ok(Some(result)) => result,
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe fn handle(hwnd: HWND, msg: u32, wparam: usize, lparam: isize) -> Option<isize> {
    let (x, y) = (lparam as i16 as i32, (lparam >> 16) as i16 as i32);
    let set = |state: &'static std::thread::LocalKey<Cell<Option<Part>>>, part: Option<Part>| {
        if state.replace(part) != part {
            InvalidateRect(hwnd, core::ptr::null(), 0);
        }
    };
    let fade = |first: bool| {
        if let Some(bar) = layout_now().area(Part::Opacity) {
            mapper::set_reference_opacity(opacity_at(bar, x), first);
        }
        InvalidateRect(hwnd, core::ptr::null(), 0);
    };
    match msg {
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = core::mem::zeroed();
            let dc = BeginPaint(hwnd, &mut ps);
            render_now().show(dc);
            EndPaint(hwnd, &ps);
        }
        WM_ERASEBKGND => return Some(1),
        WM_ACTIVATE => {
            // The main window looks active while the panel is open.
            let frame = GetWindow(hwnd, GW_OWNER);
            if wparam & 0xffff != 0 {
                SendMessageW(frame, WM_NCACTIVATE, 1, 0);
            } else {
                CLOSED.store(GetTickCount(), Relaxed);
                if lparam as HWND != frame {
                    SendMessageW(frame, WM_NCACTIVATE, 0, 0);
                }
                PostMessageW(hwnd, WM_CLOSE, 0, 0);
            }
            return None;
        }
        WM_KEYDOWN if wparam == VK_ESCAPE => {
            close();
            mapper::focus_view();
        }
        WM_MOUSEWHEEL => {
            let notches = (wparam >> 16) as i16 as i32 / 120;
            let last = mapper::reference_images().0.len().saturating_sub(ROWS) as i32;
            FIRST.set((FIRST.get() as i32 - notches).clamp(0, last) as usize);
            arrange(hwnd);
        }
        WM_MOUSEMOVE => {
            if !TRACKING.replace(true) {
                let mut track = TRACKMOUSEEVENT { size: core::mem::size_of::<TRACKMOUSEEVENT>() as u32, flags: TME_LEAVE, hwnd, hover_time: 0 };
                TrackMouseEvent(&mut track);
            }
            set(&HOVER, layout_now().part_at(x, y));
            if PRESSED.get() == Some(Part::Opacity) {
                fade(false);
            }
        }
        WM_MOUSELEAVE => {
            TRACKING.set(false);
            set(&HOVER, None);
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            let part = layout_now().part_at(x, y);
            set(&HOVER, part);
            match part {
                // Like a menu, the list opens on the press.
                Some(Part::Blend) => {
                    set(&PRESSED, part);
                    choose_blend(hwnd);
                    set(&PRESSED, None);
                }
                Some(_) => {
                    set(&PRESSED, part);
                    SetCapture(hwnd);
                    if part == Some(Part::Opacity) {
                        fade(true);
                    }
                }
                None => {}
            }
        }
        WM_LBUTTONUP => {
            let part = PRESSED.replace(None);
            if part.is_some() {
                ReleaseCapture();
                InvalidateRect(hwnd, core::ptr::null(), 0);
            }
            match part {
                Some(Part::Opacity) => mapper::save_references(),
                Some(part) if layout_now().part_at(x, y) == Some(part) => run(hwnd, part),
                _ => {}
            }
        }
        WM_CAPTURECHANGED => {
            // The mouse is no longer the panel's, as when the user goes to
            // another program.
            if PRESSED.get() == Some(Part::Opacity) {
                mapper::save_references();
            }
            set(&PRESSED, None);
        }
        _ => return None,
    }
    Some(0)
}

unsafe fn run(hwnd: HWND, part: Part) {
    match part {
        Part::Image(i) => mapper::choose_reference(i),
        Part::Remove => {
            if let Some(i) = mapper::reference_images().1 {
                mapper::remove_reference(i);
                show_selected();
            }
        }
        Part::Align(align) => mapper::align_reference(align),
        Part::Actual => mapper::match_reference(),
        Part::Cover => mapper::cover_reference(),
        Part::Move => {
            close();
            mapper::set_tool(Tool::Reference);
            mapper::focus_view();
        }
        Part::Add => {
            close();
            if mapper::add_reference() {
                toolbar::open_reference_panel();
            }
        }
        Part::Blend | Part::Opacity => {}
    }
    if IsWindow(hwnd) != 0 {
        arrange(hwnd);
    }
    toolbar::update();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fog_image::Pixels;

    #[test]
    fn every_part_is_where_the_mouse_finds_it() {
        for (images, first) in [(0, 0), (1, 0), (3, 0), (9, 4)] {
            let l = layout(images, first);
            for &(part, (x, y, w, h)) in &l.parts {
                assert!(x >= 0 && y >= 0 && x + w <= l.size.0 && y + h <= l.size.1, "{part:?} is outside");
                assert_eq!(l.part_at(x + w / 2, y + h / 2), Some(part));
            }
        }
        assert_eq!(layout(0, 0).parts.len(), 1);
    }

    #[test]
    fn the_topmost_image_comes_first_and_the_list_scrolls() {
        let rows = |images, first| layout(images, first).parts.iter().filter_map(|p| if let Part::Image(i) = p.0 { Some(i) } else { None }).collect::<Vec<_>>();
        assert_eq!((rows(3, 0), rows(8, 0), rows(8, 3)), (vec![2, 1, 0], vec![7, 6, 5, 4, 3], vec![4, 3, 2, 1, 0]));
        assert_eq!(layout(5, 0).size, layout(20, 0).size);
        // The lowest image, one that shows already, the topmost, and a list
        // that got shorter.
        assert_eq!((scrolled(8, 0, Some(0)), scrolled(8, 2, Some(3)), scrolled(8, 3, Some(7)), scrolled(4, 3, Some(1)), scrolled(0, 2, None)), (3, 2, 0, 0, 0));
    }

    #[test]
    fn the_opacity_goes_from_end_to_end() {
        let bar = (100, 0, 101, 22);
        assert_eq!((opacity_at(bar, 0), opacity_at(bar, 150), opacity_at(bar, 400)), (*OPACITY.start(), 50, *OPACITY.end()));
    }

    /// cargo test preview_panel -- --ignored
    #[test]
    #[ignore]
    fn preview_panel() {
        let mut pixels = Pixels::new(400, 300);
        for (i, p) in pixels.data.iter_mut().enumerate() {
            *p = if (i % 400 / 40 + i / 400 / 40) % 2 == 0 { 0xff5b_9bdf } else { 0xfff7_c653 };
        }
        let image = Arc::new(FogImage::new(pixels));
        let images = |names: &[&str]| names.iter().map(|n| Image { name: n.to_string(), image: Some(image.clone()) }).collect::<Vec<_>>();
        let look = |selected, opacity, blend, first| Look { selected, opacity, blend, first };
        let many = images(&["1.png", "village.png", "a picture with a name that is much too long for the row.jpg", "sketch.bmp", "5.png", "6.png", "7.png"]);
        render(&[], &look(None, 50, Blend::Normal, 0), None, None).save("target/panel0.png");
        render(&many[..1], &look(Some(0), 50, Blend::Multiply, 0), Some(Part::Move), None).save("target/panel1.png");
        render(&many[1..4], &look(Some(1), 80, Blend::Normal, 0), Some(Part::Image(0)), None).save("target/panel2.png");
        render(&many, &look(Some(2), 100, Blend::Overlay, 2), Some(Part::Remove), None).save("target/panel3.png");
    }
}
