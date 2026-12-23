// The icons, 16 by 16 pixels, in the style of the editor's own: hard edges,
// colors that get darker from the top down, and a faint shadow. icons.txt has
// their pixels. Map, Redo and Delete are the editor's, and those of icons.txt
// take their place when its file with images is not there.

use crate::sys::*;
use crate::ui::{mix, Canvas};
use std::sync::OnceLock;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Icon {
    Mode,
    Place,
    Select,
    Lasso,
    Snap,
    Group,
    Ungroup,
    Done,
    Below,
    Above,
    Blocked,
    Picture,
    AddPicture,
    Cover,
    Actual,
    Move,
    AlignLeft,
    AlignCenter,
    AlignRight,
    AlignTop,
    AlignMiddle,
    AlignBottom,
    /// The square of nine points. See draw_anchor.
    Anchor,
    /// What the tiles make. See draw_point.
    Object,
    /// The small arrow of a button that opens something.
    More,
    /// The editor's Map mode.
    Map,
    Redo,
    Delete,
}

const ALL: [Icon; 28] = {
    use Icon::*;
    [
        Mode, Place, Select, Lasso, Snap, Group, Ungroup, Done, Below, Above, Blocked, Picture, AddPicture, Cover, Actual, Move, AlignLeft, AlignCenter,
        AlignRight, AlignTop, AlignMiddle, AlignBottom, Anchor, Object, More, Map, Redo, Delete,
    ]
};

/// Each icon's name, and its rows of 16 letters. A letter is a color, and a
/// dot is nothing.
const PIXELS: &str = include_str!("icons.txt");

/// The colors of a letter, from an icon's top to its bottom.
const COLORS: [(u8, u32, u32); 21] = [
    // Blue: edge, inside and light.
    (b'B', 0x49a3c2, 0x27578a),
    (b'b', 0x6bceee, 0x3faae1),
    (b'l', 0xb5e6f8, 0x8fd3f2),
    // Paper: edge, inside and shade.
    (b'P', 0x9389b4, 0x474260),
    (b'W', 0xffffff, 0xffffff),
    (b'd', 0xd4d4de, 0xc4c4d0),
    // Red.
    (b'R', 0xb94700, 0x782600),
    (b'r', 0xf07a52, 0xd84a28),
    (b'e', 0xffc0a4, 0xf08a68),
    // Green, and its shade.
    (b'G', 0x3a8f3a, 0x1c5a24),
    (b'g', 0x7ccb4c, 0x3fa03c),
    (b'h', 0xc2ee92, 0x8fd968),
    (b'k', 0x56a83c, 0x2c8234),
    // Brown.
    (b'T', 0x8a5a34, 0x5a3418),
    (b't', 0xd6a468, 0xa87238),
    // Orange.
    (b'O', 0xc47a24, 0x8a4c10),
    (b'o', 0xffcf74, 0xf4a636),
    (b'y', 0xfff0bc, 0xffdc8c),
    // Sky.
    (b's', 0xbfe6fa, 0xe6f6fd),
    // Arrows, which have no shadow.
    (ARROW, 0x1e395b, 0x1e395b),
    (b'.', 0, 0),
];
const ARROW: u8 = b'N';
/// The shadow that the editor's icons have, as 0xAARRGGBB.
const SHADOW: u32 = 0x423b_3867;

const SIZE: usize = 16;
/// The file with the editor's images, the number of the one with the
/// toolbar's icons side by side, and the places of some in it.
const IMAGES: &str = "RPGVXAceENU.dll";
const TOOLBAR_IMAGE: usize = 5002;
const DELETE: usize = 6;
const UNDO: usize = 7;
const MAP: usize = 8;

/// Rows of 0xAARRGGBB, from the top.
type Image = Vec<u32>;

/// The icon `name` of icons.txt.
fn drawn(name: &str) -> Option<Image> {
    let rows: Vec<&[u8]> = PIXELS.lines().skip_while(|line| *line != name).skip(1).take(SIZE).map(str::as_bytes).collect();
    let letter = |x: usize, y: usize| rows.get(y).and_then(|row| row.get(x)).copied().unwrap_or(b'.');
    let pixel = |(x, y): (usize, usize)| {
        let (_, top, bottom) = *COLORS.iter().find(|c| c.0 == letter(x, y))?;
        if letter(x, y) != b'.' {
            return Some(0xff00_0000 | mix(top, bottom, (y as f32 - 1.0).clamp(0.0, 13.0) / 13.0));
        }
        let shadowed = x > 0 && y > 0 && ![b'.', ARROW].contains(&letter(x - 1, y - 1));
        Some(if shadowed { SHADOW } else { 0 })
    };
    (0..SIZE * SIZE).map(|i| pixel((i % SIZE, i / SIZE))).collect()
}

/// The icon at `place` in the editor's toolbar image, or None when it is not
/// there.
unsafe fn native(place: usize) -> Option<Image> {
    let bitmap = LoadImageW(GetModuleHandleW(wide(IMAGES).as_ptr()), TOOLBAR_IMAGE as *const u16, IMAGE_BITMAP, 0, 0, LR_CREATEDIBSECTION);
    let mut dib: DIBSECTION = core::mem::zeroed();
    let size = core::mem::size_of::<DIBSECTION>() as i32;
    if bitmap.is_null() || GetObjectW(bitmap, size, &mut dib as *mut _ as *mut _) != size {
        return None;
    }
    let (width, height) = (dib.bm.bm_width as usize, dib.bm.bm_height as usize);
    let fits = dib.bm.bm_bits_pixel == 32 && height == SIZE && width >= (place + 1) * SIZE;
    let pixels = fits.then(|| {
        // Its rows go from the bottom up.
        let row = |y: usize| core::slice::from_raw_parts((dib.bm.bm_bits as *const u32).add((height - 1 - y) * width + place * SIZE), SIZE);
        (0..SIZE).flat_map(|y| row(y).to_vec()).collect()
    });
    DeleteObject(bitmap);
    pixels
}

/// `icon`, one of the editor's, facing the other way. Its shadow stays below
/// it on the right, like those of the others.
fn mirrored(icon: &[u32]) -> Image {
    let solid = |x: usize, y: usize| icon[y * SIZE + SIZE - 1 - x] >> 24 == 0xff;
    let shadow = icon.iter().copied().find(|p| (1..0xff).contains(&(p >> 24))).unwrap_or(0);
    let pixel = |(x, y): (usize, usize)| match () {
        _ if solid(x, y) => icon[y * SIZE + SIZE - 1 - x],
        _ if x > 0 && y > 0 && solid(x - 1, y - 1) => shadow,
        _ => 0,
    };
    (0..SIZE * SIZE).map(|i| pixel((i % SIZE, i / SIZE))).collect()
}

fn image(icon: Icon) -> &'static [u32] {
    static IMAGES: OnceLock<Vec<Image>> = OnceLock::new();
    let load = |icon: Icon| {
        let native = unsafe {
            match icon {
                Icon::Map => native(MAP),
                Icon::Redo => native(UNDO).map(|undo| mirrored(&undo)),
                Icon::Delete => native(DELETE),
                _ => None,
            }
        };
        native.or_else(|| drawn(&format!("{icon:?}"))).unwrap_or_default()
    };
    &IMAGES.get_or_init(|| ALL.map(load).to_vec())[icon as usize]
}

/// Draws `icon` with its top left corner at (`x`, `y`), faint when `on` is
/// false, as the editor does.
pub fn draw(canvas: &mut Canvas, icon: Icon, x: i32, y: i32, on: bool) {
    for (i, &pixel) in image(icon).iter().enumerate() {
        let alpha = (pixel >> 24) as f32 / 255.0 * if on { 1.0 } else { 0.5 };
        canvas.blend(x + (i % SIZE) as i32, y + (i / SIZE) as i32, pixel & 0xff_ffff, alpha);
    }
}

/// Draws the square of nine points with the point `chosen` lit.
pub fn draw_anchor(canvas: &mut Canvas, chosen: usize, x: i32, y: i32, on: bool) {
    let strength = if on { 1.0 } else { 0.5 };
    for i in 0..9 {
        let (left, top) = (x + 1 + i % 3 * 5, y + 1 + i / 3 * 5);
        let (edge, inside) = if chosen == i as usize { (0x8a4c10, 0xffb84a) } else { (mix(0x9389b4, 0x5c567c, i as f32 / 8.0), 0xffffff) };
        for (px, py) in (0..16).map(|p| (p % 4, p / 4)) {
            let corner = (px == 0 || px == 3) || (py == 0 || py == 3);
            canvas.blend(left + px, top + py, if corner { edge } else { inside }, strength);
        }
    }
    for i in 1..15 {
        canvas.blend(x + 1 + i, y + 15, SHADOW & 0xff_ffff, 0.26 * strength);
        canvas.blend(x + 15, y + 1 + i, SHADOW & 0xff_ffff, if i < 14 { 0.26 * strength } else { 0.0 });
    }
}

/// Draws an object with a handle on one of its nine points.
pub fn draw_point(canvas: &mut Canvas, point: usize, x: i32, y: i32) {
    // The object goes from 3 to 12, and the handle, 4 pixels wide, over its
    // edge.
    let place = |v: usize| [2, 6, 10][v % 3];
    let (left, top) = (x + place(point), y + place(point / 3));
    let cells = || (0..16).map(|p| (p % 4, p / 4));
    for (px, py) in cells() {
        canvas.blend(left + px + 1, top + py + 1, SHADOW & 0xff_ffff, 0.26);
    }
    draw(canvas, Icon::Object, x, y, true);
    for (px, py) in cells() {
        let edge = px == 0 || px == 3 || py == 0 || py == 3;
        canvas.put(left + px, top + py, if edge { 0xa8641a } else { 0xffcf74 });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_is_drawn_with_known_colors() {
        for (i, icon) in ALL.into_iter().enumerate() {
            assert_eq!(icon as usize, i);
            let image = drawn(&format!("{icon:?}")).unwrap_or_else(|| panic!("{icon:?} has an unknown letter"));
            assert!(image.iter().filter(|&&p| p >> 24 == 0xff).count() > 8, "{icon:?} is missing");
        }
        assert!(PIXELS.lines().filter(|line| line.len() == SIZE).count() == ALL.len() * SIZE);
    }

    #[test]
    fn a_mirrored_icon_keeps_its_shadow_on_the_right() {
        let mut icon = vec![0; SIZE * SIZE];
        // A pixel at (3, 5) with its shadow.
        (icon[5 * SIZE + 3], icon[6 * SIZE + 4]) = (0xff12_3456, 0x4200_0011);
        let found: Vec<(usize, u32)> = mirrored(&icon).into_iter().enumerate().filter(|p| p.1 != 0).collect();
        assert_eq!(found, [(5 * SIZE + 12, 0xff12_3456), (6 * SIZE + 13, 0x4200_0011)]);
    }

    /// cargo test preview_icons -- --ignored
    #[test]
    #[ignore]
    fn preview_icons() {
        let mut c = Canvas::new(ALL.len() as i32 * 24 + 8, 60);
        c.gradient(0, 0, c.width, c.height, 0xe3efff, 0xc6dfff);
        for (i, icon) in ALL.into_iter().enumerate() {
            draw(&mut c, icon, 8 + i as i32 * 24, 8, true);
            draw(&mut c, icon, 8 + i as i32 * 24, 34, false);
        }
        c.save("target/icons.png");
    }
}
