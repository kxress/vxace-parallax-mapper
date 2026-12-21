// The parallax mapper: a mode in which a click on the map view places the
// tile palette's brush as a sprite, a block of tiles at any pixel, instead
// of painting tiles. A sprite's tiles with the star in the tileset's flags
// go above the player, the others below it, as RPG Maker draws them. A
// sprite lower on the map covers the ones above it (sprites::draw_order).
// Saving the project draws all the tiles below the player to one image in
// Graphics/Fogs and those above it to another, and adds a fog block for
// each to the map's note, for Victor Engine's Fog and Overlay script. A
// layer with no tiles has neither. The save also writes, for the game
// script, which tiles are in each map cell (passage::cells).
//
// In the mode, on the map view:
// - a click places the brush with its top left tile centered on the mouse,
//   or with Shift held on the grid; the sprite follows the mouse until the
//   button is released
// - Ctrl+click picks the topmost sprite under the mouse and drags it, again
//   on the grid with Shift held
// - Delete removes the selected sprite, the arrows move it a pixel or, with
//   Shift, a tile, Ctrl+Z undoes, Ctrl+Y redoes, and Esc deselects or
//   leaves the mode.

use crate::fog_image::Pixels;
use crate::overlay::{self, Item, Outline};
use crate::palette;
use crate::passage::{self, Table};
use crate::sprites::{self, draw_order, MapSprites, Sprite};
use crate::sys::*;
use crate::tileset::{Tileset, TILE};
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
const KEY_Y: usize = 0x59;
const KEY_Z: usize = 0x5a;

/// Clicks on the map view place sprites.
static MODE: AtomicBool = AtomicBool::new(false);
/// The main map view: its C++ object and its window.
static VIEW: AtomicUsize = AtomicUsize::new(0);
static VIEW_HWND: AtomicUsize = AtomicUsize::new(0);
/// The map view's window procedure before this one.
static ORIG_PROC: AtomicUsize = AtomicUsize::new(0);

/// Left, top, width and height in map pixels.
type Rect = (i32, i32, i32, i32);

struct Drag {
    index: usize,
    /// The mouse's offset from the sprite's top left corner.
    grab: (i32, i32),
    /// The sprite moved, so undo has the place it started from.
    moved: bool,
}

#[derive(Default)]
struct Mapper {
    maps: HashMap<i32, MapSprites>,
    /// The map the map view shows, as of its last paint.
    map_id: i32,
    tileset: Tileset,
    /// The selected sprite of the current map.
    selected: Option<usize>,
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
        m.selected = None;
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
/// layers `shown`, below and above the player, the brush under the mouse and
/// the selected sprite's outline.
pub fn items(map_id: i32, tileset: &[String], flags: &[u16], shown: [bool; 2]) -> (Vec<Item>, Vec<Outline>) {
    with(|m| m.items(map_id, tileset, flags, shown))
}

/// The directions the tiles of map `map_id`'s sprites, and of the brush
/// under the mouse as the last `items` drew it, block in each cell of the
/// `width` by `height` map, with the tileset's `flags`. See
/// passage::passage.
pub fn passage(map_id: i32, flags: &[u16], width: usize, height: usize) -> Vec<Option<u8>> {
    with(|m| {
        let placed = m.maps.get(&map_id).map_or(&[][..], |s| s.sprites.as_slice());
        let all: Vec<&Sprite> = placed.iter().chain(m.ghost.as_ref()).collect();
        passage::passage(&passage::cells(&all, flags, width, height), flags)
    })
}

/// Handles a key for the mode while the map view has the focus. True when
/// the editor must not see it.
pub unsafe fn on_key(msg: &MSG) -> bool {
    if !mode() || msg.hwnd as usize != VIEW_HWND.load(Relaxed) {
        return false;
    }
    let key = msg.wparam;
    if key == VK_SHIFT || key == VK_CONTROL {
        // Shift moves the brush under the mouse to the grid; Ctrl hides it.
        with(|m| m.refresh_ghost());
        return false;
    }
    if msg.message != WM_KEYDOWN {
        return false;
    }
    let (ctrl, shift) = (key_down(VK_CONTROL), key_down(VK_SHIFT));
    match key {
        VK_DELETE | VK_BACK => with(|m| m.delete()),
        KEY_Z if ctrl => with(|m| m.undo(!shift)),
        KEY_Y if ctrl => with(|m| m.undo(false)),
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
            if with(|m| m.press(view, point, wparam & MK_CONTROL != 0, wparam & MK_SHIFT != 0)) {
                SetCapture(hwnd);
            }
            show_notice();
            Some(0)
        }
        WM_LBUTTONUP => {
            let dragged = with(|m| m.drag.take().is_some());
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
            with(|m| m.drag = None);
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

    fn selected_rect(&self) -> Option<Rect> {
        let map = self.maps.get(&self.map_id)?;
        Some(map.sprites.get(self.selected?)?.rect())
    }

    /// Where the brush under the mouse goes, if it shows.
    unsafe fn ghost_at(&self) -> Option<(i32, i32)> {
        if !mode() || self.drag.is_some() || key_down(VK_CONTROL) {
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

    fn items(&mut self, map_id: i32, names: &[String], flags: &[u16], shown: [bool; 2]) -> (Vec<Item>, Vec<Outline>) {
        if map_id != self.map_id {
            self.map_id = map_id;
            self.selected = None;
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
                self.ghost = Some(Sprite { x, y, width: b.width, height: b.height, tiles: b.tiles });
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
        let outlines = self.selected_rect().map(|(x, y, width, height)| Outline { x, y, width, height });
        (items, outlines.into_iter().collect())
    }

    /// Follows the mouse at `point`, snapping a dragged sprite to the grid
    /// when `snap` is true. True while it drags a sprite.
    unsafe fn mouse_move(&mut self, hwnd: HWND, point: (i32, i32), snap: bool) -> bool {
        if !self.tracking {
            let mut track = TRACKMOUSEEVENT { size: core::mem::size_of::<TRACKMOUSEEVENT>() as u32, flags: TME_LEAVE, hwnd, hover_time: 0 };
            self.tracking = TrackMouseEvent(&mut track) != 0;
        }
        self.hover = Some(point);
        let Some(drag) = self.drag.as_mut() else {
            if mode() {
                self.refresh_ghost();
            }
            return false;
        };
        let (mut x, mut y) = (point.0 - drag.grab.0, point.1 - drag.grab.1);
        if snap {
            (x, y) = (round_to_tile(x), round_to_tile(y));
        }
        let Some(map) = self.maps.get_mut(&self.map_id) else { return true };
        let Some(sprite) = map.sprites.get(drag.index) else { return true };
        if (sprite.x, sprite.y) == (x, y) {
            return true;
        }
        let old = sprite.rect();
        if !drag.moved {
            map.change();
            drag.moved = true;
        }
        let sprite = &mut map.sprites[drag.index];
        (sprite.x, sprite.y) = (x, y);
        invalidate(Some(old));
        invalidate(Some(sprite.rect()));
        mark_modified();
        true
    }

    /// Places the brush at `point`, on the grid when `snap` is true, or when
    /// `pick` is true picks a sprite there. True when a sprite now follows
    /// the mouse.
    unsafe fn press(&mut self, view: *const u8, point: (i32, i32), pick: bool, snap: bool) -> bool {
        self.nudging = false;
        invalidate(self.selected_rect());
        self.selected = None;
        if self.map_id <= 0 {
            return false;
        }
        if let Some(error) = self.map().error.clone() {
            self.notice = Some(format!("The parallax sprites of this map could not be read, so it cannot change.\n\n{}: {error}", sprites::file(self.map_id)));
            return false;
        }
        if pick {
            self.selected = self.pick(point);
            let Some((x, y, ..)) = self.selected_rect() else { return false };
            self.drag = Some(Drag { index: self.selected.unwrap(), grab: (point.0 - x, point.1 - y), moved: false });
            invalidate(self.selected_rect());
            return true;
        }
        let brush = palette::brush(view).filter(|b| b.tiles.iter().flatten().any(|&id| self.tileset.draws(id)));
        let Some(brush) = brush else {
            // Region mode, or only autotiles, which sprites do not hold.
            MessageBeep(MB_ICONWARNING);
            return false;
        };
        let (x, y) = place_at(point.0, point.1, snap);
        let sprite = Sprite { x, y, width: brush.width, height: brush.height, tiles: brush.tiles };
        let rect = sprite.rect();
        let map = self.map();
        map.change();
        map.sprites.push(sprite);
        let index = map.sprites.len() - 1;
        self.selected = Some(index);
        self.drag = Some(Drag { index, grab: (point.0 - x, point.1 - y), moved: true });
        invalidate(self.ghost.as_ref().map(Sprite::rect));
        invalidate(Some(rect));
        mark_modified();
        true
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
        let Some(index) = self.selected.take() else {
            unsafe { MessageBeep(MB_ICONWARNING) };
            return;
        };
        let map = self.map();
        if index < map.sprites.len() {
            map.change();
            let sprite = map.sprites.remove(index);
            unsafe { invalidate(Some(sprite.rect())) };
            mark_modified();
        }
    }

    /// Undoes the last change of the current map, or when `back` is false
    /// redoes the last undone.
    fn undo(&mut self, back: bool) {
        self.selected = None;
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

    /// Deselects the selected sprite. False when none is.
    fn deselect(&mut self) -> bool {
        let rect = self.selected_rect();
        unsafe { invalidate(rect) };
        self.selected.take().is_some()
    }

    /// Moves the selected sprite by arrow `key`, a tile when `tile` is
    /// true. False when no sprite is selected.
    fn nudge(&mut self, key: usize, tile: bool) -> bool {
        let Some(index) = self.selected else { return false };
        let step = if tile { T } else { 1 };
        let (dx, dy) = match key {
            VK_LEFT => (-step, 0),
            VK_RIGHT => (step, 0),
            VK_UP => (0, -step),
            _ => (0, step),
        };
        let nudging = std::mem::replace(&mut self.nudging, true);
        let map = self.map();
        let Some(old) = map.sprites.get(index).map(|s| s.rect()) else { return false };
        if !nudging {
            map.change();
        }
        let sprite = &mut map.sprites[index];
        sprite.x += dx;
        sprite.y += dy;
        unsafe {
            invalidate(Some(old));
            invalidate(Some(sprite.rect()));
        }
        mark_modified();
        true
    }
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
/// images (see sprites::signature).
fn save_all() {
    let maps: Vec<(i32, Vec<Sprite>, bool, Option<String>)> =
        with(|m| m.maps.iter().filter(|(_, s)| s.error.is_none()).map(|(&id, s)| (id, s.sprites.clone(), s.dirty, s.signature.clone())).collect());
    let mut errors = Vec::new();
    for (id, list, dirty, stored) in maps {
        if !dirty && stored.is_none() {
            // No sprites and no file.
            continue;
        }
        let started = unsafe { GetTickCount() };
        match save_map(id, &list, dirty, stored.as_deref()) {
            Ok(None) => {}
            Ok(Some(signature)) => {
                crate::log!("map {id}: saved {} sprites in {} ms", list.len(), unsafe { GetTickCount() }.wrapping_sub(started));
                with(|m| {
                    if let Some(s) = m.maps.get_mut(&id) {
                        s.dirty = false;
                        s.signature = Some(signature);
                    }
                });
            }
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

/// Draws map `id`'s layers to images, puts their fog blocks in the map's
/// note, and saves the map and the sprites' file, unless the sprites are not
/// `dirty` and the file's `stored` signature is still right. The new
/// signature when it saved.
fn save_map(id: i32, list: &[Sprite], dirty: bool, stored: Option<&str>) -> Result<Option<String>, String> {
    let ruby = |code: &str| -> Result<String, String> {
        let answer = crate::ruby::get_string(code).ok_or("Ruby gave no answer")?;
        match answer.strip_prefix('!') {
            Some(error) => Err(error.to_string()),
            None => Ok(answer),
        }
    };
    let info = ruby(&format!(
        "begin; m = $parallax_mapper_map = ($data_maps[{id}] || load_data(sprintf('Data/Map%03d.rvdata2', {id}))); t = $data_tilesets[m.tileset_id]; [m.width, m.height, t.flags._dump(0).unpack('H*')[0], t.tileset_names.join('|')].join(','); rescue Exception => e; '!' + e.message.to_s; end"
    ))?;
    let mut parts = info.splitn(4, ',');
    let mut number = || parts.next().and_then(|v| v.parse::<usize>().ok()).filter(|&v| v > 0).ok_or(format!("the map's size is {info:?}"));
    let (width, height) = (number()?, number()?);
    let flags = parts.next().and_then(Table::from_hex).ok_or("could not read the tileset's flags")?.data;
    let names: Vec<String> = parts.next().unwrap_or_default().split('|').map(String::from).collect();
    let signature = sprites::signature(list, &names, &flags);
    if !dirty && stored == Some(signature.as_str()) {
        crate::log!("map {id}: sprites and tileset unchanged");
        return Ok(None);
    }
    let mut tileset = Tileset::default();
    tileset.flags = flags.clone();
    tileset.set_names(&names);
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
        let mut pixels = Pixels::new(width * TILE, height * TILE);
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
    let all: Vec<&Sprite> = list.iter().collect();
    let cells = passage::cells_table(&passage::cells(&all, &flags, width, height), width, height);
    // The note loses the blocks of the last save and gets the new ones at
    // its end, with ids after the other fogs'.
    let ours = format!(r#"(?:\r?\n)?<fog effect>(?:[^<]|<[^\/])*?name: *"Parallax{id:03}_(?:Below|Above)"(?:[^<]|<[^\/])*<\/fog effect>"#);
    ruby(&format!(
        r#"begin; m = $parallax_mapper_map; n = m.note.to_s.gsub(/{ours}/i, ''); top = n.scan(/<fog effect>((?:[^<]|<[^\/])*)<\/fog effect>/i).map {{ |b| b[0][/id: *(\d+)/i, 1].to_i }}.max || 0; b = [{blocks}]; unless b.empty?; n += "\r\n" unless n.empty? || n.end_with?("\n"); n += b.join("\r\n"); end; m.note = n; save_data(m, sprintf('Data/Map%03d.rvdata2', {id})); {save}; 'ok'; rescue Exception => e; '!' + e.message.to_s; ensure; $parallax_mapper_map = nil; end"#,
        blocks = blocks.join(", "),
        save = sprites::save_code(id, list, &signature, cells.as_ref()),
    ))?;
    for path in emptied {
        std::fs::remove_file(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        crate::log!("map {id}: deleted {}, its layer has no tiles", path.display());
    }
    Ok(Some(signature))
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
}
