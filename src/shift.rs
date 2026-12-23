// The editor's Shift Map, which moves all of a map's tiles, events and start
// positions some cells to a side. What leaves the map at one side comes back
// at the other, so nothing is lost and the opposite shift takes it back. The
// editor moves its own part, and the mapper's sprites, reference images and
// marks follow. Undo moves the editor's part too.

use crate::references::Reference;
use crate::regions::Marks;
use crate::sprites::Sprite;
use crate::tileset::TILE;
use regex_lite::Regex;
use std::sync::OnceLock;

/// Cells to the right and down.
pub type By = (i32, i32);

/// The map and the shift, when `code` is the Ruby code that the editor runs to
/// move the map's events.
pub fn parse(code: &str) -> Option<(i32, By)> {
    static CODE: OnceLock<Regex> = OnceLock::new();
    let re = CODE.get_or_init(|| {
        let axis = |a: &str| format!(r"event\.{a} = \(event\.{a} \+ (-?\d+)\) % \d+;\s*");
        Regex::new(&format!(r"^for event in \$data_maps\[(\d+)\]\.events\.values;\s*{}{}end;$", axis("x"), axis("y"))).unwrap()
    });
    let found = re.captures(code)?;
    let number = |i: usize| found[i].parse::<i32>().ok();
    Some((number(1)?, (number(2)?, number(3)?)))
}

/// The code that does the same as the editor's, for map `id` of `size` cells:
/// it moves the events and what starts on the map.
pub fn code(id: i32, (width, height): (usize, usize), (dx, dy): By) -> String {
    format!(
        "begin; $data_maps[{id}].events.values.each {{ |e| e.x = (e.x + {dx}) % {width}; e.y = (e.y + {dy}) % {height} }}; \
         4.times {{ |i| s = position_base(i); next if s.start_map_id != {id}; s.start_x = (s.start_x + {dx}) % {width}; s.start_y = (s.start_y + {dy}) % {height} }}; \
         'ok'; rescue Exception => e; '!' + e.message.to_s; end"
    )
}

/// Where a cell goes on a map of `size` cells.
fn cell([x, y]: [usize; 2], (width, height): (usize, usize), (dx, dy): By) -> [usize; 2] {
    let to = |v: usize, by: i32, size: usize| (v as i64 + by as i64).rem_euclid(size as i64) as usize;
    [to(x, dx, width), to(y, dy, height)]
}

/// Shifts a map's Table of `size` cells.
pub fn table(table: &mut [u16], size: (usize, usize), by: By) {
    let (width, height) = size;
    for layer in table.chunks_exact_mut(width * height) {
        let before = layer.to_vec();
        for (i, tile) in before.into_iter().enumerate() {
            let [x, y] = cell([i % width, i / width], size, by);
            layer[y * width + x] = tile;
        }
    }
}

pub fn marks(marks: &Marks, size: (usize, usize), by: By) -> Marks {
    marks.iter().map(|(&at, &region)| (cell(at, size, by), region)).collect()
}

/// How far something goes that is `size` pixels long from `start`, on a map of
/// `map` pixels that shifts by `by`. It stays whole: it is on the side of the
/// map where its middle comes out.
fn whole(start: i32, size: i32, by: i32, map: i32) -> i32 {
    if by == 0 || map <= 0 {
        // Something can hang over an edge that the shift does not cross.
        return 0;
    }
    // Twice the middle, which can be between two pixels.
    let middle = 2 * start + size;
    ((middle + 2 * by).rem_euclid(2 * map) - middle) / 2
}

/// `map` is the map's size in pixels.
pub fn sprites(sprites: &mut [Sprite], map: (i32, i32), (dx, dy): By) {
    let mut done = vec![false; sprites.len()];
    for i in 0..sprites.len() {
        if done[i] {
            continue;
        }
        // A group goes as one.
        let group = sprites[i].group;
        let unit: Vec<usize> = (i..sprites.len()).filter(|&j| j == i || (group != 0 && sprites[j].group == group)).collect();
        let rects: Vec<_> = unit.iter().map(|&j| sprites[j].rect()).collect();
        // Where the unit starts, and how long it is.
        let span = |of: fn(&(i32, i32, i32, i32)) -> (i32, i32)| {
            let start = rects.iter().map(|r| of(r).0).min().unwrap_or(0);
            (start, rects.iter().map(|r| of(r).0 + of(r).1).max().unwrap_or(0) - start)
        };
        let ((left, width), (top, height)) = (span(|r| (r.0, r.2)), span(|r| (r.1, r.3)));
        let x = whole(left, width, dx * TILE as i32, map.0);
        let y = whole(top, height, dy * TILE as i32, map.1);
        for j in unit {
            (sprites[j].x, sprites[j].y, done[j]) = (sprites[j].x + x, sprites[j].y + y, true);
        }
    }
}

/// `map` is the map's size in pixels.
pub fn references(references: &mut [Reference], map: (i32, i32), (dx, dy): By) {
    for r in references {
        let (x, y, width, height) = r.rect();
        r.x += whole(x, width, dx * TILE as i32, map.0);
        r.y += whole(y, height, dy * TILE as i32, map.1);
    }
}

/// What the user should know after a shift of a map of `size` cells: the fog
/// images `painted` in an image editor did not move.
pub fn notice(painted: &[String], (dx, dy): By, size: (i32, i32)) -> String {
    // The editor says left and up as the rest of the way around.
    let short = |by: i32, size: i32| if 2 * by > size { by - size } else { by };
    let way = match (short(dx, size.0), short(dy, size.1)) {
        (0, y) if y < 0 => format!("{} pixels up", -y * TILE as i32),
        (0, y) => format!("{} pixels down", y * TILE as i32),
        (x, _) if x < 0 => format!("{} pixels to the left", -x * TILE as i32),
        (x, _) => format!("{} pixels to the right", x * TILE as i32),
    };
    format!("Shift Map moved the map, but not its fog images: {}.

To line them up again, move them {way} in an image editor. Ctrl+Z takes the shift back.", painted.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The map is 10 by 8 tiles.
    const MAP: (i32, i32) = (320, 256);

    fn sprite(x: i32, y: i32, group: u32) -> Sprite {
        Sprite { x, y, width: 2, height: 1, group, tileset: 0, tiles: vec![[0; 3]; 2] }
    }

    fn shifted(mut list: Vec<Sprite>, by: By) -> Vec<(i32, i32)> {
        sprites(&mut list, MAP, by);
        list.iter().map(|s| (s.x, s.y)).collect()
    }

    #[test]
    fn reads_the_shift_from_the_editors_code() {
        let code = "for event in $data_maps[13].events.values;  event.x = (event.x + 0) % 75;  event.y = (event.y + -3) % 75;end;";
        assert_eq!(parse(code), Some((13, (0, -3))));
        assert_eq!(parse("for event in $data_maps[13].events.values; event.id; end;"), None);
    }

    #[test]
    fn the_opposite_shift_takes_everything_back() {
        let size = (3, 2);
        let before: Vec<u16> = (0..24).collect();
        let mut tiles = before.clone();
        table(&mut tiles, size, (1, 1));
        // The first cell goes one to the right and one down, in each layer.
        assert_eq!((tiles[4], tiles[4 + 6], tiles[0]), (0, 6, 5));
        table(&mut tiles, size, (-1, -1));
        assert_eq!(tiles, before);
        let cells: Marks = [([2, 0], 5), ([0, 1], 7)].into();
        let moved = marks(&cells, size, (1, 0));
        assert_eq!(moved, [([0, 0], 5), ([1, 1], 7)].into());
        assert_eq!(marks(&moved, size, (-1, 0)), cells);
    }

    #[test]
    fn objects_stay_whole_and_go_where_their_middle_is() {
        // In the middle of the map, off the grid.
        assert_eq!(shifted(vec![sprite(40, 70, 0)], (3, -1)), [(136, 38)]);
        // Half over the right edge it stays there, and a pixel more brings it
        // to the left.
        assert_eq!(shifted(vec![sprite(223, 0, 0), sprite(224, 0, 0)], (2, 0)), [(287, 0), (-32, 0)]);
        // The editor can say left as all the rest to the right.
        assert_eq!(shifted(vec![sprite(40, 70, 0)], (-3, 0)), shifted(vec![sprite(40, 70, 0)], (7, 0)));
        // Over the top, it stays there when the map goes to the side.
        assert_eq!(shifted(vec![sprite(40, -30, 0)], (1, 0)), [(72, -30)]);
    }

    #[test]
    fn says_which_way_the_images_have_to_go() {
        let text = |by| notice(&["GroundBL".into(), "RoofsAL".into()], by, (75, 75));
        assert!(text((0, 3)).contains("GroundBL, RoofsAL.") && text((0, 3)).contains("96 pixels down"));
        assert!(text((0, 72)).contains("96 pixels up") && text((73, 0)).contains("64 pixels to the left") && text((2, 0)).contains("64 pixels to the right"));
    }

    #[test]
    fn a_group_goes_as_one() {
        // Alone, the second one would come back at the left.
        assert_eq!(shifted(vec![sprite(160, 0, 4), sprite(256, 0, 4), sprite(256, 64, 0)], (1, 0)), [(192, 0), (288, 0), (-32, 64)]);
    }
}
