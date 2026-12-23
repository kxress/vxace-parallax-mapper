// The strip under the toolbar's Reference button: how the selected reference
// image shows. It is a single row, so that the map stays in view, and does not
// grow with the number of images. Two of its buttons open a
// box under them, one at a time: the list of images, and where the selected one
// goes. The strip closes when the user clicks anywhere else.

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
/// The strip's controls, and the strip around them.
const CONTROL: i32 = 26;
const STRIP_H: i32 = CONTROL + 2 * PAD;
/// The size of an image's small picture.
const THUMB: (i32, i32) = (28, 20);
/// A line between groups, with the space around it.
const LINE_W: i32 = 13;
/// The strip's controls, from the left, with their widths. None is a line.
const STRIP: [Option<(Part, i32)>; 8] = [
    Some((Part::Images, 184)),
    Some((Part::Add, 28)),
    None,
    Some((Part::Blend, 88)),
    Some((Part::Opacity, 150)),
    None,
    Some((Part::Position, 42)),
    Some((Part::Move, 28)),
];
const SPACE: i32 = 4;
/// The end of the opacity bar, which has the number. The rest fills up.
const NUMBER_W: i32 = 42;
/// Without images the strip has one button and says what it is for.
const ADD_W: i32 = 112;
const ABOUT: &str = "Images to trace over. Not in the game.";
/// The list of images.
const LIST_W: i32 = 252;
const ROW: i32 = 30;
/// What aligns the image: the sides, then the top and bottom. A line is
/// between them.
const ALIGNS: [(Align, Icon, &str); 6] = [
    (Align::Left, Icon::AlignLeft, "Align with the left edge of the map"),
    (Align::Center, Icon::AlignCenter, "Center on the map horizontally"),
    (Align::Right, Icon::AlignRight, "Align with the right edge of the map"),
    (Align::Top, Icon::AlignTop, "Align with the top edge of the map"),
    (Align::Middle, Icon::AlignMiddle, "Center on the map vertically"),
    (Align::Bottom, Icon::AlignBottom, "Align with the bottom edge of the map"),
];
const ALIGN_W: i32 = 30;
/// Under those, what is used too seldom to know by an icon alone.
const FITS: [(Part, Icon, &str); 2] = [(Part::Actual, Icon::Actual, "Original size"), (Part::Cover, Icon::Cover, "Cover map")];
const POSITION_W: i32 = 6 * ALIGN_W + LINE_W + 2 * PAD;

/// What the mouse can click.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Part {
    /// Opens the list of images.
    Images,
    Image(usize),
    Remove(usize),
    Add,
    Blend,
    Opacity,
    /// Opens the box that says where the image goes.
    Position,
    Align(Align),
    Actual,
    Cover,
    Move,
}

/// Left, top, width and height.
type Area = (i32, i32, i32, i32);

/// Where everything goes. A part that is over another comes before it.
struct Layout {
    parts: Vec<(Part, Area)>,
    /// The strip, and the box that is open under it.
    boxes: Vec<Area>,
    /// Lines between groups, as wide or as high as a pixel.
    lines: Vec<Area>,
}

/// The layout with `images` images, and with the box open that the part `open`
/// opens.
fn layout(images: usize, open: Option<Part>) -> Layout {
    let mut l = Layout { parts: Vec::new(), boxes: Vec::new(), lines: Vec::new() };
    if images == 0 {
        l.parts.push((Part::Add, (PAD, PAD, ADD_W, CONTROL)));
        // The text is measured when it is drawn. This is its room.
        l.boxes.push((0, 0, PAD + ADD_W + 10 + ABOUT.len() as i32 * 6, STRIP_H));
        return l;
    }
    let mut x = PAD;
    for control in STRIP {
        match control {
            Some((part, w)) => {
                l.parts.push((part, (x, PAD, w, CONTROL)));
                x += w + SPACE;
            }
            None => {
                l.lines.push((x + (LINE_W - SPACE) / 2, PAD + 3, 1, CONTROL - 6));
                x += LINE_W;
            }
        }
    }
    let width = x - SPACE + PAD;
    l.boxes.push((0, 0, width, STRIP_H));
    // The borders of the box and the strip are the same line.
    let top = STRIP_H - 1;
    match open {
        Some(Part::Images) => {
            // The topmost image comes first.
            for (row, i) in (0..images).rev().enumerate() {
                let y = top + PAD + row as i32 * ROW;
                l.parts.push((Part::Remove(i), (LIST_W - PAD - 28, y + 2, 26, ROW - 4)));
                l.parts.push((Part::Image(i), (PAD, y, LIST_W - 2 * PAD, ROW)));
            }
            l.boxes.push((0, top, LIST_W, images as i32 * ROW + 2 * PAD));
        }
        Some(Part::Position) => {
            let left = width - POSITION_W;
            let mut x = left + PAD;
            for (i, (align, _, _)) in ALIGNS.into_iter().enumerate() {
                if i == 3 {
                    l.lines.push((x + LINE_W / 2, top + PAD + 3, 1, CONTROL - 6));
                    x += LINE_W;
                }
                l.parts.push((Part::Align(align), (x, top + PAD, ALIGN_W, CONTROL)));
                x += ALIGN_W;
            }
            let mut y = top + PAD + CONTROL + 5;
            l.lines.push((left + PAD, y, POSITION_W - 2 * PAD, 1));
            y += 6;
            for (part, _, _) in FITS {
                l.parts.push((part, (left + PAD, y, POSITION_W - 2 * PAD, CONTROL)));
                y += CONTROL;
            }
            l.boxes.push((left, top, POSITION_W, y + PAD - top));
        }
        _ => {}
    }
    l
}

impl Layout {
    fn size(&self) -> (i32, i32) {
        let far = |end: fn(&Area) -> i32| self.boxes.iter().map(end).max().unwrap_or(0);
        (far(|b| b.0 + b.2), far(|b| b.1 + b.3))
    }

    fn part_at(&self, x: i32, y: i32) -> Option<Part> {
        let inside = |(left, top, w, h): Area| (left..left + w).contains(&x) && (top..top + h).contains(&y);
        self.parts.iter().find(|&&(_, area)| inside(area)).map(|p| p.0)
    }

    fn area(&self, part: Part) -> Option<Area> {
        self.parts.iter().find(|p| p.0 == part).map(|p| p.1)
    }
}

/// The opacity in percent that the bar at `area` has with the mouse at `x`.
fn opacity_at((left, _, w, _): Area, x: i32) -> u8 {
    let part = ((x - left) as f32 / (w - NUMBER_W - 1) as f32).clamp(0.0, 1.0);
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

/// How the selected image shows, and which box is open.
struct Look {
    selected: Option<usize>,
    opacity: u8,
    blend: Blend,
    open: Option<Part>,
}

fn render(images: &[Image], look: &Look, hover: Option<Part>, pressed: Option<Part>) -> Canvas {
    let l = layout(images.len(), look.open);
    let (width, height) = l.size();
    let mut c = Canvas::new(width, height);
    for &(x, y, w, h) in &l.boxes {
        c.fill(x, y, w, h, ui::BORDER);
        c.gradient(x + 1, y + 1, w - 2, h - 2, 0xffffff, 0xeef5ff);
    }
    for &(x, y, w, h) in &l.lines {
        c.fill(x, y, w, h, 0xb7cbe6);
    }
    if images.is_empty() {
        c.text(PAD + ADD_W + 10, STRIP_H / 2, ABOUT, Font::Normal, ui::TEXT_SOFT);
    }
    for &(part, area) in l.parts.iter().rev() {
        let (x, y, w, h) = area;
        let over = hover == Some(part) && (pressed.is_none() || pressed == Some(part));
        let face = match () {
            _ if look.open == Some(part) || (part == Part::Blend && pressed == Some(part)) => Face::Open,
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
                let track = w - NUMBER_W;
                let filled = (track - 1) * look.opacity as i32 / 100;
                c.round_rect(left, top, filled.max(4) as f32, high, 2.0, 0xdcebfd, 0xaecff5);
                // The edge would cross the word.
                if filled > 14 + c.text_width("Opacity", Font::Normal) {
                    c.fill(x + filled, y + 1, 1, h - 2, ui::EDGE);
                }
                c.fill(x + track, y + 1, 1, h - 2, 0xc9d9ee);
                c.text(x + 9, middle, "Opacity", Font::Normal, ui::TEXT);
                let percent = format!("{}%", look.opacity);
                let left = x + track + 1 + (NUMBER_W - 1 - c.text_width(&percent, Font::Normal)) / 2;
                c.text(left, middle, &percent, Font::Normal, ui::TEXT);
            }
            Part::Images => {
                button(&mut c, area, face);
                if let Some(image) = look.selected.and_then(|i| images.get(i)) {
                    named(&mut c, image, (x + 4, y, w - 4 - 21, h));
                }
                icons::draw(&mut c, Icon::More, x + w - 20, icon_y, true);
            }
            Part::Image(i) => {
                if look.selected == Some(i) || over || hover == Some(Part::Remove(i)) {
                    let (fill, edge) = if look.selected == Some(i) { (0xffe2b0, 0xdcb679) } else { (0xfff6e4, 0xf0dcb8) };
                    let (left, top, wide, high) = (x as f32, y as f32 + 1.0, w as f32, h as f32 - 2.0);
                    c.round_rect(left, top, wide, high, 3.0, fill, fill);
                    c.round_frame(left, top, wide, high, 3.0, edge);
                }
                named(&mut c, &images[i], (x + 5, y, w - 5 - 32, h));
            }
            Part::Remove(i) => {
                if look.selected == Some(i) || over || hover == Some(Part::Image(i)) {
                    flat(&mut c, area, face);
                    icons::draw(&mut c, Icon::Delete, x + 5, icon_y, true);
                }
            }
            Part::Add if images.is_empty() => {
                button(&mut c, area, face);
                icons::draw(&mut c, Icon::AddPicture, x + 7, icon_y, true);
                c.text(x + 29, middle, "Add image...", Font::Normal, ui::TEXT);
            }
            Part::Actual | Part::Cover => {
                flat(&mut c, area, face);
                if let Some(&(_, icon, name)) = FITS.iter().find(|f| f.0 == part) {
                    icons::draw(&mut c, icon, x + 7, icon_y, true);
                    c.text(x + 31, middle, name, Font::Normal, ui::TEXT);
                }
            }
            Part::Add | Part::Move | Part::Position | Part::Align(_) => {
                flat(&mut c, area, face);
                let icon = match part {
                    Part::Add => Icon::AddPicture,
                    Part::Move => Icon::Move,
                    Part::Align(align) => ALIGNS.iter().find(|a| a.0 == align).map_or(Icon::AlignLeft, |a| a.1),
                    _ => Icon::Position,
                };
                icons::draw(&mut c, icon, x + if part == Part::Position { 6 } else { (w - 16) / 2 }, icon_y, true);
                if part == Part::Position {
                    icons::draw(&mut c, Icon::More, x + w - 18, icon_y, true);
                }
            }
        }
    }
    c
}

/// How a button looks.
#[derive(Clone, Copy, PartialEq)]
enum Face {
    Plain,
    Over,
    /// What it opens is open.
    Open,
    Down,
}

/// A button that has no frame until the mouse is on it, like the toolbar's.
fn flat(c: &mut Canvas, area: Area, face: Face) {
    if face != Face::Plain {
        button(c, area, face);
    }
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
    layout(mapper::reference_images().0.len(), OPEN.get())
}

fn render_now() -> Canvas {
    let (images, selected) = mapper::reference_images();
    let images: Vec<Image> = images.into_iter().map(|(name, image)| Image { name, image }).collect();
    let status = mapper::status();
    let look = Look { selected, opacity: status.reference_opacity.unwrap_or(50), blend: status.reference_blend, open: OPEN.get() };
    render(&images, &look, HOVER.get(), PRESSED.get())
}

static WINDOW: AtomicUsize = AtomicUsize::new(0);
static TIPS: AtomicUsize = AtomicUsize::new(0);
/// When the strip last closed, in GetTickCount's milliseconds.
static CLOSED: AtomicU32 = AtomicU32::new(0);

thread_local! {
    /// The part whose box is open: Images or Position.
    static OPEN: Cell<Option<Part>> = const { Cell::new(None) };
    /// What is under the mouse, and what the mouse holds down.
    static HOVER: Cell<Option<Part>> = const { Cell::new(None) };
    static PRESSED: Cell<Option<Part>> = const { Cell::new(None) };
    static TRACKING: Cell<bool> = const { Cell::new(false) };
}

pub unsafe fn install() {
    register(CLASS_NAME, 0, window_proc);
}

/// True when the press that the caller handles closed the strip.
pub fn just_closed() -> bool {
    unsafe { GetTickCount() }.wrapping_sub(CLOSED.load(Relaxed)) < 200
}

/// Opens the strip for the main window `frame` with its top left corner at
/// `corner` on the screen, or farther left if it is too wide for `frame`.
pub unsafe fn open(frame: HWND, corner: POINT) {
    close();
    for state in [&OPEN, &HOVER, &PRESSED] {
        state.set(None);
    }
    TRACKING.set(false);
    let (width, height) = layout_now().size();
    let mut over = RECT::default();
    GetWindowRect(frame, &mut over);
    let x = corner.x.min(over.right - width - 10).max(over.left);
    let window = CreateWindowExW(0, wide(CLASS_NAME).as_ptr(), core::ptr::null(), WS_POPUP, x, corner.y, width, height, frame, core::ptr::null_mut(), crate::self_module(), core::ptr::null());
    WINDOW.store(window as usize, Relaxed);
    arrange(window);
    ShowWindow(window, SW_SHOW);
}

/// Gives the window the shape of the strip and its box, and its parts their
/// tooltips.
unsafe fn arrange(hwnd: HWND) {
    let l = layout_now();
    let (width, height) = l.size();
    let shape = CreateRectRgn(0, 0, 0, 0);
    for &(x, y, w, h) in &l.boxes {
        let part = CreateRectRgn(x, y, x + w, y + h);
        CombineRgn(shape, shape, part, RGN_OR);
        DeleteObject(part);
    }
    // The window owns the shape from here on.
    SetWindowRgn(hwnd, shape, 0);
    SetWindowPos(hwnd, core::ptr::null_mut(), 0, 0, width, height, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
    InvalidateRect(hwnd, core::ptr::null(), 0);
    let tips = TIPS.swap(0, Relaxed) as HWND;
    if !tips.is_null() {
        DestroyWindow(tips);
    }
    let (images, selected) = mapper::reference_images();
    let name = selected.and_then(|i| images.get(i)).map(|i| i.0.clone()).unwrap_or_default();
    let tip = |part: Part| match part {
        Part::Images => format!("{name}\nChoose or remove an image"),
        Part::Image(i) => images[i].0.clone(),
        // Without images the button has its name in it.
        Part::Add if !images.is_empty() => "Add image...".into(),
        Part::Blend => "Blend mode".into(),
        Part::Position => "Position\nAlign with the map, original size, cover map".into(),
        Part::Align(align) => ALIGNS.iter().find(|a| a.0 == align).map(|a| a.2.to_string()).unwrap_or_default(),
        Part::Actual => "Its own size, at the map's top left corner".into(),
        Part::Cover => "Large enough to cover the map, keeping its shape".into(),
        Part::Move => "Move or resize\nDrag the image or one of its corners".into(),
        Part::Remove(_) => "Remove".into(),
        _ => String::new(),
    };
    let texts: Vec<(RECT, String)> = l.parts.iter().map(|&(part, (x, y, w, h))| (RECT { left: x, top: y, right: x + w, bottom: y + h }, tip(part))).filter(|t| !t.1.is_empty()).collect();
    let areas: Vec<(RECT, &str)> = texts.iter().map(|(area, text)| (*area, text.as_str())).collect();
    TIPS.store(add_tips(hwnd, &areas) as usize, Relaxed);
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
            // The main window looks active while the strip is open.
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
        WM_KEYDOWN if wparam == VK_ESCAPE && OPEN.get().is_some() => {
            OPEN.set(None);
            arrange(hwnd);
        }
        WM_KEYDOWN if wparam == VK_ESCAPE => {
            close();
            mapper::focus_view();
        }
        WM_KEYDOWN if wparam == VK_DELETE => {
            if let Some(i) = mapper::reference_images().1 {
                run(hwnd, Part::Remove(i));
            }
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
                // What opens something does so on the press, like a menu, and
                // the same button closes it.
                Some(Part::Images | Part::Position) => {
                    OPEN.set(if OPEN.get() == part { None } else { part });
                    arrange(hwnd);
                }
                Some(Part::Blend) => {
                    if OPEN.take().is_some() {
                        arrange(hwnd);
                    }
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
            // The mouse is no longer the strip's, as when the user goes to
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
        // The list stays open, to go from one image to the next.
        Part::Image(i) => mapper::choose_reference(i),
        Part::Remove(i) => mapper::remove_reference(i),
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
        Part::Images | Part::Position | Part::Blend | Part::Opacity => {}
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
        for (images, open) in [(0, None), (1, None), (3, Some(Part::Images)), (3, Some(Part::Position))] {
            let l = layout(images, open);
            for &(part, (x, y, w, h)) in &l.parts {
                let inside = |b: &Area| x >= b.0 && y >= b.1 && x + w <= b.0 + b.2 && y + h <= b.1 + b.3;
                assert!(l.boxes.iter().any(inside), "{part:?} is outside");
                assert_eq!(l.part_at(x + w / 2, y + h / 2), Some(part));
            }
        }
        assert_eq!(layout(0, None).parts.len(), 1);
        // The topmost image, which is the last one, comes first.
        assert_eq!(layout(3, Some(Part::Images)).part_at(50, STRIP_H + PAD + 3), Some(Part::Image(2)));
    }

    #[test]
    fn the_strip_does_not_grow_with_the_images() {
        assert_eq!(layout(1, None).size(), layout(9, None).size());
        assert_eq!(layout(9, None).size().1, STRIP_H);
    }

    #[test]
    fn the_opacity_goes_from_end_to_end() {
        let bar = (100, 0, 101 + NUMBER_W, 22);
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
        let look = |selected, opacity, blend, open| Look { selected, opacity, blend, open };
        let three = images(&["village.png", "a picture with a name that is much too long for the row.jpg", "sketch.bmp"]);
        render(&[], &look(None, 50, Blend::Normal, None), None, None).save("target/panel0.png");
        render(&three[..1], &look(Some(0), 50, Blend::Multiply, None), Some(Part::Move), None).save("target/panel1.png");
        render(&three, &look(Some(1), 80, Blend::Normal, Some(Part::Images)), Some(Part::Image(0)), None).save("target/panel2.png");
        render(&three, &look(Some(1), 100, Blend::Overlay, Some(Part::Position)), Some(Part::Align(Align::Middle)), None).save("target/panel3.png");
    }
}
