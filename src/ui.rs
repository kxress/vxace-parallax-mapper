// This DLL's own windows: their classes and tooltips, and what they draw,
// which is shapes with smooth edges, text and the keys of shortcuts, in the
// colors of the editor's toolbars. The icons are in icons.rs.

use crate::fog_image::Pixels;
use crate::sys::*;
use std::cell::RefCell;

/// Colors, as 0xRRGGBB.
pub const TEXT: u32 = 0x1e395b;
pub const TEXT_SOFT: u32 = 0x5b7494;
pub const TEXT_OFF: u32 = 0x9aabc0;
pub const BORDER: u32 = 0x7f9dc4;
pub const INK: u32 = 0x27486f;
pub const BLUE: u32 = 0x5b9bdf;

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

/// Registers a window class of this DLL's, with the CS_ styles `style`.
pub unsafe fn register(name: &str, style: u32, proc: WNDPROC) -> bool {
    let wide_name = wide(name);
    let class = WNDCLASSW {
        style,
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

    /// Mixes `alpha` of `color` into a pixel.
    pub fn blend(&mut self, x: i32, y: i32, color: u32, alpha: f32) {
        if let Some(p) = self.pixel(x, y) {
            *p = mix(*p, color, alpha);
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
    fn shape(&mut self, (x, y, right, bottom): (f32, f32, f32, f32), color: impl Fn(f32) -> u32, distance: impl Fn(f32, f32) -> f32) {
        for py in (y - 1.0).floor() as i32..=(bottom + 1.0).ceil() as i32 {
            for px in (x - 1.0).floor() as i32..=(right + 1.0).ceil() as i32 {
                let cover = (0.5 - distance(px as f32 + 0.5, py as f32 + 0.5)).clamp(0.0, 1.0);
                if cover > 0.0 {
                    self.blend(px, py, color(py as f32), cover);
                }
            }
        }
    }

    /// A rectangle with corners of radius `r`, filled from `top` to
    /// `bottom`.
    pub fn round_rect(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, top: u32, bottom: u32) {
        self.shape((x, y, x + w, y + h), |py| mix(top, bottom, ((py - y) / h).clamp(0.0, 1.0)), |px, py| round_distance(px, py, x, y, w, h, r));
    }

    pub fn round_frame(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, color: u32) {
        self.shape((x, y, x + w, y + h), |_| color, |px, py| (round_distance(px, py, x + 0.5, y + 0.5, w - 1.0, h - 1.0, r)).abs() - 0.5);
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

    #[test]
    fn shapes_fill_inside_and_leave_the_outside() {
        let mut c = Canvas::new(20, 20);
        c.fill(0, 0, 20, 20, 0xffffff);
        c.round_rect(4.0, 4.0, 12.0, 12.0, 3.0, 0xd23a2a, 0xd23a2a);
        assert_eq!((c.get(10, 10), c.get(1, 1), c.get(10, 3)), (0xd23a2a, 0xffffff, 0xffffff));
        // The corner is cut.
        assert_eq!(c.get(4, 4), 0xffffff);
        assert_eq!(mix(0x000000, 0xffffff, 0.5), 0x808080);
    }
}
