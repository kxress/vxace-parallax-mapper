// This DLL's own windows: their classes and tooltips, and what they draw,
// which is shapes with smooth edges, text, the icons and the keys of
// shortcuts, in the colors of the editor's toolbars.

use crate::fog_image::Pixels;
use crate::sys::*;
use std::cell::RefCell;
use std::sync::OnceLock;

/// Colors, as 0xRRGGBB.
pub const TEXT: u32 = 0x1e395b;
pub const TEXT_SOFT: u32 = 0x5b7494;
pub const TEXT_OFF: u32 = 0x9aabc0;
pub const BORDER: u32 = 0x7f9dc4;
pub const INK: u32 = 0x27486f;
pub const BLUE: u32 = 0x5b9bdf;
pub const BLUE_LIGHT: u32 = 0xa9cdf4;
pub const ORANGE: u32 = 0xef8b34;
pub const RED: u32 = 0xd23a2a;
pub const GREEN: u32 = 0x3f9c4a;

#[derive(Clone, Copy, PartialEq)]
pub enum Font {
    Normal,
    Bold,
    Title,
}

/// Fonts are made once and kept for the editor's lifetime.
fn font(font: Font) -> HGDIOBJ {
    thread_local! {
        static FONTS: RefCell<[usize; 3]> = const { RefCell::new([0; 3]) };
    }
    FONTS.with(|fonts| {
        let slot = &mut fonts.borrow_mut()[font as usize];
        if *slot == 0 {
            let (height, weight) = [(-12, 400), (-12, 600), (-15, 600)][font as usize];
            let face = wide("Segoe UI");
            *slot = unsafe { CreateFontW(height, 0, 0, 0, weight, 0, 0, 0, DEFAULT_CHARSET, 0, 0, CLEARTYPE_QUALITY, 0, face.as_ptr()) } as usize;
        }
        *slot as HGDIOBJ
    })
}

/// Registers a window class of this DLL's.
pub unsafe fn register(name: &str, proc: WNDPROC) -> bool {
    let wide_name = wide(name);
    let class = WNDCLASSW {
        style: 0,
        wnd_proc: proc,
        cls_extra: 0,
        wnd_extra: 0,
        instance: crate::self_module(),
        icon: core::ptr::null_mut(),
        cursor: LoadCursorW(core::ptr::null_mut(), IDC_ARROW as *const u16),
        background: core::ptr::null_mut(),
        menu_name: core::ptr::null(),
        class_name: wide_name.as_ptr(),
    };
    let done = RegisterClassW(&class) != 0;
    if !done {
        crate::log!("could not register the window class {name}");
    }
    done
}

/// Shows each text of `areas` as a tooltip over its part of `window`.
/// Returns the tooltips' window, or null.
pub unsafe fn add_tips(window: HWND, areas: &[(RECT, &str)]) -> HWND {
    let init = INITCOMMONCONTROLSEX { size: core::mem::size_of::<INITCOMMONCONTROLSEX>() as u32, icc: ICC_BAR_CLASSES };
    InitCommonControlsEx(&init);
    let tips = CreateWindowExW(
        WS_EX_TOPMOST,
        wide("tooltips_class32").as_ptr(),
        core::ptr::null(),
        WS_POPUP | TTS_ALWAYSTIP | TTS_NOPREFIX,
        CW_USEDEFAULT,
        CW_USEDEFAULT,
        CW_USEDEFAULT,
        CW_USEDEFAULT,
        window,
        core::ptr::null_mut(),
        crate::self_module(),
        core::ptr::null(),
    );
    if tips.is_null() {
        return tips;
    }
    // A width, however large, lets a tooltip have more than one line.
    SendMessageW(tips, TTM_SETMAXTIPWIDTH, 0, 420);
    for (i, &(rect, tip)) in areas.iter().enumerate() {
        // The tooltip control keeps its own copy of the text.
        let text = wide(tip);
        let info = TOOLINFOW {
            size: core::mem::size_of::<TOOLINFOW>() as u32,
            flags: TTF_SUBCLASS,
            hwnd: window,
            id: i,
            rect,
            instance: core::ptr::null_mut(),
            text: text.as_ptr(),
        };
        SendMessageW(tips, TTM_ADDTOOLW, 0, &info as *const TOOLINFOW as isize);
    }
    tips
}

/// Moves the tooltips `tips` of `window` to `areas`, in the order they were
/// added.
pub unsafe fn move_tips(tips: HWND, window: HWND, areas: &[(RECT, &str)]) {
    for (id, &(rect, _)) in areas.iter().enumerate() {
        let info = TOOLINFOW {
            size: core::mem::size_of::<TOOLINFOW>() as u32,
            flags: TTF_SUBCLASS,
            hwnd: window,
            id,
            rect,
            instance: core::ptr::null_mut(),
            text: core::ptr::null(),
        };
        SendMessageW(tips, TTM_NEWTOOLRECTW, 0, &info as *const TOOLINFOW as isize);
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

/// An image in memory that both this code and GDI's text draw on.
pub struct Canvas {
    pub width: i32,
    pub height: i32,
    dc: HDC,
    bitmap: HGDIOBJ,
    old: HGDIOBJ,
    pixels: *mut u32,
}

impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}

impl Canvas {
    pub fn new(width: i32, height: i32) -> Canvas {
        let (width, height) = (width.max(1), height.max(1));
        let mut bits = core::ptr::null_mut();
        unsafe {
            let dc = CreateCompatibleDC(core::ptr::null_mut());
            let header = BITMAPINFOHEADER::top_down(width, height);
            let bitmap = CreateDIBSection(dc, &header, DIB_RGB_COLORS, &mut bits, core::ptr::null_mut(), 0);
            let old = SelectObject(dc, bitmap);
            SetBkMode(dc, TRANSPARENT);
            Canvas { width, height, dc, bitmap, old, pixels: bits as *mut u32 }
        }
    }

    /// A canvas with the opaque image `pixels`.
    pub fn from_pixels(pixels: &Pixels) -> Canvas {
        let mut canvas = Canvas::new(pixels.width as i32, pixels.height as i32);
        for (i, &p) in pixels.data.iter().enumerate() {
            canvas.put((i % pixels.width) as i32, (i / pixels.width) as i32, p & 0xff_ffff);
        }
        canvas
    }

    /// Copies the canvas to the top left corner of `dc`.
    pub unsafe fn show(&self, dc: HDC) {
        BitBlt(dc, 0, 0, self.width, self.height, self.dc, 0, 0, SRCCOPY);
    }

    fn pixel(&mut self, x: i32, y: i32) -> Option<&mut u32> {
        let inside = (0..self.width).contains(&x) && (0..self.height).contains(&y) && !self.pixels.is_null();
        // Inside the bitmap, which lives as long as the canvas.
        inside.then(|| unsafe { &mut *self.pixels.add((y * self.width + x) as usize) })
    }

    pub fn put(&mut self, x: i32, y: i32, color: u32) {
        if let Some(p) = self.pixel(x, y) {
            *p = color;
        }
    }

    /// Fills rows from color `top` to color `bottom`.
    pub fn gradient(&mut self, x: i32, y: i32, w: i32, h: i32, top: u32, bottom: u32) {
        for row in 0..h {
            let color = mix(top, bottom, row as f32 / (h - 1).max(1) as f32);
            for col in 0..w {
                self.put(x + col, y + row, color);
            }
        }
    }

    pub fn fill(&mut self, x: i32, y: i32, w: i32, h: i32, color: u32) {
        self.gradient(x, y, w, h, color, color);
    }

    /// Fills the shape whose signed distance is `distance`, in the pixels
    /// from (`x`, `y`) to (`right`, `bottom`), with smooth edges.
    fn shape(&mut self, (x, y, right, bottom): (f32, f32, f32, f32), color: impl Fn(f32) -> u32, alpha: f32, distance: impl Fn(f32, f32) -> f32) {
        for py in (y - 1.0).floor() as i32..=(bottom + 1.0).ceil() as i32 {
            for px in (x - 1.0).floor() as i32..=(right + 1.0).ceil() as i32 {
                let cover = (0.5 - distance(px as f32 + 0.5, py as f32 + 0.5)).clamp(0.0, 1.0) * alpha;
                if cover > 0.0 {
                    if let Some(p) = self.pixel(px, py) {
                        *p = mix(*p, color(py as f32), cover);
                    }
                }
            }
        }
    }

    /// A rectangle with corners of radius `r`, filled from `top` to
    /// `bottom`.
    pub fn round_rect(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, top: u32, bottom: u32) {
        self.shape((x, y, x + w, y + h), |py| mix(top, bottom, ((py - y) / h).clamp(0.0, 1.0)), 1.0, |px, py| round_distance(px, py, x, y, w, h, r));
    }

    pub fn round_frame(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, color: u32) {
        self.shape((x, y, x + w, y + h), |_| color, 1.0, |px, py| (round_distance(px, py, x + 0.5, y + 0.5, w - 1.0, h - 1.0, r)).abs() - 0.5);
    }

    /// A slider `w` pixels wide with its left at `x`, at `part` of its way.
    pub fn slider(&mut self, x: i32, middle: i32, w: i32, part: f32, on: bool) {
        let (x, middle, w) = (x as f32, middle as f32, w as f32);
        let knob = x + 6.0 + (w - 12.0) * part;
        let (fill, edge) = if on { (BLUE, INK) } else { (0xc3cfdd, TEXT_OFF) };
        self.round_rect(x, middle - 2.0, w, 4.0, 2.0, 0xb3c6de, 0xcddbec);
        self.round_rect(x, middle - 2.0, knob - x, 4.0, 2.0, fill, fill);
        self.round_rect(knob - 6.0, middle - 7.0, 12.0, 14.0, 4.0, edge, edge);
        self.round_rect(knob - 5.0, middle - 6.0, 10.0, 12.0, 3.0, 0xffffff, 0xdfe9f6);
    }

    pub fn text_width(&self, text: &str, which: Font) -> i32 {
        let text: Vec<u16> = text.encode_utf16().collect();
        let mut size = POINT::default();
        unsafe {
            SelectObject(self.dc, font(which));
            GetTextExtentPoint32W(self.dc, text.as_ptr(), text.len() as i32, &mut size);
        }
        size.x
    }

    /// Writes `text` with its left at `x`, centered on row `middle`. Returns
    /// where it ends.
    pub fn text(&mut self, x: i32, middle: i32, text: &str, which: Font, color: u32) -> i32 {
        let wide: Vec<u16> = text.encode_utf16().collect();
        let height = if which == Font::Title { 20 } else { 15 };
        unsafe {
            SelectObject(self.dc, font(which));
            SetTextColor(self.dc, color >> 16 & 0xff | color & 0xff00 | (color & 0xff) << 16);
            TextOutW(self.dc, x, middle - (height + 1) / 2, wide.as_ptr(), wide.len() as i32);
            GdiFlush();
        }
        x + self.text_width(text, which)
    }

    /// Writes `text`, where [Ctrl+G] is drawn as the keys Ctrl and G.
    /// Returns where it ends.
    pub fn rich_text(&mut self, x: i32, middle: i32, text: &str, color: u32) -> i32 {
        let mut at = x;
        for part in rich_parts(text) {
            at = match part {
                Part::Text(t) => self.text(at, middle, t, Font::Normal, color),
                Part::Key(k) => self.key(at, middle, k) + KEY_GAP,
                Part::Plus => self.text(at - KEY_GAP + 1, middle, "+", Font::Normal, TEXT_SOFT) + 1,
            };
        }
        at
    }

    /// Draws `key` as a key of a keyboard.
    fn key(&mut self, x: i32, middle: i32, key: &str) -> i32 {
        let w = self.text_width(key, Font::Normal) + KEY_PAD * 2;
        let (left, top) = (x as f32, middle as f32 - 8.0);
        self.round_rect(left, top + 1.0, w as f32, 16.0, 3.0, BORDER, BORDER);
        self.round_rect(left, top, w as f32, 16.0, 3.0, BORDER, BORDER);
        self.round_rect(left + 1.0, top + 1.0, w as f32 - 2.0, 14.0, 2.0, 0xffffff, 0xeaf1fa);
        self.text(x + KEY_PAD, middle, key, Font::Normal, TEXT);
        x + w
    }
}

const KEY_PAD: i32 = 5;
const KEY_GAP: i32 = 3;

#[derive(Debug, PartialEq)]
enum Part<'a> {
    Text(&'a str),
    Key(&'a str),
    Plus,
}

fn rich_parts(text: &str) -> Vec<Part<'_>> {
    let mut parts = Vec::new();
    let mut rest = text;
    while let Some((before, (keys, after))) = rest.split_once('[').and_then(|(b, r)| Some((b, r.split_once(']')?))) {
        if !before.is_empty() {
            parts.push(Part::Text(before));
        }
        for (i, key) in keys.split('+').enumerate() {
            if i > 0 {
                parts.push(Part::Plus);
            }
            parts.push(Part::Key(key));
        }
        rest = after;
    }
    if !rest.is_empty() {
        parts.push(Part::Text(rest));
    }
    parts
}

/// The color `part` of the way from `a` to `b`.
pub fn mix(a: u32, b: u32, part: f32) -> u32 {
    let channel = |shift: u32| {
        let (a, b) = ((a >> shift & 0xff) as f32, (b >> shift & 0xff) as f32);
        ((a + (b - a) * part).round() as u32) << shift
    };
    channel(16) | channel(8) | channel(0)
}

fn round_distance(px: f32, py: f32, x: f32, y: f32, w: f32, h: f32, r: f32) -> f32 {
    let (dx, dy) = ((px - x - w / 2.0).abs() - w / 2.0 + r, (py - y - h / 2.0).abs() - h / 2.0 + r);
    dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - r
}

fn line_distance(px: f32, py: f32, (ax, ay): (f32, f32), (bx, by): (f32, f32)) -> f32 {
    let (dx, dy) = (bx - ax, by - ay);
    let along = (((px - ax) * dx + (py - ay) * dy) / (dx * dx + dy * dy).max(1e-6)).clamp(0.0, 1.0);
    (px - ax - dx * along).hypot(py - ay - dy * along)
}

fn polygon_distance(px: f32, py: f32, points: &[(f32, f32)]) -> f32 {
    let mut distance = f32::MAX;
    let mut inside = false;
    for (i, &a) in points.iter().enumerate() {
        let b = points[(i + 1) % points.len()];
        distance = distance.min(line_distance(px, py, a, b));
        if (a.1 > py) != (b.1 > py) && px < a.0 + (py - a.1) * (b.0 - a.0) / (b.1 - a.1) {
            inside = !inside;
        }
    }
    if inside { -distance } else { distance }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Icon {
    Paint,
    Place,
    Select,
    Lasso,
    Grid,
    Redo,
    Group,
    Ungroup,
    Delete,
    Below,
    Above,
    Blocked,
    More,
    Picture,
    AddPicture,
    Cover,
    Actual,
    Move,
    Done,
}

/// Draws on a square of 16 by 16 at (`x`, `y`).
struct Pen<'a> {
    canvas: &'a mut Canvas,
    x: f32,
    y: f32,
    alpha: f32,
}

type Point = (f32, f32);

impl Pen<'_> {
    fn at(&self, (x, y): Point) -> Point {
        (self.x + x, self.y + y)
    }

    fn line(&mut self, points: &[Point], width: f32, color: u32) {
        let points: Vec<Point> = points.iter().map(|&p| self.at(p)).collect();
        let bounds = bounds(&points, width);
        // One shape for the whole line, so that its joints do not show.
        let distance = |px, py| points.windows(2).map(|w| line_distance(px, py, w[0], w[1])).fold(f32::MAX, f32::min) - width / 2.0;
        self.canvas.shape(bounds, |_| color, self.alpha, distance);
    }

    fn polygon(&mut self, points: &[Point], fill: u32, edge: u32) {
        let points: Vec<Point> = points.iter().map(|&p| self.at(p)).collect();
        self.canvas.shape(bounds(&points, 1.0), |_| fill, self.alpha, |px, py| polygon_distance(px, py, &points));
        self.canvas.shape(bounds(&points, 1.0), |_| edge, self.alpha, |px, py| polygon_distance(px, py, &points).abs() - 0.55);
    }

    fn square(&mut self, x: f32, y: f32, size: f32, fill: u32, edge: u32) {
        self.polygon(&[(x, y), (x + size, y), (x + size, y + size), (x, y + size)], fill, edge);
    }

    fn circle(&mut self, center: Point, r: f32, color: u32) {
        let (cx, cy) = self.at(center);
        self.canvas.shape((cx - r, cy - r, cx + r, cy + r), |_| color, self.alpha, |px, py| (px - cx).hypot(py - cy) - r);
    }

    fn arc(&mut self, center: Point, (rx, ry): Point, from: f32, to: f32, width: f32, color: u32) {
        let steps = 24;
        let angle = |i: i32| (from + (to - from) * i as f32 / steps as f32).to_radians();
        let points: Vec<Point> = (0..=steps).map(|i| (center.0 + rx * angle(i).cos(), center.1 + ry * angle(i).sin())).collect();
        self.line(&points, width, color);
    }

    /// The two stacked layers, with one or none of them lit.
    fn layers(&mut self, lit: Icon) {
        for (layer, y) in [(Icon::Below, 10.3), (Icon::Above, 5.4)] {
            let (fill, edge) = if layer == lit { (BLUE, INK) } else { (0xf1f5fb, 0x8796ab) };
            self.polygon(&[(1.4, y), (8.0, y - 3.7), (14.6, y), (8.0, y + 3.7)], fill, edge);
        }
    }

    fn forward_arrow(&mut self) {
        let m = |(x, y): Point| (16.0 - x, y);
        let arc: Vec<Point> = (0..=20).map(|i| (-90.0 + 200.0 * i as f32 / 20.0_f32).to_radians()).map(|a: f32| m((8.6 + 4.2 * a.cos(), 8.8 + 3.8 * a.sin()))).collect();
        self.line(&arc, 1.9, INK);
        self.line(&[m((8.6, 5.0)), m((4.6, 5.0))], 1.9, INK);
        self.polygon(&[m((5.6, 1.6)), m((1.6, 5.0)), m((5.6, 8.4))], INK, INK);
    }
}

fn bounds(points: &[Point], width: f32) -> (f32, f32, f32, f32) {
    let min = |f: fn(&Point) -> f32| points.iter().map(f).fold(f32::MAX, f32::min) - width;
    let max = |f: fn(&Point) -> f32| points.iter().map(f).fold(f32::MIN, f32::max) + width;
    (min(|p| p.0), min(|p| p.1), max(|p| p.0), max(|p| p.1))
}

/// The side of the editor's toolbar icons.
const NATIVE: usize = 16;
/// The file with the editor's images, the number of the one with the
/// toolbar's icons side by side, and the place of Undo in it.
const IMAGES: &str = "RPGVXAceENU.dll";
const TOOLBAR_IMAGE: usize = 5002;
const UNDO_ICON: usize = 7;

/// The editor's Undo icon, as rows of 0xAARRGGBB, or None when it is not
/// there.
unsafe fn native_undo_icon() -> Option<Vec<u32>> {
    let bitmap = LoadImageW(GetModuleHandleW(wide(IMAGES).as_ptr()), TOOLBAR_IMAGE as *const u16, IMAGE_BITMAP, 0, 0, LR_CREATEDIBSECTION);
    let mut dib: DIBSECTION = core::mem::zeroed();
    let size = core::mem::size_of::<DIBSECTION>() as i32;
    if bitmap.is_null() || GetObjectW(bitmap, size, &mut dib as *mut _ as *mut _) != size {
        return None;
    }
    let (width, height) = (dib.bm.bm_width as usize, dib.bm.bm_height as usize);
    let fits = dib.bm.bm_bits_pixel == 32 && height == NATIVE && width >= (UNDO_ICON + 1) * NATIVE;
    let pixels = fits.then(|| {
        // Its rows go from the bottom up.
        let row = |y: usize| core::slice::from_raw_parts((dib.bm.bm_bits as *const u32).add((height - 1 - y) * width + UNDO_ICON * NATIVE), NATIVE);
        (0..NATIVE).flat_map(|y| row(y).to_vec()).collect()
    });
    DeleteObject(bitmap);
    pixels
}

/// `icon`, one of the editor's, facing the other way. Its shadow stays below
/// it on the right, like those of the others.
fn mirrored(icon: &[u32]) -> Vec<u32> {
    let solid = |x: usize, y: usize| icon[y * NATIVE + NATIVE - 1 - x] >> 24 == 0xff;
    let shadow = icon.iter().copied().find(|p| (1..0xff).contains(&(p >> 24))).unwrap_or(0);
    let pixel = |(x, y): (usize, usize)| match () {
        _ if solid(x, y) => icon[y * NATIVE + NATIVE - 1 - x],
        _ if x > 0 && y > 0 && solid(x - 1, y - 1) => shadow,
        _ => 0,
    };
    (0..NATIVE * NATIVE).map(|i| pixel((i % NATIVE, i / NATIVE))).collect()
}

/// Draws `icon` with its top left corner at (`x`, `y`), faint when `on` is
/// false.
pub fn icon(canvas: &mut Canvas, icon: Icon, x: i32, y: i32, on: bool) {
    static REDO: OnceLock<Option<Vec<u32>>> = OnceLock::new();
    if icon == Icon::Redo {
        if let Some(image) = REDO.get_or_init(|| unsafe { native_undo_icon() }.map(|undo| mirrored(&undo))) {
            for (i, &pixel) in image.iter().enumerate() {
                let alpha = (pixel >> 24) as f32 / 255.0 * if on { 1.0 } else { 0.5 };
                // The editor's own icons are a pixel lower than the others.
                if let Some(p) = canvas.pixel(x + (i % NATIVE) as i32, y + 1 + (i / NATIVE) as i32) {
                    *p = mix(*p, pixel & 0xff_ffff, alpha);
                }
            }
            return;
        }
    }
    let mut p = Pen { canvas, x: x as f32, y: y as f32, alpha: if on { 1.0 } else { 0.3 } };
    match icon {
        Icon::Paint => {
            p.polygon(&[(3.6, 9.4), (10.9, 2.1), (13.9, 5.1), (6.6, 12.4)], 0xf7c653, INK);
            p.polygon(&[(3.6, 9.4), (6.6, 12.4), (2.2, 13.8)], 0xfbe6c4, INK);
            p.line(&[(9.3, 3.7), (12.3, 6.7)], 1.0, INK);
        }
        Icon::Place => {
            p.square(1.6, 5.4, 9.0, BLUE_LIGHT, INK);
            p.line(&[(6.1, 5.9), (6.1, 13.9)], 0.9, BLUE);
            p.line(&[(2.1, 9.9), (10.1, 9.9)], 0.9, BLUE);
            p.circle((11.4, 4.6), 4.6, 0xffffff);
            p.circle((11.4, 4.6), 3.9, GREEN);
            p.line(&[(9.4, 4.6), (13.4, 4.6)], 1.5, 0xffffff);
            p.line(&[(11.4, 2.6), (11.4, 6.6)], 1.5, 0xffffff);
        }
        Icon::Select => p.polygon(&[(3.6, 1.6), (3.6, 12.8), (6.4, 10.3), (8.3, 14.4), (10.4, 13.4), (8.5, 9.5), (12.2, 9.2)], 0xffffff, INK),
        Icon::Lasso => {
            p.arc((8.3, 6.2), (6.0, 4.1), 0.0, 360.0, 1.7, 0xa8703a);
            p.arc((3.2, 11.9), (2.6, 2.6), -70.0, 60.0, 1.7, 0xa8703a);
            p.circle((5.3, 9.6), 1.6, 0x7d4f22);
        }
        Icon::Grid => {
            p.square(2.0, 2.0, 12.0, 0xf6f9fd, INK);
            p.square(6.0, 6.0, 4.0, ORANGE, ORANGE);
            for at in [6.0, 10.0] {
                p.line(&[(at, 2.0), (at, 14.0)], 0.9, INK);
                p.line(&[(2.0, at), (14.0, at)], 0.9, INK);
            }
        }
        Icon::Redo => p.forward_arrow(),
        Icon::Group | Icon::Ungroup => {
            let apart = if icon == Icon::Ungroup { 1.4 } else { 0.0 };
            p.square(3.6 - apart, 3.6 - apart, 5.6, BLUE_LIGHT, INK);
            p.square(6.8 + apart, 6.8 + apart, 5.6, 0xfbc48b, INK);
            if icon == Icon::Group {
                for (x, y, dx, dy) in [(0.9, 0.9, 1.0, 1.0), (15.1, 0.9, -1.0, 1.0), (0.9, 15.1, 1.0, -1.0), (15.1, 15.1, -1.0, -1.0)] {
                    p.line(&[(x + 3.0 * dx, y), (x, y), (x, y + 3.0 * dy)], 1.4, ORANGE);
                }
            }
        }
        Icon::Delete => {
            p.line(&[(3.6, 3.6), (12.4, 12.4)], 2.4, RED);
            p.line(&[(12.4, 3.6), (3.6, 12.4)], 2.4, RED);
        }
        Icon::Below | Icon::Above => p.layers(icon),
        Icon::Blocked => {
            p.circle((8.0, 8.0), 6.5, RED);
            p.circle((8.0, 8.0), 4.5, 0xfdeceb);
            p.line(&[(4.4, 4.4), (11.6, 11.6)], 2.0, RED);
        }
        Icon::Picture | Icon::AddPicture => {
            let small = icon == Icon::AddPicture;
            let (x, y, w, h) = if small { (1.2, 4.6, 11.6, 9.4) } else { (1.4, 2.6, 13.2, 10.8) };
            p.polygon(&[(x, y), (x + w, y), (x + w, y + h), (x, y + h)], 0xf3f8ff, INK);
            p.circle((x + 3.2, y + 3.0), 1.5, ORANGE);
            p.polygon(&[(x + 1.2, y + h - 1.2), (x + 5.2, y + 4.4), (x + 7.6, y + h - 3.2), (x + 9.0, y + h - 4.6), (x + w - 1.2, y + h - 1.2)], 0x8cc08f, 0x4d8a54);
            if small {
                p.circle((11.6, 4.4), 4.4, 0xffffff);
                p.circle((11.6, 4.4), 3.7, GREEN);
                p.line(&[(9.7, 4.4), (13.5, 4.4)], 1.4, 0xffffff);
                p.line(&[(11.6, 2.5), (11.6, 6.3)], 1.4, 0xffffff);
            }
        }
        Icon::Cover => {
            p.square(1.8, 1.8, 12.4, 0xf6f9fd, INK);
            for (x, y, d) in [(4.0, 4.0, 1.0), (12.0, 12.0, -1.0)] {
                p.line(&[(x + 3.6 * d, y), (x, y), (x, y + 3.6 * d)], 1.4, BLUE);
                p.line(&[(x, y), (x + 3.4 * d, y + 3.4 * d)], 1.4, BLUE);
            }
        }
        Icon::Actual => {
            p.square(1.8, 1.8, 12.4, 0xf6f9fd, 0x9aabc0);
            p.square(1.8, 1.8, 7.6, BLUE_LIGHT, BLUE);
            p.line(&[(1.8, 9.4), (1.8, 1.8), (9.4, 1.8)], 2.0, INK);
        }
        Icon::Move => {
            p.line(&[(8.0, 3.0), (8.0, 13.0)], 1.5, INK);
            p.line(&[(3.0, 8.0), (13.0, 8.0)], 1.5, INK);
            for (dx, dy) in [(0.0, 1.0), (0.0, -1.0), (1.0, 0.0), (-1.0, 0.0)] {
                let at = |along: f32, across: f32| (8.0 + dx * along + dy * across, 8.0 + dy * along + dx * across);
                p.polygon(&[at(7.0, 0.0), at(4.4, 2.4), at(4.4, -2.4)], INK, INK);
            }
        }
        Icon::Done => p.line(&[(3.0, 8.6), (6.6, 12.2), (13.0, 4.2)], 2.6, GREEN),
        Icon::More => p.line(&[(4.5, 6.5), (8.0, 10.0), (11.5, 6.5)], 1.7, INK),
    }
}

#[cfg(test)]
impl Canvas {
    pub fn get(&mut self, x: i32, y: i32) -> u32 {
        self.pixel(x, y).map_or(0, |p| *p & 0xff_ffff)
    }

    /// Writes the canvas to a PNG, to look at.
    pub fn save(&mut self, path: &str) {
        let mut data = Vec::new();
        for y in 0..self.height {
            for x in 0..self.width {
                let p = self.get(x, y);
                data.extend([(p >> 16) as u8, (p >> 8) as u8, p as u8]);
            }
        }
        let mut encoder = png::Encoder::new(std::fs::File::create(path).unwrap(), self.width as u32, self.height as u32);
        encoder.set_color(png::ColorType::Rgb);
        encoder.write_header().unwrap().write_image_data(&data).unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mirrored_icon_keeps_its_shadow_on_the_right() {
        let mut icon = vec![0; NATIVE * NATIVE];
        // A pixel at (3, 5) with its shadow.
        (icon[5 * NATIVE + 3], icon[6 * NATIVE + 4]) = (0xff12_3456, 0x4200_0011);
        let found: Vec<(usize, u32)> = mirrored(&icon).into_iter().enumerate().filter(|p| p.1 != 0).collect();
        assert_eq!(found, [(5 * NATIVE + 12, 0xff12_3456), (6 * NATIVE + 13, 0x4200_0011)]);
    }

    #[test]
    fn long_names_are_cut_to_fit() {
        assert_eq!(fit("013: Town", 60, |t| t.len() as i32 * 6), "013: Town");
        assert_eq!(fit("013: A very long name", 60, |t| t.len() as i32 * 6), "013: A...");
    }

    #[test]
    fn brackets_become_keys() {
        assert_eq!(
            rich_parts("[Ctrl+G] groups, [Del] removes"),
            [Part::Key("Ctrl"), Part::Plus, Part::Key("G"), Part::Text(" groups, "), Part::Key("Del"), Part::Text(" removes")]
        );
        assert_eq!(rich_parts("no keys ["), [Part::Text("no keys [")]);
    }

    /// cargo test preview_icons -- --ignored
    #[test]
    #[ignore]
    fn preview_icons() {
        use Icon::*;
        let all = [Paint, Place, Select, Lasso, Grid, Redo, Group, Ungroup, Delete, Below, Above, Blocked, More, Picture, AddPicture, Cover, Actual, Move, Done];
        let mut c = Canvas::new(all.len() as i32 * 24 + 8, 60);
        c.gradient(0, 0, c.width, c.height, 0xe3efff, 0xc6dfff);
        for (i, &i2) in all.iter().enumerate() {
            icon(&mut c, i2, 8 + i as i32 * 24, 8, true);
            icon(&mut c, i2, 8 + i as i32 * 24, 34, false);
        }
        c.save("target/icons.png");
    }

    #[test]
    fn shapes_fill_inside_and_leave_the_outside() {
        let mut c = Canvas::new(20, 20);
        c.fill(0, 0, 20, 20, 0xffffff);
        c.round_rect(4.0, 4.0, 12.0, 12.0, 3.0, RED, RED);
        assert_eq!((c.get(10, 10), c.get(1, 1), c.get(10, 3)), (RED, 0xffffff, 0xffffff));
        // The corner is cut.
        assert_eq!(c.get(4, 4), 0xffffff);
        assert_eq!(mix(0x000000, 0xffffff, 0.5), 0x808080);
    }
}
