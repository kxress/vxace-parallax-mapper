// The panel under the toolbar's Reference button: the map's reference images, and
// how the selected one shows. It closes when the user clicks anywhere else.

use crate::fog_image::FogImage;
use crate::icons::{self, Icon};
use crate::mapper::{self, Tool};
use crate::references::{Blend, OPACITY};
use crate::sys::*;
use crate::toolbar;
use crate::ui::{self, register, Canvas, Font};
use std::cell::Cell;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering::Relaxed};
use std::sync::Arc;

const CLASS_NAME: &str = "VxAceParallaxMapperReferences";
const WIDTH: i32 = 346;
const PAD: i32 = 10;
const INNER: i32 = WIDTH - 2 * PAD;
/// The height of an image's row, and the size of its small picture.
const ROW: i32 = 42;
const THUMB: (i32, i32) = (50, 34);
const BUTTON_H: i32 = 26;
const SLIDER_LEFT: i32 = PAD + 58;
const SLIDER_W: i32 = WIDTH - PAD - 42 - SLIDER_LEFT;
const BUTTONS: [(Part, Icon, &str, i32); 3] =
    [(Part::Actual, Icon::Actual, "Original size", 106), (Part::Cover, Icon::Cover, "Cover map", 92), (Part::Move, Icon::Move, "Move or resize", 116)];
/// Each of the blending modes, which are side by side under the slider.
const BLEND_W: i32 = 64;
const BLEND_H: i32 = 24;
const ADD_W: i32 = 112;
const ABOUT: [&str; 2] = ["An image over the map to trace.", "Only the editor shows it, never the game."];

/// What the mouse can click.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Part {
    Image(usize),
    Remove(usize),
    Opacity,
    Blend(Blend),
    Actual,
    Cover,
    Move,
    Add,
}

/// Left, top, width and height.
type Area = (i32, i32, i32, i32);

/// Where everything goes with `images` images, and the panel's height. A
/// part that is over another comes before it.
fn layout(images: usize) -> (Vec<(Part, Area)>, i32) {
    let mut parts = Vec::new();
    let mut y = PAD;
    if images == 0 {
        y += 20 * ABOUT.len() as i32 + 6;
    } else {
        for i in 0..images {
            parts.push((Part::Remove(i), (WIDTH - PAD - 28, y + (ROW - 24) / 2, 24, 24)));
            parts.push((Part::Image(i), (PAD, y, INNER, ROW)));
            y += ROW;
        }
        y += 8;
        parts.push((Part::Opacity, (SLIDER_LEFT, y, SLIDER_W, 22)));
        y += 22 + 6;
        for (i, blend) in Blend::ALL.into_iter().enumerate() {
            parts.push((Part::Blend(blend), (SLIDER_LEFT + i as i32 * (BLEND_W + 4), y, BLEND_W, BLEND_H)));
        }
        y += BLEND_H + 10;
        let mut x = PAD;
        for (part, _, _, w) in BUTTONS {
            parts.push((part, (x, y, w, BUTTON_H)));
            x += w + 6;
        }
        // A line goes in the middle of this space.
        y += BUTTON_H + 17;
    }
    parts.push((Part::Add, (PAD, y, ADD_W, BUTTON_H)));
    (parts, y + BUTTON_H + PAD)
}

fn part_at(images: usize, x: i32, y: i32) -> Option<Part> {
    let inside = |(left, top, w, h): Area| (left..left + w).contains(&x) && (top..top + h).contains(&y);
    layout(images).0.into_iter().find(|&(_, area)| inside(area)).map(|(part, _)| part)
}

/// The opacity in percent that the slider has with the mouse at `x`.
fn opacity_at(x: i32) -> u8 {
    let part = ((x - SLIDER_LEFT - 6) as f32 / (SLIDER_W - 12) as f32).clamp(0.0, 1.0);
    let (low, high) = (*OPACITY.start() as f32, *OPACITY.end() as f32);
    // In steps of 5, which are easy to find again.
    ((low + (high - low) * part) / 5.0).round() as u8 * 5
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

fn render(images: &[Image], selected: Option<usize>, (opacity, blend): (u8, Blend), hover: Option<Part>, pressed: Option<Part>) -> Canvas {
    let (parts, height) = layout(images.len());
    let mut c = Canvas::new(WIDTH, height);
    c.fill(0, 0, WIDTH, height, ui::BORDER);
    c.gradient(1, 1, WIDTH - 2, height - 2, 0xffffff, 0xeef5ff);
    if images.is_empty() {
        for (line, y) in ABOUT.iter().zip([PAD + 9, PAD + 29]) {
            c.text(PAD, y, line, Font::Normal, ui::TEXT);
        }
    }
    for (part, (x, y, w, h)) in parts.into_iter().rev() {
        let over = hover == Some(part) && (pressed.is_none() || pressed == Some(part));
        let (left, top, wide, high) = (x as f32, y as f32, w as f32, h as f32);
        match part {
            Part::Image(i) => {
                // One image needs no choice.
                if images.len() > 1 && (selected == Some(i) || over) {
                    let (fill, edge) = if selected == Some(i) { (0xffe6be, 0xdcb679) } else { (0xfff6e4, 0xf0dcb8) };
                    c.round_rect(left, top, wide, high, 3.0, fill, fill);
                    c.round_frame(left, top, wide, high, 3.0, edge);
                }
                let text_x = x + THUMB.0 + 14;
                if let Some(image) = &images[i].image {
                    thumbnail(&mut c, image, (x + 5, y + (ROW - THUMB.1) / 2, THUMB.0, THUMB.1));
                }
                let name = ui::fit(&images[i].name, x + w - 34 - text_x, |t| c.text_width(t, Font::Normal));
                c.text(text_x, y + h / 2, &name, Font::Normal, if images[i].image.is_some() { ui::TEXT } else { ui::TEXT_OFF });
            }
            Part::Remove(_) => {
                if over {
                    c.round_rect(left, top, wide, high, 3.0, 0xfff4dc, 0xffe3ab);
                    c.round_frame(left, top, wide, high, 3.0, 0xdcb679);
                }
                icons::draw(&mut c, Icon::Delete, x + 4, y + 4, true);
            }
            Part::Opacity => {
                let middle = y + h / 2;
                c.text(PAD, middle, "Opacity", Font::Normal, ui::TEXT_SOFT);
                let (low, high) = (*OPACITY.start() as f32, *OPACITY.end() as f32);
                c.slider(x, middle, w, (opacity as f32 - low) / (high - low), true);
                c.text(x + w + 8, middle, &format!("{opacity}%"), Font::Normal, ui::TEXT);
            }
            Part::Blend(mode) => {
                button(&mut c, (left, top, wide, high), over, over && pressed == Some(part) || mode == blend);
                if mode == Blend::ALL[0] {
                    c.text(PAD, y + h / 2, "Blend", Font::Normal, ui::TEXT_SOFT);
                }
                let name = mode.name();
                c.text(x + (w - c.text_width(name, Font::Normal)) / 2, y + h / 2, name, Font::Normal, ui::TEXT);
            }
            Part::Add | Part::Actual | Part::Cover | Part::Move => {
                button(&mut c, (left, top, wide, high), over, over && pressed == Some(part));
                let (icon, label) = BUTTONS.iter().find(|b| b.0 == part).map_or((Icon::AddPicture, "Add image..."), |b| (b.1, b.2));
                icons::draw(&mut c, icon, x + 6, y + 5, true);
                c.text(x + 26, y + h / 2, label, Font::Normal, ui::TEXT);
                if part == Part::Add && !images.is_empty() {
                    c.fill(PAD, y - 9, INNER, 1, 0xc9d9ee);
                }
            }
        }
    }
    c
}

fn button(c: &mut Canvas, (x, y, w, h): (f32, f32, f32, f32), over: bool, down: bool) {
    let (from, to, edge) = match (over, down) {
        (_, true) => (0xf9a94a, 0xfdc57f, 0xb06f27),
        (true, false) => (0xfff4dc, 0xffe3ab, 0xdcb679),
        _ => (0xffffff, 0xe8f0fc, 0x9db9de),
    };
    c.round_rect(x, y, w, h, 3.0, from, to);
    c.round_frame(x, y, w, h, 3.0, edge);
}

fn render_now() -> Canvas {
    let (images, selected) = mapper::reference_images();
    let images: Vec<Image> = images.into_iter().map(|(name, image)| Image { name, image }).collect();
    let status = mapper::status();
    render(&images, selected, (status.reference_opacity.unwrap_or(50), status.reference_blend), HOVER.get(), PRESSED.get())
}

static WINDOW: AtomicUsize = AtomicUsize::new(0);
/// When the panel last closed, in GetTickCount's milliseconds.
static CLOSED: AtomicU32 = AtomicU32::new(0);

thread_local! {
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
    let height = layout(mapper::reference_images().0.len()).1;
    let mut over = RECT::default();
    GetWindowRect(frame, &mut over);
    let x = corner.x.min(over.right - WIDTH - 10).max(over.left);
    for state in [&HOVER, &PRESSED] {
        state.set(None);
    }
    TRACKING.set(false);
    let window = CreateWindowExW(0, wide(CLASS_NAME).as_ptr(), core::ptr::null(), WS_POPUP | WS_VISIBLE, x, corner.y, WIDTH, height, frame, core::ptr::null_mut(), crate::self_module(), core::ptr::null());
    WINDOW.store(window as usize, Relaxed);
}

unsafe fn close() {
    let window = WINDOW.swap(0, Relaxed) as HWND;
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
    let images = || mapper::reference_images().0.len();
    let fade = |first: bool| {
        mapper::set_reference_opacity(opacity_at(x), first);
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
        WM_MOUSEMOVE => {
            if !TRACKING.replace(true) {
                let mut track = TRACKMOUSEEVENT { size: core::mem::size_of::<TRACKMOUSEEVENT>() as u32, flags: TME_LEAVE, hwnd, hover_time: 0 };
                TrackMouseEvent(&mut track);
            }
            set(&HOVER, part_at(images(), x, y));
            if PRESSED.get() == Some(Part::Opacity) {
                fade(false);
            }
        }
        WM_MOUSELEAVE => {
            TRACKING.set(false);
            set(&HOVER, None);
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            let part = part_at(images(), x, y);
            if part.is_some() {
                SetCapture(hwnd);
            }
            set(&HOVER, part);
            set(&PRESSED, part);
            if part == Some(Part::Opacity) {
                fade(true);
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
                Some(part) if part_at(images(), x, y) == Some(part) => run(hwnd, part),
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
        Part::Remove(i) => mapper::remove_reference(i),
        Part::Blend(blend) => mapper::set_reference_blend(blend),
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
        Part::Opacity => {}
    }
    if IsWindow(hwnd) != 0 {
        SetWindowPos(hwnd, core::ptr::null_mut(), 0, 0, WIDTH, layout(mapper::reference_images().0.len()).1, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
        InvalidateRect(hwnd, core::ptr::null(), 0);
    }
    toolbar::update();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fog_image::Pixels;

    #[test]
    fn every_part_is_where_the_mouse_finds_it() {
        for images in [0, 1, 3] {
            let (parts, height) = layout(images);
            for &(part, (x, y, w, h)) in &parts {
                assert!(x >= 0 && y >= 0 && x + w <= WIDTH && y + h <= height, "{part:?} is outside");
                assert_eq!(part_at(images, x + w / 2, y + h / 2), Some(part));
            }
        }
        assert_eq!(layout(0).0.len(), 1);
    }

    #[test]
    fn the_slider_goes_from_end_to_end() {
        assert_eq!((opacity_at(0), opacity_at(WIDTH)), (*OPACITY.start(), *OPACITY.end()));
        assert_eq!(opacity_at(SLIDER_LEFT + SLIDER_W / 2) % 5, 0);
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
        render(&[], None, (50, Blend::Normal), None, None).save("target/panel0.png");
        render(&images(&["village.png"]), Some(0), (50, Blend::Multiply), Some(Part::Blend(Blend::Screen)), None).save("target/panel1.png");
        render(&images(&["village.png", "a picture with a name that is much too long for the row.jpg", "sketch.bmp"]), Some(1), (80, Blend::Normal), Some(Part::Remove(2)), None).save("target/panel3.png");
    }
}
