// The parallax mapper: a mode in which a click on the map view places the
// tile palette's brush as a sprite, a block of tiles at any pixel, instead
// of painting tiles. A sprite's tiles with the star in the tileset's flags
// go above the player, the others below it, as RPG Maker draws them. A
// sprite lower on the map covers the ones above it (sprites::draw_order).
// Saving the project draws all the tiles below the player to one image in
// Graphics/Fogs and those above it to another, and adds a fog block for
// each to the map's note, for Victor Engine's Fog and Overlay script. A
// layer with no tiles has neither. In a map whose note has the tag
// <integrated parallax>, the save also gives the cells the sprites block
// the region that blocks the player in game (see mark_regions).
//
// In the mode, on the map view:
// - a click places the brush with its top left tile centered on the mouse,
//   or with Shift held on the grid; the sprite follows the mouse until the
//   button is released
// - Ctrl+click selects the topmost sprite under the mouse and drags the
//   selected sprites, again on the grid with Shift held. On a sprite already
//   selected, it keeps the selection.
// - Ctrl+drag from where no sprite is draws a rectangle, and Alt+drag a
//   lasso, and selects the sprites whose middle is inside it
// - Shift held at the click adds to the selection; Ctrl+Shift+click on a
//   selected sprite deselects it, unless the mouse moves
// - a group's sprites are selected and moved together; Ctrl+G groups the
//   selected sprites, Ctrl+Shift+G ungroups them
// - Delete removes the selected sprites, the arrows move them a pixel or,
//   with Shift, a tile, Ctrl+Z undoes, Ctrl+Y redoes, and Esc deselects or
//   leaves the mode.

use crate::fog_image::Pixels;
use crate::overlay::{self, Item, Outline};
use crate::palette;
use crate::passage::{self, Table};
use crate::sprites::{self, draw_order, MapSprites, Sprite};
use crate::sys::*;
use crate::tileset::{Tile, Tileset, TILE};
use std::cell::RefCell;
use std::collections::HashMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};

pub struct Layer {
    pub suffix: &'static str,
    /// The depth of the layer's fog. Fogs at depth 100 or less draw below
    /// the player.
    pub depth: i32,
}

pub const LAYERS: [Layer; 2] = [Layer { suffix: "Below", depth: 100 }, Layer { suffix: "Above", depth: 300 }];
/// How opaque the brush under the mouse is.
const GHOST_OPACITY: u8 = 160;
const FOGS: &str = "Graphics/Fogs";
const CAPTION: &str = "Parallax mapper";
const T: i32 = TILE as i32;
/// In a map's note, lets the mapper set and clear BLOCK_REGION in the map.
/// The user adds it. Maps from before the mapper have regions set by hand,
/// which must stay as they are.
const TAG: &str = "<integrated parallax>";
/// The region that blocks the player in game: BLOCK in Neon Black's CP
/// Terrain Tags script.
const BLOCK_REGION: i32 = 19;
const KEY_G: usize = 0x47;
const KEY_Y: usize = 0x59;
const KEY_Z: usize = 0x5a;
/// The lasso gets a point each time the mouse moves this many map pixels.
const LASSO_STEP: i32 = 4;
/// How far past a line, in map pixels, its dots can reach at any zoom.
const LINE_MARGIN: i32 = 16;

/// Clicks on the map view place sprites.
static MODE: AtomicBool = AtomicBool::new(false);
/// The main map view: its C++ object and its window.
static VIEW: AtomicUsize = AtomicUsize::new(0);
static VIEW_HWND: AtomicUsize = AtomicUsize::new(0);
/// The map view's window procedure before this one.
static ORIG_PROC: AtomicUsize = AtomicUsize::new(0);
/// Alt has been down since a lasso started. Its release must not open the
/// menu bar then.
static LASSO_ALT: AtomicBool = AtomicBool::new(false);

/// Left, top, width and height in map pixels.
type Rect = (i32, i32, i32, i32);

enum Drag {
    /// The mouse moves the selected sprites.
    Move {
        /// The sprite under the mouse, and the mouse's offset from its top
        /// left corner.
        anchor: usize,
        grab: (i32, i32),
        /// Each selected sprite and where it started.
        from: Vec<(usize, i32, i32)>,
        /// The sprites moved, so undo has the places they started from.
        moved: bool,
        /// Ctrl+Shift+click on a selected sprite: if the mouse does not
        /// move, the release deselects the sprite and its group.
        deselect: bool,
    },
    /// The mouse draws a rectangle from the first point to the second, or
    /// with `lasso` a closed line through all the points. The sprites inside
    /// it are selected, and those in `kept`.
    Area { points: Vec<(i32, i32)>, lasso: bool, kept: Vec<usize>, units: Vec<Unit> },
}

/// What a selection drag selects as one: a sprite, or a group's sprites,
/// with the middle of their tiles that show, in map pixels.
struct Unit {
    sprites: Vec<usize>,
    middle: (f64, f64),
}

/// The modifier keys held at a click.
#[derive(Clone, Copy, Default)]
struct Keys {
    ctrl: bool,
    shift: bool,
    alt: bool,
}

#[derive(Default)]
struct Mapper {
    maps: HashMap<i32, MapSprites>,
    /// The map the map view shows, as of its last paint.
    map_id: i32,
    tileset: Tileset,
    /// The selected sprites of the current map. A group is either all in it
    /// or not at all.
    selected: Vec<usize>,
    drag: Option<Drag>,
    /// The mouse in map pixels, while it is over the map view.
    hover: Option<(i32, i32)>,
    /// TrackMouseEvent will send WM_MOUSELEAVE.
    tracking: bool,
    /// The brush under the mouse, as the last paint drew it.
    ghost: Option<Sprite>,
    /// The layers the last paint showed, below and above the player.
    shown: [bool; 2],
    /// The arrows moved the selected sprite since the last other change, so
    /// the next arrow joins that change.
    nudging: bool,
    /// A message for the user, shown once the state is no longer borrowed.
    notice: Option<String>,
}

thread_local! {
    static MAPPER: RefCell<Mapper> = RefCell::new(Mapper::default());
}

/// Runs `f` on the state, unless it is already in use further up the stack,
/// such as when a message box's message loop paints the map view.
fn with<R: Default>(f: impl FnOnce(&mut Mapper) -> R) -> R {
    MAPPER.with(|m| match m.try_borrow_mut() {
        Ok(mut m) => f(&mut m),
        Err(_) => R::default(),
    })
}

/// The name of the fog, and of its image, that shows `layer` of map
/// `map_id`.
pub fn fog_name(map_id: i32, layer: usize) -> String {
    format!("Parallax{map_id:03}_{}", LAYERS[layer].suffix)
}

/// True when clicks place sprites.
pub fn mode() -> bool {
    MODE.load(Relaxed)
}

/// Turns the mode on or off.
pub fn set_mode(on: bool) {
    if MODE.swap(on, Relaxed) == on {
        return;
    }
    with(|m| {
        m.selected.clear();
        m.drag = None;
        m.nudging = false;
    });
    crate::log!("placing: {}", if on { "on" } else { "off" });
    let (lower, upper) = overlay::shown();
    if on && !lower && !upper {
        // With both layers hidden, placing would show nothing.
        overlay::show(true, true);
    } else {
        overlay::redraw();
    }
}

/// Called by each paint of the main map view, with its C++ object and its
/// window. Takes over the window's mouse messages the first time.
pub unsafe fn attach(view: *mut u8, hwnd: HWND) {
    VIEW.store(view as usize, Relaxed);
    crate::palette_view::attach(view);
    if VIEW_HWND.load(Relaxed) == hwnd as usize {
        return;
    }
    let previous = SetWindowLongW(hwnd, GWL_WNDPROC, view_proc as *const () as usize as i32);
    if previous == 0 {
        crate::log!("could not take over the map view's mouse");
        return;
    }
    ORIG_PROC.store(previous as u32 as usize, Relaxed);
    VIEW_HWND.store(hwnd as usize, Relaxed);
    crate::log!("map view {:x}", hwnd as usize);
}

/// What the map view draws for the mapper on map `map_id`, whose tileset
/// has the images `tileset` and the flags `flags`: the sprites' tiles on the
/// layers `shown`, below and above the player, the brush under the mouse,
/// the outlines of the selected sprites and of the rectangle being drawn,
/// and the lasso being drawn.
pub fn items(map_id: i32, tileset: &[String], flags: &[u16], shown: [bool; 2]) -> (Vec<Item>, Vec<Outline>, Vec<(i32, i32)>) {
    with(|m| m.items(map_id, tileset, flags, shown))
}

/// Whether the tiles of map `map_id`'s sprites, and of the brush under the
/// mouse as the last `items` drew it, block each cell of the `width` by
/// `height` map, with the tileset's `flags`.
pub fn blocked(map_id: i32, flags: &[u16], width: usize, height: usize) -> Vec<bool> {
    with(|m| {
        let placed = m.maps.get(&map_id).map_or(&[][..], |s| s.sprites.as_slice());
        let all: Vec<&Sprite> = placed.iter().chain(m.ghost.as_ref()).collect();
        passage::blocked(&all, flags, width, height, |id| m.tileset.is_sparse(id))
    })
}

/// True when a map with the note `note` has its blocking regions set by the
/// mapper.
pub fn marks_regions(note: &str) -> bool {
    note.to_ascii_lowercase().contains(TAG)
}

/// Tells the user why the passage view shows nothing on a map without the
/// tag.
pub fn explain_no_tag() {
    unsafe { message_box("The placed tiles block nothing in this map, because its note does not have <integrated parallax>.\n\nWith the tag, saving gives region 19 to the cells they block. The mapper then changes region 19 in this map, so add the tag only to maps made with it.", MB_ICONWARNING) };
}

/// Handles a key for the mode while the map view has the focus. True when
/// the editor must not see it.
pub unsafe fn on_key(msg: &MSG) -> bool {
    if !mode() || msg.hwnd as usize != VIEW_HWND.load(Relaxed) {
        return false;
    }
    let key = msg.wparam;
    if key == VK_SHIFT || key == VK_CONTROL || key == VK_MENU {
        // Shift moves the brush under the mouse to the grid; Ctrl and Alt
        // hide it.
        with(|m| m.refresh_ghost());
        // Bit 30 of lParam is set for auto-repeat.
        if msg.message == WM_SYSKEYDOWN && msg.lparam & (1 << 30) == 0 {
            LASSO_ALT.store(false, Relaxed);
        }
        return key == VK_MENU && msg.message == WM_SYSKEYUP && LASSO_ALT.swap(false, Relaxed);
    }
    if msg.message != WM_KEYDOWN {
        return false;
    }
    let (ctrl, shift) = (key_down(VK_CONTROL), key_down(VK_SHIFT));
    match key {
        VK_DELETE | VK_BACK => with(|m| m.delete()),
        KEY_Z if ctrl => with(|m| m.undo(!shift)),
        KEY_Y if ctrl => with(|m| m.undo(false)),
        KEY_G if ctrl => with(|m| m.group(!shift)),
        VK_ESCAPE => {
            if !with(|m| m.deselect()) {
                set_mode(false);
            }
        }
        VK_LEFT | VK_UP | VK_RIGHT | VK_DOWN => return with(|m| m.nudge(key, shift)),
        _ => return false,
    }
    true
}

/// Runs after the editor evaluates `code` in Ruby. Saves the sprites when
/// the editor saves the project, after the database and before the maps,
/// and forgets them when it opens a project.
pub fn after_eval(code: &[u8]) {
    match code.trim_ascii() {
        b"rpgvx_save" => save_all(),
        b"rpgvx_load" => {
            crate::log!("project loaded");
            with(|m| {
                *m = Mapper::default();
            });
        }
        _ => {}
    }
}

unsafe extern "system" fn view_proc(hwnd: HWND, msg: u32, wparam: usize, lparam: isize) -> isize {
    match catch_unwind(AssertUnwindSafe(|| on_view_message(hwnd, msg, wparam, lparam))) {
        Ok(Some(result)) => result,
        _ => CallWindowProcW(ORIG_PROC.load(Relaxed), hwnd, msg, wparam, lparam),
    }
}

/// Handles a message of the map view's window. None lets the editor handle
/// it.
unsafe fn on_view_message(hwnd: HWND, msg: u32, wparam: usize, lparam: isize) -> Option<isize> {
    let view = VIEW.load(Relaxed) as *const u8;
    if view.is_null() {
        return None;
    }
    // Capture and focus changes send messages to this window at once, so
    // the state is never borrowed while they happen.
    match msg {
        WM_MOUSEMOVE => {
            let point = to_map(hwnd, view, lparam)?;
            let dragging = with(|m| m.mouse_move(hwnd, point, wparam & MK_SHIFT != 0));
            // In the mode the brush under the mouse takes the place of the
            // editor's grid cursor. A right drag still copies map tiles to
            // the palette's brush.
            (dragging || (mode() && wparam & MK_RBUTTON == 0)).then_some(0)
        }
        WM_MOUSELEAVE => {
            with(|m| {
                m.tracking = false;
                m.hover = None;
                m.refresh_ghost();
            });
            None
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            if !mode() {
                return None;
            }
            SetFocus(hwnd);
            let point = to_map(hwnd, view, lparam)?;
            let keys = Keys { ctrl: wparam & MK_CONTROL != 0, shift: wparam & MK_SHIFT != 0, alt: key_down(VK_MENU) };
            if with(|m| m.press(view, point, keys)) {
                SetCapture(hwnd);
            }
            show_notice();
            Some(0)
        }
        WM_LBUTTONUP => {
            let dragged = with(|m| m.release(true));
            if !dragged && !mode() {
                return None;
            }
            if GetCapture() == hwnd {
                ReleaseCapture();
            }
            with(|m| m.refresh_ghost());
            Some(0)
        }
        WM_CAPTURECHANGED => {
            with(|m| m.release(false));
            None
        }
        _ => None,
    }
}

impl Mapper {
    /// The current map's sprites, read from its file the first time.
    fn map(&mut self) -> &mut MapSprites {
        let id = self.map_id;
        self.maps.entry(id).or_insert_with(|| load(id))
    }

    /// Selects `sprites`, repainting the outlines that change.
    fn select(&mut self, sprites: Vec<usize>) {
        let old = std::mem::replace(&mut self.selected, sprites);
        let Some(map) = self.maps.get(&self.map_id) else { return };
        let gone = old.iter().filter(|i| !self.selected.contains(i));
        let new = self.selected.iter().filter(|i| !old.contains(i));
        for s in gone.chain(new).filter_map(|&i| map.sprites.get(i)) {
            unsafe { invalidate(Some(s.rect())) };
        }
    }

    /// Where the brush under the mouse goes, if it shows.
    unsafe fn ghost_at(&self) -> Option<(i32, i32)> {
        if !mode() || self.drag.is_some() || key_down(VK_CONTROL) || key_down(VK_MENU) {
            return None;
        }
        let (x, y) = self.hover?;
        Some(place_at(x, y, key_down(VK_SHIFT)))
    }

    /// Repaints where the brush under the mouse was and where it is now.
    fn refresh_ghost(&mut self) {
        unsafe {
            invalidate(self.ghost.as_ref().map(Sprite::rect));
            let view = VIEW.load(Relaxed) as *const u8;
            if let (Some((x, y)), Some((w, h))) = (self.ghost_at(), palette::brush_size(view)) {
                invalidate(Some((x, y, w as i32 * T, h as i32 * T)));
            }
        }
    }

    fn items(&mut self, map_id: i32, names: &[String], flags: &[u16], shown: [bool; 2]) -> (Vec<Item>, Vec<Outline>, Vec<(i32, i32)>) {
        if map_id != self.map_id {
            self.map_id = map_id;
            self.selected.clear();
            self.drag = None;
            self.nudging = false;
        }
        self.ghost = None;
        self.shown = shown;
        if map_id <= 0 {
            return Default::default();
        }
        self.tileset.set_names(names);
        if self.tileset.flags != flags {
            self.tileset.flags = flags.to_vec();
        }
        let view = VIEW.load(Relaxed) as *const u8;
        if let Some((x, y)) = unsafe { self.ghost_at() } {
            let brush = unsafe { palette::brush(view) };
            if let Some(b) = brush.filter(|b| b.tiles.iter().flatten().any(|&id| self.tileset.draws(id))) {
                self.ghost = Some(Sprite { x, y, width: b.width, height: b.height, group: 0, tiles: b.tiles });
            }
        }
        let map = self.maps.entry(map_id).or_insert_with(|| load(map_id));
        // The brush under the mouse draws among the sprites where it would
        // go, after the ones placed.
        let all: Vec<&Sprite> = map.sprites.iter().chain(self.ghost.as_ref()).collect();
        let mut items = Vec::new();
        for i in draw_order(all.iter().copied()) {
            let s = all[i];
            let opacity = if i == map.sprites.len() { GHOST_OPACITY } else { 255 };
            for (layer, tiles) in self.tileset.split(&s.tiles).into_iter().enumerate() {
                if shown[layer] && tiles.iter().flatten().any(|&id| id != 0) {
                    let image = self.tileset.image(s.width, s.height, &tiles);
                    items.push(Item { x: s.x, y: s.y, opacity, blend: 0, depth: LAYERS[layer].depth, image });
                }
            }
        }
        let mut rects: Vec<Rect> = self.selected.iter().filter_map(|&i| map.sprites.get(i)).map(Sprite::rect).collect();
        let mut lasso = Vec::new();
        match &self.drag {
            Some(Drag::Area { points, lasso: true, .. }) => lasso = points.clone(),
            Some(Drag::Area { points, .. }) => rects.push(area_rect(points)),
            _ => {}
        }
        let outlines = rects.into_iter().map(|(x, y, width, height)| Outline { x, y, width, height }).collect();
        (items, outlines, lasso)
    }

    /// Follows the mouse at `point`, snapping dragged sprites to the grid
    /// when `snap` is true. True while it drags.
    unsafe fn mouse_move(&mut self, hwnd: HWND, point: (i32, i32), snap: bool) -> bool {
        if !self.tracking {
            let mut track = TRACKMOUSEEVENT { size: core::mem::size_of::<TRACKMOUSEEVENT>() as u32, flags: TME_LEAVE, hwnd, hover_time: 0 };
            self.tracking = TrackMouseEvent(&mut track) != 0;
        }
        self.hover = Some(point);
        let selection = match self.drag.as_mut() {
            None => {
                if mode() {
                    self.refresh_ghost();
                }
                return false;
            }
            Some(Drag::Move { anchor, grab, from, moved, .. }) => {
                let Some(map) = self.maps.get_mut(&self.map_id) else { return true };
                let (Some(&(_, ax, ay)), Some(sprite)) = (from.iter().find(|f| f.0 == *anchor), map.sprites.get(*anchor)) else { return true };
                let (mut x, mut y) = (point.0 - grab.0, point.1 - grab.1);
                if snap {
                    // The sprite under the mouse goes on the grid; the others
                    // keep their places around it.
                    (x, y) = (round_to_tile(x), round_to_tile(y));
                }
                if (sprite.x, sprite.y) == (x, y) {
                    return true;
                }
                if !*moved {
                    map.change();
                    *moved = true;
                }
                for &(i, fx, fy) in from.iter() {
                    let Some(sprite) = map.sprites.get_mut(i) else { continue };
                    invalidate(Some(sprite.rect()));
                    (sprite.x, sprite.y) = (fx + x - ax, fy + y - ay);
                    invalidate(Some(sprite.rect()));
                }
                mark_modified();
                return true;
            }
            Some(Drag::Area { points, lasso, kept, units }) => {
                let (first, last) = (points[0], points[points.len() - 1]);
                if *lasso {
                    if (point.0 - last.0).abs().max((point.1 - last.1).abs()) < LASSO_STEP {
                        return true;
                    }
                    points.push(point);
                    for (a, b) in [(last, first), (last, point), (point, first)] {
                        invalidate_line(a, b);
                    }
                } else {
                    invalidate_frame(area_rect(points));
                    points[1] = point;
                    invalidate_frame(area_rect(points));
                }
                let mut selection = kept.clone();
                for unit in units.iter().filter(|u| in_area(u.middle, points, *lasso)) {
                    selection.extend(unit.sprites.iter().filter(|i| !kept.contains(i)));
                }
                selection
            }
        };
        self.select(selection);
        true
    }

    /// Ends a drag, `done` when the mouse button was released. False when
    /// there was none.
    fn release(&mut self, done: bool) -> bool {
        match self.drag.take() {
            None => return false,
            Some(Drag::Move { anchor, moved: false, deselect: true, .. }) if done => {
                let unit = self.maps.get(&self.map_id).map(|m| unit_of(&m.sprites, anchor)).unwrap_or_default();
                let selection = self.selected.iter().copied().filter(|i| !unit.contains(i)).collect();
                self.select(selection);
            }
            Some(Drag::Area { points, lasso, .. }) => unsafe {
                if lasso {
                    for (i, &a) in points.iter().enumerate() {
                        invalidate_line(a, points[(i + 1) % points.len()]);
                    }
                } else {
                    invalidate_frame(area_rect(&points));
                }
            },
            Some(_) => {}
        }
        true
    }

    /// Handles a click at `point`, with `keys` held. Without Ctrl or Alt it
    /// places the brush, on the grid with Shift. With Ctrl on a sprite it
    /// starts moving the selection, and else it starts a selection drag.
    /// True when the mouse now drags.
    unsafe fn press(&mut self, view: *const u8, point: (i32, i32), keys: Keys) -> bool {
        self.nudging = false;
        if self.map_id <= 0 {
            return false;
        }
        if let Some(error) = self.map().error.clone() {
            self.notice = Some(format!("The parallax sprites of this map could not be read, so it cannot change.\n\n{}: {error}", sprites::file(self.map_id)));
            return false;
        }
        if keys.ctrl && !keys.alt {
            if let Some(hit) = self.pick(point) {
                self.grab(hit, point, keys.shift);
                return true;
            }
        }
        if keys.ctrl || keys.alt {
            let kept = if keys.shift { self.selected.clone() } else { Vec::new() };
            self.select(kept.clone());
            let units = units(&self.maps[&self.map_id].sprites, &self.tileset, self.shown);
            let points = if keys.alt { vec![point] } else { vec![point, point] };
            self.drag = Some(Drag::Area { points, lasso: keys.alt, kept, units });
            if keys.alt {
                LASSO_ALT.store(true, Relaxed);
            }
            return true;
        }
        self.select(Vec::new());
        let brush = palette::brush(view).filter(|b| b.tiles.iter().flatten().any(|&id| self.tileset.draws(id)));
        let Some(brush) = brush else {
            // Region mode, every tile left out, or only autotiles, which
            // sprites do not hold.
            MessageBeep(MB_ICONWARNING);
            return false;
        };
        let (x, y) = place_at(point.0, point.1, keys.shift);
        let sprite = Sprite { x, y, width: brush.width, height: brush.height, group: 0, tiles: brush.tiles };
        let rect = sprite.rect();
        let map = self.map();
        map.change();
        map.sprites.push(sprite);
        let index = map.sprites.len() - 1;
        self.selected = vec![index];
        self.drag = Some(Drag::Move { anchor: index, grab: (point.0 - x, point.1 - y), from: vec![(index, x, y)], moved: true, deselect: false });
        invalidate(self.ghost.as_ref().map(Sprite::rect));
        invalidate(Some(rect));
        mark_modified();
        true
    }

    /// Starts moving the selection with sprite `hit` under the mouse at
    /// `point`. The selection becomes `hit` and its group, unless `hit` is
    /// selected. With `add`, they join the selection instead, and if they
    /// were in it a release without moving deselects them.
    fn grab(&mut self, hit: usize, point: (i32, i32), add: bool) {
        let sprites = &self.maps[&self.map_id].sprites;
        let was_selected = self.selected.contains(&hit);
        let mut selection = if add || was_selected { self.selected.clone() } else { Vec::new() };
        for i in unit_of(sprites, hit) {
            if !selection.contains(&i) {
                selection.push(i);
            }
        }
        let from = selection.iter().map(|&i| (i, sprites[i].x, sprites[i].y)).collect();
        let grab = (point.0 - sprites[hit].x, point.1 - sprites[hit].y);
        self.select(selection);
        self.drag = Some(Drag::Move { anchor: hit, grab, from, moved: false, deselect: add && was_selected });
    }

    /// The sprite with the topmost visible pixel at `point`, of the layers
    /// shown.
    fn pick(&mut self, point: (i32, i32)) -> Option<usize> {
        let map = self.maps.get(&self.map_id)?;
        let order = draw_order(&map.sprites);
        for layer in [1, 0].into_iter().filter(|&l| self.shown[l]) {
            for &i in order.iter().rev() {
                let s = &map.sprites[i];
                let (_, _, width, height) = s.rect();
                let (x, y) = (point.0 - s.x, point.1 - s.y);
                if x < 0 || y < 0 || x >= width || y >= height {
                    continue;
                }
                let tiles = &self.tileset.split(&s.tiles)[layer];
                if tiles.iter().flatten().all(|&id| id == 0) {
                    continue;
                }
                let image = self.tileset.image(s.width, s.height, tiles);
                let pixels = image.at_zoom(0);
                if pixels.data[y as usize * pixels.width + x as usize] >> 24 != 0 {
                    return Some(i);
                }
            }
        }
        None
    }

    fn delete(&mut self) {
        self.nudging = false;
        self.drag = None;
        let mut selected = std::mem::take(&mut self.selected);
        if selected.is_empty() {
            unsafe { MessageBeep(MB_ICONWARNING) };
            return;
        }
        selected.sort_unstable();
        let map = self.map();
        map.change();
        for &i in selected.iter().rev() {
            if i >= map.sprites.len() {
                continue;
            }
            let sprite = map.sprites.remove(i);
            unsafe { invalidate(Some(sprite.rect())) };
        }
        mark_modified();
    }

    /// Puts the selected sprites in a new group, or with `join` false takes
    /// them out of their groups.
    fn group(&mut self, join: bool) {
        self.nudging = false;
        let selected = self.selected.clone();
        let Some(map) = self.maps.get_mut(&self.map_id) else {
            unsafe { MessageBeep(MB_ICONWARNING) };
            return;
        };
        let groups: Vec<u32> = selected.iter().filter_map(|&i| map.sprites.get(i)).map(|s| s.group).collect();
        // Two sprites or more, not already one group; or one sprite in a
        // group.
        let changes = if join { groups.len() > 1 && (groups[0] == 0 || groups.iter().any(|&g| g != groups[0])) } else { groups.iter().any(|&g| g != 0) };
        if !changes {
            unsafe { MessageBeep(MB_ICONWARNING) };
            return;
        }
        let group = if join { map.new_group() } else { 0 };
        map.change();
        for &i in &selected {
            if let Some(sprite) = map.sprites.get_mut(i) {
                sprite.group = group;
            }
        }
        mark_modified();
    }

    /// Undoes the last change of the current map, or when `back` is false
    /// redoes the last undone.
    fn undo(&mut self, back: bool) {
        self.selected.clear();
        self.drag = None;
        self.nudging = false;
        if self.map_id <= 0 {
            return;
        }
        let map = self.map();
        if if back { map.undo() } else { map.redo() } {
            mark_modified();
            overlay::redraw();
        } else {
            unsafe { MessageBeep(MB_ICONWARNING) };
        }
    }

    /// Deselects the selected sprites. False when none is.
    fn deselect(&mut self) -> bool {
        let any = !self.selected.is_empty();
        self.select(Vec::new());
        any
    }

    /// Moves the selected sprites by arrow `key`, a tile when `tile` is
    /// true. False when no sprite is selected.
    fn nudge(&mut self, key: usize, tile: bool) -> bool {
        if self.selected.is_empty() {
            return false;
        }
        let step = if tile { T } else { 1 };
        let (dx, dy) = match key {
            VK_LEFT => (-step, 0),
            VK_RIGHT => (step, 0),
            VK_UP => (0, -step),
            _ => (0, step),
        };
        let nudging = std::mem::replace(&mut self.nudging, true);
        let selected = self.selected.clone();
        let map = self.map();
        if !nudging {
            map.change();
        }
        for &i in &selected {
            let Some(sprite) = map.sprites.get_mut(i) else { continue };
            unsafe { invalidate(Some(sprite.rect())) };
            sprite.x += dx;
            sprite.y += dy;
            unsafe { invalidate(Some(sprite.rect())) };
        }
        mark_modified();
        true
    }
}

/// Sprite `index` of `sprites` and the others of its group.
fn unit_of(sprites: &[Sprite], index: usize) -> Vec<usize> {
    match sprites[index].group {
        0 => vec![index],
        group => (0..sprites.len()).filter(|&i| sprites[i].group == group).collect(),
    }
}

/// The sprites and groups of `sprites`, with the middle of their tiles on
/// the layers `shown`. Those with no such tile are left out.
fn units(sprites: &[Sprite], tileset: &Tileset, shown: [bool; 2]) -> Vec<Unit> {
    let mut units: Vec<(Vec<usize>, Option<Rect>)> = Vec::new();
    let mut groups = HashMap::new();
    for (i, s) in sprites.iter().enumerate() {
        let unit = match s.group {
            0 => None,
            group => groups.get(&group).copied(),
        };
        let unit = unit.unwrap_or_else(|| {
            units.push((Vec::new(), None));
            if s.group != 0 {
                groups.insert(s.group, units.len() - 1);
            }
            units.len() - 1
        });
        let (members, bounds) = &mut units[unit];
        members.push(i);
        let [below, above] = tileset.split(&s.tiles);
        let draws = |tile: &Tile| tile.iter().any(|&id| id != 0);
        for (k, (b, a)) in below.iter().zip(&above).enumerate() {
            if (shown[0] && draws(b)) || (shown[1] && draws(a)) {
                let tile = (s.x + (k % s.width) as i32 * T, s.y + (k / s.width) as i32 * T, T, T);
                *bounds = Some(bounds.map_or(tile, |b| union(b, tile)));
            }
        }
    }
    let middle = |(x, y, w, h): Rect| (x as f64 + w as f64 / 2.0, y as f64 + h as f64 / 2.0);
    units.into_iter().filter_map(|(sprites, bounds)| Some(Unit { sprites, middle: middle(bounds?) })).collect()
}

fn union(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.0.min(b.0), a.1.min(b.1));
    (x, y, (a.0 + a.2).max(b.0 + b.2) - x, (a.1 + a.3).max(b.1 + b.3) - y)
}

/// The rectangle with corners at the first two `points`.
fn area_rect(points: &[(i32, i32)]) -> Rect {
    let ((ax, ay), (bx, by)) = (points[0], points[1]);
    (ax.min(bx), ay.min(by), (ax - bx).abs(), (ay - by).abs())
}

/// True when `point` is in the rectangle of the first two `points`, or with
/// `lasso` inside the closed line through all of them.
fn in_area((x, y): (f64, f64), points: &[(i32, i32)], lasso: bool) -> bool {
    if !lasso {
        let (left, top, w, h) = area_rect(points);
        return x >= left as f64 && x <= (left + w) as f64 && y >= top as f64 && y <= (top + h) as f64;
    }
    // Crossings of a ray going right from the point: odd is inside.
    let mut inside = false;
    for (i, &(ax, ay)) in points.iter().enumerate() {
        let (bx, by) = points[(i + 1) % points.len()];
        let (ax, ay, bx, by) = (ax as f64, ay as f64, bx as f64, by as f64);
        if (ay > y) != (by > y) && x < ax + (y - ay) * (bx - ax) / (by - ay) {
            inside = !inside;
        }
    }
    inside
}

/// The top left corner of a brush placed with the mouse at (`x`, `y`): its
/// first tile centered on the mouse, or with `snap` the grid square under
/// it.
fn place_at(x: i32, y: i32, snap: bool) -> (i32, i32) {
    if snap {
        (x.div_euclid(T) * T, y.div_euclid(T) * T)
    } else {
        (x - T / 2, y - T / 2)
    }
}

fn round_to_tile(v: i32) -> i32 {
    (v + T / 2).div_euclid(T) * T
}

unsafe fn tile_size(view: *const u8) -> Option<i32> {
    let tile = *(view.add(overlay::VIEW_TILE_SIZE) as *const i32);
    [32, 16, 8, 4].contains(&tile).then_some(tile)
}

/// The map pixel at the client point in `lparam`.
unsafe fn to_map(hwnd: HWND, view: *const u8, lparam: isize) -> Option<(i32, i32)> {
    let tile = tile_size(view)?;
    let (x, y) = (lparam as i16 as i32 + GetScrollPos(hwnd, SB_HORZ), (lparam >> 16) as i16 as i32 + GetScrollPos(hwnd, SB_VERT));
    Some(((x * T).div_euclid(tile), (y * T).div_euclid(tile)))
}

/// Repaints the cells under `rect` of the map view. Whole cells, because
/// the passage shown in a cell depends on the tiles over it.
unsafe fn invalidate(rect: Option<Rect>) {
    let (hwnd, view) = (VIEW_HWND.load(Relaxed) as HWND, VIEW.load(Relaxed) as *const u8);
    let (Some((x, y, w, h)), false, false) = (rect, hwnd.is_null(), view.is_null()) else { return };
    let Some(tile) = tile_size(view) else { return };
    let (sx, sy) = (GetScrollPos(hwnd, SB_HORZ), GetScrollPos(hwnd, SB_VERT));
    // Map pixels to client pixels, on cell edges.
    let cell = |v: i32, round_up: i32| (v + round_up * (T - 1)).div_euclid(T) * tile;
    // One pixel more on each side, for the selection's outline.
    let rect = RECT { left: cell(x, 0) - sx - 1, top: cell(y, 0) - sy - 1, right: cell(x + w, 1) - sx + 1, bottom: cell(y + h, 1) - sy + 1 };
    InvalidateRect(hwnd, &rect, 0);
}

/// Repaints the line from `a` to `b`, as the lasso draws it.
unsafe fn invalidate_line(a: (i32, i32), b: (i32, i32)) {
    let m = LINE_MARGIN;
    invalidate(Some((a.0.min(b.0) - m, a.1.min(b.1) - m, (a.0 - b.0).abs() + 2 * m, (a.1 - b.1).abs() + 2 * m)));
}

/// Repaints the edges of `rect`, where its outline is.
unsafe fn invalidate_frame((x, y, w, h): Rect) {
    let m = LINE_MARGIN;
    for edge in [(x, y, w, m), (x, y + h - m, w, m), (x, y, m, h), (x + w - m, y, m, h)] {
        invalidate(Some(edge));
    }
}

/// Marks the project changed, so that the editor saves it.
fn mark_modified() {
    let view = VIEW.load(Relaxed) as *const u8;
    if !view.is_null() {
        unsafe { palette::set_modified(view) };
    }
}

unsafe fn message_box(text: &str, icon: u32) {
    let view = VIEW_HWND.load(Relaxed) as HWND;
    let owner = if view.is_null() { view } else { GetAncestor(view, GA_ROOT) };
    MessageBoxW(owner, wide(text).as_ptr(), wide(CAPTION).as_ptr(), icon);
}

fn show_notice() {
    if let Some(text) = with(|m| m.notice.take()) {
        unsafe { message_box(&text, MB_ICONWARNING) };
    }
}

/// Map `map_id`'s sprites from its file.
fn load(map_id: i32) -> MapSprites {
    let text = crate::ruby::get_string(&sprites::load_expr(map_id)).unwrap_or_else(|| "!Ruby gave no answer".into());
    match sprites::parse(&text) {
        Ok(map) => {
            crate::log!("map {map_id}: {} sprites", map.sprites.len());
            map
        }
        Err(error) => {
            crate::log!("map {map_id}: could not read {}: {error}", sprites::file(map_id));
            let mut map = MapSprites::new(Vec::new());
            map.error = Some(error);
            map
        }
    }
}

/// Saves every map read since the project opened whose sprites changed
/// since the last save, or whose tileset changed in a way that changes their
/// images or regions (see sprites::signature). Maps with the tag get their
/// regions checked in any case.
fn save_all() {
    let maps: Vec<(i32, Vec<Sprite>, Option<Saved>, bool)> = with(|m| {
        let saved = |s: &MapSprites| Some(Saved { signature: s.signature.clone()?, blocked: s.blocked.clone() });
        m.maps.iter().filter(|(_, s)| s.error.is_none()).map(|(&id, s)| (id, s.sprites.clone(), saved(s), s.dirty)).collect()
    });
    let mut errors = Vec::new();
    for (id, list, saved, dirty) in maps {
        if !dirty && saved.is_none() {
            // No sprites and no file.
            continue;
        }
        match save_map(id, &list, saved.filter(|_| !dirty)) {
            Ok(saved) => with(|m| {
                if let Some(s) = m.maps.get_mut(&id) {
                    s.dirty = false;
                    s.signature = Some(saved.signature);
                    s.blocked = saved.blocked;
                }
            }),
            Err(error) => {
                crate::log!("map {id}: could not save the sprites: {error}");
                errors.push(format!("Map {id}: {error}"));
            }
        }
    }
    if !errors.is_empty() {
        unsafe { message_box(&format!("The parallax sprites were not saved.\n\n{}", errors.join("\n")), MB_ICONERROR) };
    }
}

/// What a save leaves for the next one to compare with.
struct Saved {
    signature: String,
    /// See MapSprites::blocked.
    blocked: Option<Vec<[usize; 2]>>,
}

/// Runs `code`, whose value is a string that starts with "!" for an error.
fn run_ruby(code: &str) -> Result<String, String> {
    let answer = crate::ruby::get_string(code).ok_or("Ruby gave no answer")?;
    match answer.strip_prefix('!') {
        Some(error) => Err(error.to_string()),
        None => Ok(answer),
    }
}

/// Saves map `id`'s sprites, `list`: their images, fog blocks and file when
/// they or the tileset changed since `saved`, then the regions of the cells
/// they block when the map has the tag. `saved` is None when the sprites
/// changed.
fn save_map(id: i32, list: &[Sprite], saved: Option<Saved>) -> Result<Saved, String> {
    let info = run_ruby(&format!(
        "begin; m = $data_maps[{id}] || load_data(sprintf('Data/Map%03d.rvdata2', {id})); t = $data_tilesets[m.tileset_id]; [m.width, m.height, m.note.to_s.downcase.include?('{TAG}') ? 1 : 0, t.flags._dump(0).unpack('H*')[0], t.tileset_names.join('|')].join(','); rescue Exception => e; '!' + e.message.to_s; end"
    ))?;
    let mut parts = info.splitn(5, ',');
    let mut number = || parts.next().and_then(|v| v.parse::<usize>().ok()).filter(|&v| v > 0).ok_or(format!("the map's size is {info:?}"));
    let (width, height) = (number()?, number()?);
    let tagged = parts.next() == Some("1");
    let flags = parts.next().and_then(Table::from_hex).ok_or("could not read the tileset's flags")?.data;
    let names: Vec<String> = parts.next().unwrap_or_default().split('|').map(String::from).collect();
    let signature = sprites::signature(list, &names, &flags);
    let saved = saved.filter(|s| s.signature == signature);
    let mut blocked = saved.as_ref().and_then(|s| s.blocked.clone());
    if saved.is_none() || (tagged && blocked.is_none()) {
        let mut tileset = Tileset::default();
        tileset.flags = flags;
        tileset.set_names(&names);
        if saved.is_none() {
            let started = unsafe { GetTickCount() };
            save_images(id, list, &mut tileset, (width, height), &signature)?;
            crate::log!("map {id}: saved {} sprites in {} ms", list.len(), unsafe { GetTickCount() }.wrapping_sub(started));
        }
        let all: Vec<&Sprite> = list.iter().collect();
        let cells = passage::blocked(&all, &tileset.flags, width, height, |id| tileset.is_sparse(id));
        blocked = Some((0..cells.len()).filter(|&i| cells[i]).map(|i| [i % width, i / width]).collect());
    }
    if let Some(blocked) = blocked.as_ref().filter(|_| tagged) {
        mark_regions(id, blocked)?;
    }
    Ok(Saved { signature, blocked })
}

/// Draws the layers of map `id`, `size` cells large, to images, puts their
/// fog blocks in the map's note, and saves the map and the sprites' file.
fn save_images(id: i32, list: &[Sprite], tileset: &mut Tileset, size: (usize, usize), signature: &str) -> Result<(), String> {
    let split: Vec<_> = list.iter().map(|s| tileset.split(&s.tiles)).collect();
    let order = draw_order(list);
    let mut layers = Vec::new();
    // Images of layers with no tiles left, deleted once the note no longer
    // names them.
    let mut emptied = Vec::new();
    for layer in 0..LAYERS.len() {
        let path = Path::new(FOGS).join(format!("{}.png", fog_name(id, layer)));
        let drawn: Vec<usize> = order.iter().copied().filter(|&i| split[i][layer].iter().flatten().any(|&id| id != 0)).collect();
        if drawn.is_empty() {
            if path.exists() {
                emptied.push(path);
            }
            continue;
        }
        let mut pixels = Pixels::new(size.0 * TILE, size.1 * TILE);
        for i in drawn {
            let s = &list[i];
            let image = tileset.image(s.width, s.height, &split[i][layer]);
            let src = image.at_zoom(0);
            pixels.draw(s.x as i64, s.y as i64, src, 0, 0, src.width, src.height);
        }
        std::fs::create_dir_all(FOGS).map_err(|e| format!("{FOGS}: {e}"))?;
        pixels.save(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        layers.push(layer);
    }
    let blocks: Vec<String> = layers
        .iter()
        .enumerate()
        .map(|(i, &layer)| {
            format!(
                r#""<fog effect>\r\nid: #{{top + {n}}}\r\nname: \"{name}\"\r\nopacity: 255\r\nmove: 32\r\ndepth: {depth}\r\n</fog effect>""#,
                n = i + 1,
                name = fog_name(id, layer),
                depth = LAYERS[layer].depth
            )
        })
        .collect();
    // The note loses the blocks of the last save and gets the new ones at
    // its end, with ids after the other fogs'.
    let ours = format!(r#"(?:\r?\n)?<fog effect>(?:[^<]|<[^\/])*?name: *"Parallax{id:03}_(?:Below|Above)"(?:[^<]|<[^\/])*<\/fog effect>"#);
    run_ruby(&format!(
        r#"begin; m = $data_maps[{id}] || load_data(sprintf('Data/Map%03d.rvdata2', {id})); n = m.note.to_s.gsub(/{ours}/i, ''); top = n.scan(/<fog effect>((?:[^<]|<[^\/])*)<\/fog effect>/i).map {{ |b| b[0][/id: *(\d+)/i, 1].to_i }}.max || 0; b = [{blocks}]; unless b.empty?; n += "\r\n" unless n.empty? || n.end_with?("\n"); n += b.join("\r\n"); end; m.note = n; save_data(m, sprintf('Data/Map%03d.rvdata2', {id})); {save}; 'ok'; rescue Exception => e; '!' + e.message.to_s; end"#,
        blocks = blocks.join(", "),
        save = sprites::save_code(id, list, signature),
    ))?;
    for path in emptied {
        std::fs::remove_file(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        crate::log!("map {id}: deleted {}, its layer has no tiles", path.display());
    }
    Ok(())
}

/// Gives the cells `blocked` of map `id` the region that blocks the player,
/// and gives the cells it did so before and that are free now the region they
/// had, which the sprites' file keeps. Regions set by hand stay, 19 too. The
/// shadow in the low byte stays. The table changes in place, as the editor
/// paints on it.
fn mark_regions(id: i32, blocked: &[[usize; 2]]) -> Result<(), String> {
    let changed = run_ruby(&regions_code(id, blocked))?;
    if changed != "0/0" {
        crate::log!("map {id}: region {BLOCK_REGION} set/cleared in {changed} cells");
        overlay::redraw();
    }
    Ok(())
}

/// The Ruby code of `mark_regions`. Its value is how many cells it set and
/// cleared, separated by a slash.
fn regions_code(id: i32, blocked: &[[usize; 2]]) -> String {
    let (map, file) = (format!("Data/Map{id:03}.rvdata2"), sprites::file(id));
    format!(
        "begin; m = $data_maps[{id}] || load_data('{map}'); t = m.data; d = load_data('{file}'); old = d['regions'] || {{}}; now = {{}}; set = 0; cleared = 0; \
         region = lambda {{ |c| t[c[0], c[1], 3] >> 8 }}; \
         put = lambda {{ |c, r| t[c[0], c[1], 3] = r << 8 | t[c[0], c[1], 3] & 0xff }}; \
         {blocked:?}.each {{ |c| r = region.call(c); now[c] = r == {BLOCK_REGION} && old.key?(c) ? old[c] : r; if r != {BLOCK_REGION}; put.call(c, {BLOCK_REGION}); set += 1; end }}; \
         old.each {{ |c, r| next if now.key?(c) || c[0] >= t.xsize || c[1] >= t.ysize || r == {BLOCK_REGION} || region.call(c) != {BLOCK_REGION}; put.call(c, r); cleared += 1 }}; \
         save_data(m, '{map}') if set + cleared > 0; if now != old; d['regions'] = now; save_data(d, '{file}'); end; \"#{{set}}/#{{cleared}}\"; rescue Exception => e; '!' + e.message.to_s; end"
    )
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brush_goes_centered_on_the_mouse_or_on_the_grid_square() {
        assert_eq!(place_at(40, 70, false), (24, 54));
        assert_eq!(place_at(40, 70, true), (32, 64));
        assert_eq!(place_at(-1, 0, true), (-32, 0));
    }

    #[test]
    fn dragging_with_shift_rounds_to_the_nearest_tile() {
        assert_eq!(round_to_tile(15), 0);
        assert_eq!(round_to_tile(16), 32);
        assert_eq!(round_to_tile(-17), -32);
    }

    #[test]
    fn fog_names_pad_the_map_id() {
        assert_eq!(fog_name(7, 0), "Parallax007_Below");
        assert_eq!(fog_name(1234, 1), "Parallax1234_Above");
    }

    const CTRL: Keys = Keys { ctrl: true, shift: false, alt: false };
    const CTRL_SHIFT: Keys = Keys { ctrl: true, shift: true, alt: false };
    const ALT: Keys = Keys { ctrl: false, shift: false, alt: true };

    /// A mapper on map 1 with a sprite of one opaque tile at each (x, y) of
    /// `at`, in the group given with it.
    fn mapper(at: &[(i32, i32, u32)]) -> Mapper {
        let sprites = at.iter().map(|&(x, y, group)| Sprite { x, y, width: 1, height: 1, group, tiles: vec![[0, 0, 1]] }).collect();
        let mut m = Mapper { map_id: 1, tileset: Tileset::opaque(vec![0; 2048]), shown: [true, true], ..Default::default() };
        m.maps.insert(1, MapSprites::new(sprites));
        m
    }

    /// Presses the button at the first of `points` with `keys` held, moves
    /// the mouse through the others, with `snap` as Shift, and releases it.
    fn drag(m: &mut Mapper, keys: Keys, points: &[(i32, i32)], snap: bool) {
        unsafe {
            m.press(core::ptr::null(), points[0], keys);
            for &point in &points[1..] {
                m.mouse_move(core::ptr::null_mut(), point, snap);
            }
        }
        m.release(true);
    }

    fn selected(m: &Mapper) -> Vec<usize> {
        let mut selected = m.selected.clone();
        selected.sort_unstable();
        selected
    }

    fn places(m: &Mapper) -> Vec<(i32, i32)> {
        m.maps[&1].sprites.iter().map(|s| (s.x, s.y)).collect()
    }

    fn groups(m: &Mapper) -> Vec<u32> {
        m.maps[&1].sprites.iter().map(|s| s.group).collect()
    }

    #[test]
    fn rectangle_selects_the_sprites_whose_middle_is_inside_with_their_groups() {
        let mut m = mapper(&[(0, 0, 0), (64, 0, 5), (128, 0, 5), (0, 96, 0)]);
        // Over the first sprite's corner, short of its middle.
        drag(&mut m, CTRL, &[(-10, -10), (10, 10)], false);
        assert_eq!(selected(&m), Vec::<usize>::new());
        // A group counts by the middle of all its tiles, (112, 16).
        drag(&mut m, CTRL, &[(-10, -10), (100, 40)], false);
        assert_eq!(selected(&m), [0]);
        drag(&mut m, CTRL, &[(-10, -10), (120, 40)], false);
        assert_eq!(selected(&m), [0, 1, 2]);
        // Shrinking the rectangle drops them again.
        drag(&mut m, CTRL, &[(-10, -10), (120, 40), (20, 40)], false);
        assert_eq!(selected(&m), [0]);
        assert_eq!(places(&m), [(0, 0), (64, 0), (128, 0), (0, 96)]);
    }

    #[test]
    fn lasso_selects_what_is_inside_its_line() {
        let mut m = mapper(&[(0, 0, 0), (64, 0, 0), (128, 0, 0)]);
        // A U whose notch holds the middle sprite.
        let u = [(0, 0), (0, 40), (170, 40), (170, 0), (120, 0), (120, 30), (50, 30), (50, 0)];
        drag(&mut m, ALT, &u, false);
        assert_eq!(selected(&m), [0, 2]);
        assert!(LASSO_ALT.swap(false, Relaxed));
    }

    #[test]
    fn shift_adds_to_the_selection() {
        let mut m = mapper(&[(0, 0, 0), (64, 0, 0), (128, 0, 0)]);
        drag(&mut m, CTRL, &[(-10, -10), (40, 40)], false);
        drag(&mut m, CTRL_SHIFT, &[(120, -10), (170, 40)], false);
        assert_eq!(selected(&m), [0, 2]);
        drag(&mut m, Keys { shift: true, ..ALT }, &[(60, -5), (60, 40), (100, 40), (100, -5)], false);
        assert_eq!(selected(&m), [0, 1, 2]);
        // Without Shift a new drag starts over.
        drag(&mut m, CTRL, &[(120, -10), (170, 40)], false);
        assert_eq!(selected(&m), [2]);
    }

    #[test]
    fn dragging_a_selected_sprite_moves_the_selection_and_undoes_as_one() {
        let mut m = mapper(&[(0, 0, 0), (64, 0, 0), (128, 0, 0)]);
        drag(&mut m, CTRL, &[(-10, -10), (40, 40)], false);
        drag(&mut m, CTRL_SHIFT, &[(120, -10), (170, 40)], false);
        // Grabbed at (2, 5) of the third sprite. With Shift it goes to the
        // nearest tile, (160, 0), and the first keeps its place beside it.
        drag(&mut m, CTRL, &[(130, 5), (140, 10), (150, 20)], true);
        assert_eq!(places(&m), [(32, 0), (64, 0), (160, 0)]);
        assert_eq!(selected(&m), [0, 2]);
        m.undo(true);
        assert_eq!(places(&m), [(0, 0), (64, 0), (128, 0)]);
    }

    #[test]
    fn ctrl_click_selects_the_sprite_and_its_group() {
        let mut m = mapper(&[(0, 0, 0), (64, 0, 3), (128, 0, 3)]);
        drag(&mut m, CTRL, &[(70, 5), (71, 6)], false);
        assert_eq!(selected(&m), [1, 2]);
        assert_eq!(places(&m), [(0, 0), (65, 1), (129, 1)]);
        // On a sprite not selected, without Shift, the selection is replaced.
        drag(&mut m, CTRL, &[(5, 5)], false);
        assert_eq!(selected(&m), [0]);
    }

    #[test]
    fn ctrl_shift_click_on_a_selected_sprite_deselects_it_unless_it_moves() {
        let mut m = mapper(&[(0, 0, 0), (64, 0, 3), (128, 0, 3)]);
        drag(&mut m, CTRL, &[(-10, -10), (170, 40)], false);
        drag(&mut m, CTRL_SHIFT, &[(70, 5)], false);
        assert_eq!(selected(&m), [0]);
        drag(&mut m, CTRL_SHIFT, &[(70, 5)], false);
        assert_eq!(selected(&m), [0, 1, 2]);
        drag(&mut m, CTRL_SHIFT, &[(70, 5), (72, 5)], false);
        assert_eq!(selected(&m), [0, 1, 2]);
        assert_eq!(places(&m), [(2, 0), (66, 0), (130, 0)]);
    }

    #[test]
    fn ctrl_g_groups_and_ctrl_shift_g_ungroups() {
        let mut m = mapper(&[(0, 0, 0), (64, 0, 0), (128, 0, 0)]);
        drag(&mut m, CTRL, &[(-10, -10), (100, 40)], false);
        m.group(true);
        let joined = groups(&m);
        assert!(joined[0] != 0 && joined[0] == joined[1] && joined[2] == 0);
        // Already one group.
        m.group(true);
        assert_eq!(groups(&m), joined);
        // A click on one now selects both.
        drag(&mut m, CTRL, &[(5, 5)], false);
        assert_eq!(selected(&m), [0, 1]);
        m.group(false);
        assert_eq!(groups(&m), [0, 0, 0]);
        m.undo(true);
        assert_eq!(groups(&m), joined);
    }

    #[test]
    fn delete_removes_all_the_selected_sprites() {
        let mut m = mapper(&[(0, 0, 0), (64, 0, 0), (128, 0, 0)]);
        drag(&mut m, CTRL, &[(-10, -10), (40, 40)], false);
        drag(&mut m, CTRL_SHIFT, &[(120, -10), (170, 40)], false);
        m.delete();
        assert_eq!(places(&m), [(64, 0)]);
        m.undo(true);
        assert_eq!(places(&m), [(0, 0), (64, 0), (128, 0)]);
    }
}
