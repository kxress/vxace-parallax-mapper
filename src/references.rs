// Reference images: pictures the user lays over a map to trace it. Only the
// editor shows them. Nothing here touches the map, the sprites or the images
// for the game.
//
// The project's folder .references holds a copy of each picture, and a text
// file for each map that says where its pictures go. It is written on every
// change, apart from the project's own saves. The dot keeps it out of the
// finished game: the editor's Compress Game Data packs every folder of the
// project except those. Map013.txt:
//
//   shown	1
//   castle.png	64	-32	1200	50	multiply
//
// A picture has its file, left, top and width in map pixels, its opacity in
// percent and its blending mode, separated by tabs.

use crate::fog_image::{mul, FogImage};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub const FOLDER: &str = ".references";
/// The smallest width a picture can get, in map pixels.
const MIN_WIDTH: i32 = 16;
pub const OPACITY: std::ops::RangeInclusive<u8> = 5..=100;

/// How a picture's colors mix with the map's, as in image editors.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Blend {
    #[default]
    Normal,
    Multiply,
    Screen,
    Overlay,
}

impl Blend {
    pub const ALL: [Blend; 4] = [Blend::Normal, Blend::Multiply, Blend::Screen, Blend::Overlay];

    pub fn name(self) -> &'static str {
        ["Normal", "Multiply", "Screen", "Overlay"][self as usize]
    }

    /// The opaque pixel `below` with the premultiplied `color` over it, at
    /// `opacity`.
    pub fn mix(self, below: u32, color: u32, opacity: u8) -> u32 {
        let alpha = mul((color >> 24) as u8, opacity) as i32;
        let mut out = below & 0xff00_0000;
        for shift in [0, 8, 16] {
            let (d, s) = ((below >> shift & 0xff) as i32, mul((color >> shift) as u8, opacity) as i32);
            // The mode's color times the alpha, in steps of 1 / 255.
            let mixed = match self {
                Blend::Normal => s * 255,
                Blend::Multiply => d * s,
                Blend::Screen => d * alpha + s * 255 - d * s,
                // Multiply where the map is dark, and Screen where it is light.
                Blend::Overlay if d < 128 => 2 * d * s,
                Blend::Overlay => alpha * 255 - 2 * (255 - d) * (alpha - s),
            };
            out |= (((d * (255 - alpha) + mixed + 127) / 255).clamp(0, 255) as u32) << shift;
        }
        out
    }
}

/// Left, top, width and height in map pixels.
type Rect = (i32, i32, i32, i32);

#[derive(Clone)]
pub struct Reference {
    pub file: String,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    /// In percent.
    pub opacity: u8,
    pub blend: Blend,
    /// The width and height of the picture in the file. The image can have
    /// fewer pixels.
    pub size: (i32, i32),
    /// None when the file is gone or cannot be read.
    pub image: Option<Arc<FogImage>>,
}

impl Reference {
    /// The picture's height for each pixel of its width.
    fn aspect(&self) -> f64 {
        self.size.1 as f64 / self.size.0.max(1) as f64
    }

    pub fn rect(&self) -> Rect {
        (self.x, self.y, self.width, ((self.width as f64 * self.aspect()).round() as i32).max(1))
    }

    /// The corners, from the top left one clockwise.
    pub fn corners(&self) -> [(i32, i32); 4] {
        let (x, y, w, h) = self.rect();
        [(x, y), (x + w, y), (x + w, y + h), (x, y + h)]
    }

    /// Moves corner `corner` to `point` as far as the picture's shape allows.
    /// The opposite corner stays.
    pub fn resize(&mut self, corner: usize, opposite: (i32, i32), point: (i32, i32)) {
        let (dx, dy) = ((point.0 - opposite.0).abs() as f64, (point.1 - opposite.1).abs() as f64);
        self.width = (dx.max(dy / self.aspect()).round() as i32).max(MIN_WIDTH);
        let (_, _, w, h) = self.rect();
        self.x = if corner == 0 || corner == 3 { opposite.0 - w } else { opposite.0 };
        self.y = if corner < 2 { opposite.1 - h } else { opposite.1 };
    }

    /// Puts the picture on the map pixel by pixel, from the map's top left
    /// corner, where a parallax of the game would be.
    pub fn match_pixels(&mut self) {
        (self.x, self.y, self.width) = (0, 0, self.size.0);
    }

    /// Moves the picture to an edge or the middle of a map of `map` pixels. The
    /// other direction stays as it is.
    pub fn align(&mut self, align: Align, map: (i32, i32)) {
        let (_, _, w, h) = self.rect();
        match align {
            Align::Left => self.x = 0,
            Align::Center => self.x = (map.0 - w).div_euclid(2),
            Align::Right => self.x = map.0 - w,
            Align::Top => self.y = 0,
            Align::Middle => self.y = (map.1 - h).div_euclid(2),
            Align::Bottom => self.y = map.1 - h,
        }
    }

    /// Makes the picture just large enough to cover a map of `map` pixels from
    /// its top left corner. It keeps its shape, so some of it can be outside.
    pub fn cover(&mut self, map: (i32, i32)) {
        let (w, h) = (self.size.0.max(1) as i64, self.size.1.max(1) as i64);
        let wide_enough = (map.1 as i64 * w + h - 1) / h;
        (self.x, self.y, self.width) = (0, 0, map.0.max(wide_enough as i32));
    }
}

/// Where a picture goes on the map, from side to side or from top to bottom.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Align {
    Left,
    Center,
    Right,
    Top,
    Middle,
    Bottom,
}

/// What a click on a picture takes hold of.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Hold {
    Inside,
    Corner(usize),
}

/// The pictures of one map, from the lowest to the topmost.
#[derive(Default)]
pub struct References {
    pub list: Vec<Reference>,
    pub shown: bool,
    pub selected: Option<usize>,
}

impl References {
    /// Exchanges the pictures for `list`.
    pub fn swap(&mut self, list: &mut Vec<Reference>) {
        std::mem::swap(&mut self.list, list);
        self.selected = self.selected.filter(|&i| i < self.list.len()).or(self.list.len().checked_sub(1));
    }

    pub fn current(&mut self) -> Option<&mut Reference> {
        self.selected.and_then(|i| self.list.get_mut(i))
    }

    /// What is at `point`: a corner of the selected picture, at most `reach`
    /// away, or else the topmost picture there.
    pub fn hit(&self, point: (i32, i32), reach: i32) -> Option<(usize, Hold)> {
        let near = |c: &(i32, i32)| (c.0 - point.0).abs() <= reach && (c.1 - point.1).abs() <= reach;
        if let Some((i, r)) = self.selected.and_then(|i| Some((i, self.list.get(i)?))) {
            if let Some(corner) = r.corners().iter().position(near) {
                return Some((i, Hold::Corner(corner)));
            }
        }
        let inside = |r: &Reference| {
            let (x, y, w, h) = r.rect();
            (x..x + w).contains(&point.0) && (y..y + h).contains(&point.1)
        };
        self.list.iter().rposition(inside).map(|i| (i, Hold::Inside))
    }
}

/// What turned the pictures `before` into `after`, such as "moved a reference
/// image".
pub fn describe(before: &[Reference], after: &[Reference]) -> String {
    let differs = |what: fn(&Reference) -> (i32, i32)| before.iter().zip(after).any(|(a, b)| what(a) != what(b));
    let did = match before.len().cmp(&after.len()) {
        std::cmp::Ordering::Less => "added a reference image",
        std::cmp::Ordering::Greater => "removed a reference image",
        _ if differs(|r| (r.width, 0)) => "resized a reference image",
        _ if differs(|r| (r.x, r.y)) => "moved a reference image",
        _ if differs(|r| (r.blend as i32, 0)) => "changed the blending of a reference image",
        _ => "changed the opacity of a reference image",
    };
    did.to_string()
}

fn index_file(map_id: i32) -> PathBuf {
    Path::new(FOLDER).join(format!("Map{map_id:03}.txt"))
}

/// The pictures of map `map_id`, with their images.
pub fn load(map_id: i32) -> References {
    let Ok(text) = std::fs::read_to_string(index_file(map_id)) else {
        return References { shown: true, ..Default::default() };
    };
    let mut references = parse(&text);
    for r in &mut references.list {
        if let Some((image, size)) = read_image(&r.file) {
            (r.image, r.size) = (Some(image), size);
        }
    }
    references.selected = references.list.len().checked_sub(1);
    crate::log!("map {map_id}: {} reference images", references.list.len());
    references
}

fn parse(text: &str) -> References {
    let mut references = References { shown: true, ..Default::default() };
    for line in text.lines() {
        let fields: Vec<&str> = line.split('\t').collect();
        match fields[..] {
            ["shown", shown] => references.shown = shown.trim() != "0",
            [file, x, y, width, opacity, ref blend @ ..] => {
                let (Ok(x), Ok(y), Ok(width), Ok(opacity)) = (x.parse(), y.parse(), width.parse::<i32>(), opacity.trim().parse::<u8>()) else { continue };
                let opacity = opacity.clamp(*OPACITY.start(), *OPACITY.end());
                let named = |b: &Blend| blend.first().is_some_and(|name| b.name().eq_ignore_ascii_case(name.trim()));
                let blend = Blend::ALL.into_iter().find(named).unwrap_or_default();
                references.list.push(Reference { file: file.into(), x, y, width: width.max(MIN_WIDTH), opacity, blend, size: (1, 1), image: None });
            }
            _ => {}
        }
    }
    references
}

fn to_text(references: &References) -> String {
    let mut text = format!("shown\t{}\n", references.shown as u8);
    for r in &references.list {
        text += &format!("{}\t{}\t{}\t{}\t{}\t{}\n", r.file, r.x, r.y, r.width, r.opacity, r.blend.name().to_lowercase());
    }
    text
}

/// Writes where the pictures of map `map_id` go. A map that never had one
/// gets no file.
pub fn save(map_id: i32, references: &References) {
    let file = index_file(map_id);
    if references.list.is_empty() && !file.exists() {
        return;
    }
    let write = || std::fs::create_dir_all(FOLDER).and_then(|()| std::fs::write(&file, to_text(references)));
    if let Err(e) = write() {
        crate::log!("{}: {e}", file.display());
    }
}

/// The picture `file` of the project's folder, and its size.
fn read_image(file: &str) -> Option<(Arc<FogImage>, (i32, i32))> {
    let path = Path::new(FOLDER).join(file);
    match crate::picture::load(&path) {
        Ok(picture) => Some((Arc::new(FogImage::new(picture.pixels)), picture.size)),
        Err(e) => {
            crate::log!("{}: {e}", path.display());
            None
        }
    }
}

/// Copies the picture at `source` to the project, and returns it pixel by
/// pixel from the map's top left corner.
pub fn import(source: &Path) -> Result<Reference, String> {
    // Read first, so that a file that is no picture is not copied.
    let crate::picture::Picture { pixels, size } = crate::picture::load(source)?;
    std::fs::create_dir_all(FOLDER).map_err(|e| format!("{FOLDER}: {e}"))?;
    let bytes = std::fs::read(source).map_err(|e| e.to_string())?;
    let file = free_name(source, |name| match std::fs::read(Path::new(FOLDER).join(name)) {
        Ok(there) => there == bytes,
        Err(_) => true,
    });
    std::fs::write(Path::new(FOLDER).join(&file), &bytes).map_err(|e| format!("{FOLDER}: {e}"))?;
    Ok(Reference { file, x: 0, y: 0, width: size.0, opacity: 50, blend: Blend::Normal, size, image: Some(Arc::new(FogImage::new(pixels))) })
}

/// The name of `source`, with a number when `usable` says that another file
/// has it.
fn free_name(source: &Path, usable: impl Fn(&str) -> bool) -> String {
    let part = |p: Option<&std::ffi::OsStr>| p.map(|s| s.to_string_lossy().replace('\t', " ")).unwrap_or_default();
    let (stem, extension) = (part(source.file_stem()), part(source.extension()));
    let name = |n: usize| if n == 1 { format!("{stem}.{extension}") } else { format!("{stem} ({n}).{extension}") };
    (1..).map(name).find(|n| usable(n)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A picture twice as wide as it is high.
    fn wide(x: i32, y: i32, width: i32) -> Reference {
        Reference { file: "a.png".into(), x, y, width, opacity: 50, blend: Blend::Normal, size: (200, 100), image: None }
    }

    #[test]
    fn a_file_reads_back_as_it_was_written() {
        let references = References { list: vec![wide(64, -32, 1200), Reference { file: "two words.jpg".into(), opacity: 80, blend: Blend::Multiply, ..wide(0, 0, 90) }], ..Default::default() };
        let text = to_text(&references);
        assert_eq!(text, "shown\t0\na.png\t64\t-32\t1200\t50\tnormal\ntwo words.jpg\t0\t0\t90\t80\tmultiply\n");
        assert_eq!(to_text(&parse(&text)), text);
        assert_eq!(parse("nonsense\na.png\tx\t0\t9\t50\n").list.len(), 0);
        assert!(parse("").shown);
        // From before there were modes, and a mode that is not known.
        let blends: Vec<Blend> = parse("a.png\t0\t0\t90\t50\nb.png\t0\t0\t90\t50\tdodge\n").list.iter().map(|r| r.blend).collect();
        assert_eq!(blends, [Blend::Normal; 2]);
    }

    #[test]
    fn modes_mix_like_in_image_editors() {
        let map = 0xff40_80c0;
        let mix = |blend: Blend, color: u32, opacity: u8| blend.mix(map, color, opacity) & 0xff_ffff;
        let (white, black, gray) = (0xffff_ffff, 0xff00_0000, 0xff80_8080);
        // White leaves the map as it is with Multiply, and black with Screen.
        assert_eq!((mix(Blend::Multiply, white, 255), mix(Blend::Multiply, black, 255)), (0x4080c0, 0));
        assert_eq!((mix(Blend::Screen, black, 255), mix(Blend::Screen, white, 255)), (0x4080c0, 0xffffff));
        assert_eq!((mix(Blend::Normal, gray, 255), mix(Blend::Multiply, gray, 255), mix(Blend::Screen, gray, 255)), (0x808080, 0x204060, 0xa0c0e0));
        // Overlay leaves it with a middle gray, and adds contrast otherwise.
        assert_eq!((mix(Blend::Overlay, black, 255), mix(Blend::Overlay, white, 255)), (0x000181, 0x80ffff));
        for shift in [0, 8, 16] {
            let (before, after) = (map >> shift & 0xff, mix(Blend::Overlay, gray, 255) >> shift & 0xff);
            assert!(before.abs_diff(after) <= 1);
        }
        for blend in Blend::ALL {
            assert_eq!((mix(blend, white, 0), mix(blend, 0, 255)), (0x4080c0, 0x4080c0));
            // Half of the opacity is halfway, and so is a half transparent
            // pixel.
            let (full, half) = (mix(blend, white, 255) >> 16 & 0xff, mix(blend, white, 128) >> 16 & 0xff);
            assert!((0x40 + full).div_ceil(2).abs_diff(half) <= 1, "{blend:?}");
            assert_eq!(mix(blend, 0x8080_8080, 255), mix(blend, white, 128), "{blend:?}");
        }
    }

    #[test]
    fn a_corner_keeps_the_shape_and_the_opposite_corner() {
        let mut r = wide(100, 100, 200);
        // The bottom right corner, which goes as far as the mouse in the
        // direction that needs more.
        r.resize(2, (100, 100), (500, 120));
        assert_eq!(r.rect(), (100, 100, 400, 200));
        r.resize(2, (100, 100), (110, 300));
        assert_eq!(r.rect(), (100, 100, 400, 200));
        // The top left corner.
        r.resize(0, (500, 300), (300, 290));
        assert_eq!(r.rect(), (300, 200, 200, 100));
        r.resize(0, (500, 300), (499, 299));
        assert_eq!(r.rect(), (484, 292, 16, 8));
    }

    #[test]
    fn covers_the_map_and_keeps_its_shape() {
        let mut r = wide(30, 40, 77);
        for (map, size) in [((600, 900), (1800, 900)), ((600, 100), (600, 300)), ((400, 200), (400, 200)), ((50, 25), (50, 25))] {
            r.cover(map);
            assert_eq!(r.rect(), (0, 0, size.0, size.1));
        }
        r.match_pixels();
        assert_eq!(r.rect(), (0, 0, 200, 100));
    }

    #[test]
    fn aligns_one_direction_at_a_time() {
        let mut r = wide(30, 40, 200);
        let places = [(0, 40), (100, 40), (200, 40), (200, 0), (200, 150), (200, 300)];
        for (align, place) in [Align::Left, Align::Center, Align::Right, Align::Top, Align::Middle, Align::Bottom].into_iter().zip(places) {
            r.align(align, (400, 400));
            assert_eq!((r.x, r.y), place, "{align:?}");
        }
        // One larger than the map sticks out where it is not aligned.
        r.width = 600;
        r.align(Align::Right, (400, 400));
        assert_eq!(r.rect(), (-200, 300, 600, 300));
        r.align(Align::Center, (400, 400));
        assert_eq!(r.x, -100);
    }

    #[test]
    fn a_click_takes_a_corner_of_the_selected_one_or_the_topmost() {
        let mut references = References { list: vec![wide(0, 0, 200), wide(100, 0, 200)], ..Default::default() };
        assert_eq!(references.hit((150, 50), 6), Some((1, Hold::Inside)));
        assert_eq!(references.hit((50, 50), 6), Some((0, Hold::Inside)));
        assert_eq!(references.hit((50, 150), 6), None);
        references.selected = Some(0);
        assert_eq!(references.hit((203, 98), 6), Some((0, Hold::Corner(2))));
        assert_eq!(references.hit((203, 98), 1), Some((1, Hold::Inside)));
    }

    #[test]
    fn another_file_with_the_name_gets_a_number() {
        let taken = ["map.png", "map (2).png"];
        assert_eq!(free_name(Path::new("C:/x/map.png"), |n| !taken.contains(&n)), "map (3).png");
        assert_eq!(free_name(Path::new("C:/x/new.jpg"), |n| !taken.contains(&n)), "new.jpg");
    }
}
