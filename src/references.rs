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
//   castle.png	64	-32	1200	50
//
// A picture has its file, left, top and width in map pixels, and its opacity
// in percent, separated by tabs.

use crate::fog_image::FogImage;
use crate::tileset::TILE;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub const FOLDER: &str = ".references";
const UNDO_LIMIT: usize = 100;
/// The smallest width a picture can get, in map pixels.
const MIN_WIDTH: i32 = 16;
pub const OPACITY: std::ops::RangeInclusive<u8> = 5..=100;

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

    /// Places a new picture on a map `map` pixels large, of which the user
    /// sees the area `seen`. One as large as the map or from the game's own
    /// graphics is a parallax. Others go in the middle of what the user sees,
    /// smaller if they have to be.
    pub fn place(&mut self, map: (i32, i32), seen: Rect, from_game: bool) {
        let near = |a: i32, b: i32| (a - b).abs() <= TILE as i32;
        let (w, h) = self.size;
        if from_game || (near(w, map.0) && near(h, map.1)) {
            self.match_pixels();
        } else if w > seen.2 || h > seen.3 {
            self.fit(seen);
        } else {
            (self.x, self.y, self.width) = (seen.0 + (seen.2 - w) / 2, seen.1 + (seen.3 - h) / 2, w);
        }
    }

    /// Makes the picture as large as `area` allows, in its middle.
    pub fn fit(&mut self, (x, y, w, h): Rect) {
        self.width = (w as f64).min(h as f64 / self.aspect()).round().max(MIN_WIDTH as f64) as i32;
        let (_, _, width, height) = self.rect();
        (self.x, self.y) = (x + (w - width) / 2, y + (h - height) / 2);
    }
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
    undo: Vec<Vec<Reference>>,
    redo: Vec<Vec<Reference>>,
}

impl References {
    /// Records the pictures as they are, to undo the change about to happen.
    pub fn change(&mut self) {
        self.undo.push(self.list.clone());
        if self.undo.len() > UNDO_LIMIT {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    /// Forgets the last `change`, as nothing changed after all.
    pub fn no_change(&mut self) {
        self.undo.pop();
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Undoes the last change, or with `back` false redoes it. False when
    /// there is none.
    pub fn undo(&mut self, back: bool) -> bool {
        let (from, to) = if back { (&mut self.undo, &mut self.redo) } else { (&mut self.redo, &mut self.undo) };
        let Some(list) = from.pop() else { return false };
        to.push(std::mem::replace(&mut self.list, list));
        self.selected = self.selected.filter(|&i| i < self.list.len()).or(self.list.len().checked_sub(1));
        true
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
            [file, x, y, width, opacity] => {
                let (Ok(x), Ok(y), Ok(width), Ok(opacity)) = (x.parse(), y.parse(), width.parse::<i32>(), opacity.trim().parse::<u8>()) else { continue };
                let opacity = opacity.clamp(*OPACITY.start(), *OPACITY.end());
                references.list.push(Reference { file: file.into(), x, y, width: width.max(MIN_WIDTH), opacity, size: (1, 1), image: None });
            }
            _ => {}
        }
    }
    references
}

fn to_text(references: &References) -> String {
    let mut text = format!("shown\t{}\n", references.shown as u8);
    for r in &references.list {
        text += &format!("{}\t{}\t{}\t{}\t{}\n", r.file, r.x, r.y, r.width, r.opacity);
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

/// Copies the picture at `source` to the project, and returns it with its
/// place still to be set.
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
    Ok(Reference { file, x: 0, y: 0, width: size.0, opacity: 50, size, image: Some(Arc::new(FogImage::new(pixels))) })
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
        Reference { file: "a.png".into(), x, y, width, opacity: 50, size: (200, 100), image: None }
    }

    #[test]
    fn a_file_reads_back_as_it_was_written() {
        let references = References { list: vec![wide(64, -32, 1200), Reference { file: "two words.jpg".into(), opacity: 80, ..wide(0, 0, 90) }], ..Default::default() };
        let text = to_text(&references);
        assert_eq!(text, "shown\t0\na.png\t64\t-32\t1200\t50\ntwo words.jpg\t0\t0\t90\t80\n");
        assert_eq!(to_text(&parse(&text)), text);
        assert_eq!(parse("nonsense\na.png\tx\t0\t9\t50\n").list.len(), 0);
        assert!(parse("").shown);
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
    fn fits_in_the_middle_of_an_area() {
        let mut r = wide(0, 0, 10);
        r.fit((0, 0, 1000, 1000));
        assert_eq!(r.rect(), (0, 250, 1000, 500));
        r.fit((100, 0, 1000, 100));
        assert_eq!(r.rect(), (500, 0, 200, 100));
    }

    #[test]
    fn a_parallax_lies_on_the_map_pixel_by_pixel() {
        let placed = |map: (i32, i32), seen: Rect, from_game: bool| {
            let mut r = wide(7, 7, 7);
            r.place(map, seen, from_game);
            r.rect()
        };
        // As large as the map, or a parallax of the game for a larger map.
        assert_eq!(placed((200, 96), (50, 0, 60, 60), false), (0, 0, 200, 100));
        assert_eq!(placed((900, 900), (400, 400, 300, 300), true), (0, 0, 200, 100));
        // Any other goes where the user looks, and fits there.
        assert_eq!(placed((900, 900), (400, 400, 300, 300), false), (450, 500, 200, 100));
        assert_eq!(placed((900, 900), (400, 400, 100, 300), false), (400, 525, 100, 50));
        let mut r = wide(30, 40, 77);
        r.match_pixels();
        assert_eq!(r.rect(), (0, 0, 200, 100));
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
    fn undo_brings_back_a_removed_picture() {
        let mut references = References { list: vec![wide(0, 0, 200)], selected: Some(0), ..Default::default() };
        references.change();
        references.list.clear();
        references.selected = None;
        assert!(references.undo(true) && references.list.len() == 1 && references.selected == Some(0));
        assert!(!references.undo(true));
        assert!(references.undo(false) && references.list.is_empty() && references.selected.is_none());
    }

    #[test]
    fn another_file_with_the_name_gets_a_number() {
        let taken = ["map.png", "map (2).png"];
        assert_eq!(free_name(Path::new("C:/x/map.png"), |n| !taken.contains(&n)), "map (3).png");
        assert_eq!(free_name(Path::new("C:/x/new.jpg"), |n| !taken.contains(&n)), "new.jpg");
    }
}
