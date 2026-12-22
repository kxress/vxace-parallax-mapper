// Draws tiles from a map's tileset images, and splits them by the tileset's
// flags into the tiles below the player and those above it. Tile IDs are the
// editor's: B to E are 0 to 1023, A5 is 1536 to 1663, and the autotiles of A1
// to A4 start at 2048. Autotiles are not drawn.

use crate::fog_image::{FogImage, Pixels};
use crate::passage::is_blocked;
use crate::sys::*;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub const TILE: usize = 32;
/// The tileset's images, in the order of RPG::Tileset#tileset_names.
const SHEETS: usize = 9;
const A5: usize = 4;
const B: usize = 5;
/// The last tile ID a sprite can hold, the end of A5.
const LAST_PLACEABLE: u16 = 1663;

/// The tileset flag of tiles drawn above the player, the star in the
/// database's passage tab.
pub const STAR: u16 = 0x10;

/// Tile IDs for one map tile, map layers 0 to 2. 0 is no tile.
pub type Tile = [u16; 3];

/// What the database says of a tileset.
#[derive(Clone, Default, PartialEq)]
pub struct Info {
    /// RPG::Tileset#tileset_names.
    pub names: Vec<String>,
    /// RPG::Tileset#flags, by tile ID.
    pub flags: Vec<u16>,
}

/// The map's tileset, and the others that its sprites come from. The map's
/// is number 0 here, so that sprites follow it when the map gets another.
#[derive(Default)]
pub struct Tilesets {
    pub map: Tileset,
    others: HashMap<u32, Tileset>,
    /// Stands in for a tileset that is gone from the database.
    missing: Tileset,
}

impl Tilesets {
    pub fn get(&self, tileset: u32) -> &Tileset {
        match tileset {
            0 => &self.map,
            _ => self.others.get(&tileset).unwrap_or(&self.missing),
        }
    }

    pub fn has(&self, tileset: u32) -> bool {
        tileset == 0 || self.others.contains_key(&tileset)
    }

    /// Uses `info` for `tileset` from now on.
    pub fn set(&mut self, tileset: u32, info: &Info) {
        let entry = if tileset == 0 { &mut self.map } else { self.others.entry(tileset).or_default() };
        entry.set_names(&info.names);
        if entry.flags != info.flags {
            entry.flags = info.flags.clone();
        }
    }

    /// The image of a block of tiles of `tileset`, see Tileset::image.
    pub fn image(&mut self, tileset: u32, width: usize, height: usize, tiles: &[Tile]) -> Arc<FogImage> {
        let set = if tileset == 0 { &mut self.map } else { self.others.get_mut(&tileset).unwrap_or(&mut self.missing) };
        set.image(width, height, tiles)
    }
}

#[derive(Default)]
pub struct Tileset {
    names: Vec<String>,
    /// RPG::Tileset#flags, by tile ID.
    pub flags: Vec<u16>,
    sheets: Vec<Option<Pixels>>,
    /// The tiles that cover less than half of their cell.
    sparse: HashSet<u16>,
    /// Images of tile blocks already drawn, by `key`.
    images: HashMap<Vec<u16>, Arc<FogImage>>,
}

impl Tileset {
    pub fn names(&self) -> &[String] {
        &self.names
    }

    /// Uses the images named `names`, loading them when they differ from
    /// the ones in use.
    pub fn set_names(&mut self, names: &[String]) {
        if names == self.names.as_slice() {
            return;
        }
        self.names = names.to_vec();
        self.images.clear();
        self.sheets = (0..SHEETS)
            .map(|i| {
                let name = names.get(i).filter(|n| !n.is_empty())?;
                let Some(path) = find(name) else {
                    crate::log!("tileset image {name:?} is in neither the project nor the RTP");
                    return None;
                };
                Pixels::load(&path).map_err(|e| crate::log!("{}: {e}", path.display())).ok()
            })
            .collect();
        self.sparse = (0..=LAST_PLACEABLE).filter(|&id| self.drawn_part(id).is_some_and(|n| n * 2 < TILE * TILE)).collect();
        crate::log!("tileset images {names:?}");
    }

    /// How many of tile `id`'s pixels are more opaque than not, so shadows
    /// do not count. None for a tile this does not draw.
    fn drawn_part(&self, id: u16) -> Option<usize> {
        let (sheet, x, y) = source(id)?;
        let sheet = self.sheets.get(sheet)?.as_ref()?;
        let row = |y: usize| (x..x + TILE).filter(move |&x| x < sheet.width && y < sheet.height && sheet.data[y * sheet.width + x] >> 24 >= 128);
        Some((y..y + TILE).map(|y| row(y).count()).sum())
    }

    /// True when tile `id` covers less than half of its cell, such as the
    /// corner of a tree's block of tiles.
    pub fn is_sparse(&self, id: u16) -> bool {
        self.sparse.contains(&id)
    }

    /// Whether tile `id` blocks the player when nothing covers it, or None
    /// when it does not decide, see passage.rs.
    pub fn blocks(&self, id: u16) -> Option<bool> {
        let blocked = is_blocked(&self.flags, id);
        let decides = placeable(id) && self.flags.get(id as usize).is_some_and(|f| f & STAR == 0) && (blocked || !self.is_sparse(id));
        decides.then_some(blocked)
    }

    /// True when `id` is a tile this draws.
    pub fn draws(&self, id: u16) -> bool {
        source(id).is_some_and(|(sheet, ..)| self.sheets.get(sheet).is_some_and(|s| s.is_some()))
    }

    /// The tiles below the player and those above it, as RPG Maker draws
    /// them: a tile whose flags have the star goes above. Tiles that cannot
    /// be placed, such as autotiles, become 0 in both.
    pub fn split(&self, tiles: &[Tile]) -> [Vec<Tile>; 2] {
        let part = |above: bool| tiles.iter().map(|t| t.map(|id| if placeable(id) && self.is_star(id) == above { id } else { 0 })).collect();
        [part(false), part(true)]
    }

    pub fn is_star(&self, id: u16) -> bool {
        is_star(&self.flags, id)
    }

    /// The image of a block of `width` by `height` tiles, row by row.
    pub fn image(&mut self, width: usize, height: usize, tiles: &[Tile]) -> Arc<FogImage> {
        let key: Vec<u16> = [width as u16, height as u16].into_iter().chain(tiles.iter().flatten().copied()).collect();
        if let Some(image) = self.images.get(&key) {
            return image.clone();
        }
        let mut pixels = Pixels::new(width * TILE, height * TILE);
        for (i, tile) in tiles.iter().enumerate().take(width * height) {
            let (x, y) = ((i % width * TILE) as i64, (i / width * TILE) as i64);
            for &id in tile {
                self.draw(&mut pixels, x, y, id);
            }
        }
        let image = Arc::new(FogImage::new(pixels));
        self.images.insert(key, image.clone());
        image
    }

    /// Draws tile `id` as the palette shows it. The palette shows the first
    /// tile of B, which is the empty tile, as it is in the image.
    pub fn draw_in_palette(&self, target: &mut Pixels, x: i64, y: i64, id: u16) {
        match self.sheets.get(B) {
            Some(Some(sheet)) if id == 0 => target.draw(x, y, sheet, 0, 0, TILE, TILE),
            _ => self.draw(target, x, y, id),
        }
    }

    /// Draws tile `id` with its top left corner at (`x`, `y`).
    pub fn draw(&self, target: &mut Pixels, x: i64, y: i64, id: u16) {
        let Some((sheet, sx, sy)) = source(id) else { return };
        if let Some(Some(sheet)) = self.sheets.get(sheet) {
            target.draw(x, y, sheet, sx, sy, TILE, TILE);
        }
    }
}

/// True when tile `id` has the star in `flags`, a tileset's flags.
pub fn is_star(flags: &[u16], id: u16) -> bool {
    flags.get(id as usize).is_some_and(|f| f & STAR != 0)
}

/// True for the tiles a sprite can hold: B to E and A5.
pub fn placeable(id: u16) -> bool {
    source(id).is_some()
}

/// The tileset image and the top left corner in it of tile `id`, for the
/// tiles this draws.
fn source(id: u16) -> Option<(usize, usize, usize)> {
    let id = id as usize;
    match id {
        // The first tile of B is the empty tile.
        1..=1023 => {
            // Each of B to E holds 256 tiles in two columns of 8 by 16.
            let n = id % 256;
            Some((B + id / 256, (n % 8 + n / 128 * 8) * TILE, n % 128 / 8 * TILE))
        }
        1536..=1663 => {
            let n = id - 1536;
            Some((A5, n % 8 * TILE, n / 8 * TILE))
        }
        _ => None,
    }
}

/// Graphics/Tilesets/<name>.png in the project, or else in the RTP.
fn find(name: &str) -> Option<PathBuf> {
    let file = Path::new("Graphics/Tilesets").join(format!("{name}.png"));
    if file.exists() {
        return Some(file);
    }
    let file = rtp_dir()?.join(file);
    file.exists().then_some(file)
}

/// The folder of the RTP the project's Game.ini names, from the registry
/// key RGSS3 games read.
fn rtp_dir() -> Option<PathBuf> {
    let ini = std::fs::read_to_string("Game.ini").unwrap_or_default();
    let name = ini
        .lines()
        .find_map(|l| l.trim().strip_prefix("RTP=").map(|v| v.trim().to_string()))
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "RPGVXAce".into());
    let mut buf = [0u16; 1024];
    let mut size = (buf.len() * 2) as u32;
    let found = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            wide(r"SOFTWARE\Enterbrain\RGSS3\RTP").as_ptr(),
            wide(&name).as_ptr(),
            RRF_RT_REG_SZ,
            core::ptr::null_mut(),
            buf.as_mut_ptr().cast(),
            &mut size,
        )
    };
    (found == 0).then(|| PathBuf::from(from_wide(&buf)))
}

#[cfg(test)]
impl Tilesets {
    pub fn with_map(map: Tileset) -> Tilesets {
        Tilesets { map, ..Default::default() }
    }
}

#[cfg(test)]
impl Tileset {
    /// A tileset with the flags `flags` and no images, where the tiles
    /// `sparse` cover little of their cells.
    pub fn with_flags(flags: Vec<u16>, sparse: &[u16]) -> Tileset {
        Tileset { flags, sparse: sparse.iter().copied().collect(), ..Default::default() }
    }

    /// A tileset with the flags `flags` whose images are all opaque grey.
    pub fn opaque(flags: Vec<u16>) -> Tileset {
        let sheet = || {
            let mut pixels = Pixels::new(512, 512);
            pixels.data.fill(0xff80_8080);
            Some(pixels)
        };
        Tileset { names: vec![String::new(); SHEETS], flags, sheets: (0..SHEETS).map(|_| sheet()).collect(), images: HashMap::new(), sparse: HashSet::new() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn b_to_e_tiles_fill_the_left_half_then_the_right() {
        assert_eq!(source(0), None);
        assert_eq!(source(1), Some((B, 32, 0)));
        assert_eq!(source(9), Some((B, 32, 32)));
        assert_eq!(source(127), Some((B, 7 * 32, 15 * 32)));
        assert_eq!(source(128), Some((B, 8 * 32, 0)));
        assert_eq!(source(256), Some((B + 1, 0, 0)));
        assert_eq!(source(824), Some((B + 3, 0, 7 * 32)));
    }

    #[test]
    fn a5_tiles_are_eight_per_row() {
        assert_eq!(source(1536), Some((A5, 0, 0)));
        assert_eq!(source(1537), Some((A5, 32, 0)));
        assert_eq!(source(1663), Some((A5, 7 * 32, 15 * 32)));
    }

    #[test]
    fn a_tile_that_covers_less_than_half_its_cell_is_sparse() {
        let mut b = Pixels::new(512, 512);
        // Tile 1 is half opaque, tile 2 one pixel less; tile 3 is a shadow.
        for i in 0..TILE * TILE {
            let (x, y) = (i % TILE, i / TILE);
            let half = i < TILE * TILE / 2;
            b.data[y * 512 + 32 + x] = if half { 0xff00_0000 } else { 0 };
            b.data[y * 512 + 64 + x] = if half && i > 0 { 0xff00_0000 } else { 0 };
            b.data[y * 512 + 96 + x] = 0x6000_0000;
        }
        let mut sheets: Vec<Option<Pixels>> = (0..SHEETS).map(|_| None).collect();
        sheets[B] = Some(b);
        let tileset = Tileset { sheets, ..Default::default() };
        let sparse = |id| tileset.drawn_part(id).map(|n| n * 2 < TILE * TILE);
        assert_eq!([1, 2, 3, 300].map(sparse), [Some(false), Some(true), Some(true), None]);
    }

    #[test]
    fn a_tileset_that_is_gone_draws_and_blocks_nothing() {
        let mut sets = Tilesets { map: Tileset::opaque(vec![0xf; 2048]), ..Default::default() };
        assert!(sets.get(0).draws(1) && sets.get(0).blocks(1) == Some(true));
        assert!(!sets.has(12) && !sets.get(12).draws(1) && sets.get(12).blocks(1).is_none());
        assert!(sets.image(12, 1, 1, &[[0, 0, 1]]).at_zoom(0).data.iter().all(|&p| p == 0));
    }

    #[test]
    fn autotiles_are_not_drawn() {
        assert_eq!(source(2048), None);
        assert_eq!(source(2859), None);
    }

    #[test]
    fn star_tiles_go_above_and_autotiles_nowhere() {
        let mut flags = vec![0; 8192];
        flags[0] = STAR;
        flags[6] = STAR;
        let tileset = Tileset { flags, ..Default::default() };
        let [below, above] = tileset.split(&[[2048, 0, 5], [0, 0, 6], [1536, 0, 6]]);
        assert_eq!(below, [[0, 0, 5], [0, 0, 0], [1536, 0, 0]]);
        assert_eq!(above, [[0, 0, 0], [0, 0, 6], [0, 0, 6]]);
    }
}
