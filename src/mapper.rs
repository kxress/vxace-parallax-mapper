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
// Only maps whose note has the tag use the mapper. For the user, the parallax
// mode is one more beside the editor's Map, Event and Region modes. Under it
// the editor is in Map mode. With the tool Paint the mode is off, and the map
// view is the editor's own. It has the other tools, which the user picks in the
// toolbar (toolbar.rs) or with a letter key:
// - Place: a click places the brush with its anchor at the mouse, or as near
//   as the grid allows with Snap or Shift, not both; the sprite follows the
//   mouse until the button is released. The anchor is the middle of the brush
//   until the user chooses another of its nine points.
// - Select: a click selects the topmost sprite under the mouse and its
//   group, and drags the selected sprites; a drag from where no sprite is
//   draws a rectangle, and selects the sprites whose middle is inside it
// - Lasso: a drag draws a line, and selects the sprites inside it. On a
//   selected sprite it drags the selection.
// - Shift at the click adds to the selection, or takes a selected sprite out
//   of it unless the mouse moves
// - with any tool, Ctrl selects like Select and Alt like Lasso
// - a group's sprites are selected and moved together
// - a right click opens a menu for the selection, but with Place it copies a
//   map tile to the palette, as in the editor
// - Reference: moves and resizes the reference images, see references.rs.
//   They show over the map with every tool, for the user to trace.
// The keys are in `handle_key`. Undo is for all of this and for what the
// editor does itself, in every map, see history.rs.

use crate::commands::Command;
use crate::fog_image::{mul, FogImage, Pixels};
use crate::fog_note::{self, Fog, Own};
use crate::icons::Icon;
use crate::history::{Change, History};
use crate::menu::{self, End, Entry};
use crate::overlay::{self, Item, Outline, OutlineKind, Placed};
use crate::palette;
use crate::references::{self, Align, Blend, Hold, Reference, References};
use crate::regions::{self, Cell, Marks};
use crate::passage::{self, Table};
use crate::shift::{self, By};
use crate::sprites::{self, draw_order, MapSprites, Sprite};
use crate::sys::*;
use crate::tileset::{Info, Tile, Tilesets, TILE};
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};

pub struct Layer {
    pub suffix: &'static str,
    /// The depth of the layer's fog. Fogs at depth 100 or less draw below
    /// the player.
    pub depth: i32,
    /// The fog's ID, see fog_note.rs.
    pub id: i32,
}

pub const LAYERS: [Layer; 2] = [Layer { suffix: "Below", depth: 100, id: 98 }, Layer { suffix: "Above", depth: 300, id: 99 }];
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
const BLOCK_REGION: i32 = regions::BLOCK;
const KEY_A: usize = 0x41;
const KEY_B: usize = 0x42;
const KEY_G: usize = 0x47;
const KEY_L: usize = 0x4c;
const KEY_P: usize = 0x50;
const KEY_R: usize = 0x52;
const KEY_S: usize = 0x53;
/// The lasso gets a point each time the mouse moves this many map pixels.
const LASSO_STEP: i32 = 4;
/// How far outside its sprites a group's frame is, in map pixels.
const GROUP_MARGIN: i32 = 4;
/// Asks the map view's window to show what the map needs. That does not happen
/// while the view paints, which is when the map turns out to be another.
const WM_LAYOUT: u32 = WM_APP + 0x2b1;
/// Asks it to turn the parallax mode on, which can ask the user something.
/// That cannot happen while a hook handles the key for it.
const WM_ENTER_MODE: u32 = WM_APP + 0x2b2;
/// Asks it to show the notice, once the editor is done with what it does.
const WM_NOTICE: u32 = WM_APP + 0x2b4;
/// The editor's commands: Edit > Undo and Delete, Mode > Map, Shift Map, and
/// the range of the Mode and Draw menus.
const EDITOR_UNDO: usize = 57643;
const EDITOR_DELETE: usize = 57632;
const EDITOR_MAP_MODE: usize = 6012;
const EDITOR_SHIFT_MAP: usize = 6107;
const EDITOR_MODES: core::ops::RangeInclusive<usize> = 6012..=6025;
/// The last Ruby code that the editor runs to close a project.
const CLOSE_PROJECT: &[u8] = b"$data_maps = {}";
/// The starts of the code that the editor runs to save a map, and to load one
/// unless it is in memory.
const SAVE_MAP: &[u8] = b"save_data($data_maps[";
const LOAD_MAP: &[u8] = b"unless $data_maps.has_key?(@map_id)";
/// The layer of a map's Table with the regions, in the high byte.
const REGION_LAYER: usize = 3;
/// In the code the editor runs to delete a map. It also drops maps from
/// memory, which is only the part before this.
const DELETE_MAP: &[u8] = b"$data_mapinfos.delete(";
/// How far past a line, in map pixels, its dots can reach at any zoom.
const LINE_MARGIN: i32 = 16;

/// What a click on the map view does.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Tool {
    /// What the editor does by itself.
    #[default]
    Paint,
    Place,
    Select,
    Lasso,
    /// Moves and resizes the reference images, until the user is done or
    /// chooses one of the others. The images' panel starts it.
    Reference,
}

const TOOLS: [Tool; 5] = [Tool::Paint, Tool::Place, Tool::Select, Tool::Lasso, Tool::Reference];

/// The tool, as its place in TOOLS.
static TOOL: AtomicUsize = AtomicUsize::new(0);
/// The tool to go back to from Reference, as its place in TOOLS.
static TOOL_BEFORE: AtomicUsize = AtomicUsize::new(0);
/// The tool that the parallax mode starts with, as its place in TOOLS: the
/// one it had last, and Place at first.
static MODE_TOOL: AtomicUsize = AtomicUsize::new(1);
/// Sprites go on the grid. Shift does the opposite while it is held.
static SNAP: AtomicBool = AtomicBool::new(false);
/// The point of the brush that goes at the mouse, of nine, row by row from the
/// top left one. The middle, at first.
static ANCHOR: AtomicUsize = AtomicUsize::new(4);
/// The open map's note has the tag.
static TAGGED: AtomicBool = AtomicBool::new(false);
/// This DLL is sending the editor a command, not the user.
static SENDING: AtomicBool = AtomicBool::new(false);
/// The main window, and its procedure before this one.
static FRAME: AtomicUsize = AtomicUsize::new(0);
static FRAME_PROC: AtomicUsize = AtomicUsize::new(0);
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
    /// The mouse moves the selected reference image, or a corner of it.
    Reference {
        hold: Hold,
        /// The mouse's offset from the image's top left corner.
        grab: (i32, i32),
        /// The corner across from the one the mouse has.
        opposite: (i32, i32),
        moved: bool,
    },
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
    /// What was done on each map, to undo it.
    histories: HashMap<i32, History>,
    /// The map the map view shows, as of its last paint.
    map_id: i32,
    tilesets: Tilesets,
    /// The tileset the palette shows for each map, while its tool is not
    /// Paint. Maps that are not here use their own.
    chosen: HashMap<i32, u32>,
    /// The number and name of the tileset the palette shows.
    tileset_label: String,
    /// The selected sprites of the current map. A group is either all in it
    /// or not at all.
    selected: Vec<usize>,
    drag: Option<Drag>,
    /// The mouse in map pixels, while it is over the map view.
    hover: Option<(i32, i32)>,
    /// TrackMouseEvent will send WM_MOUSELEAVE.
    tracking: bool,
    /// The sprite that a click would select, which shows with its group.
    hovered: Option<usize>,
    /// The brush under the mouse, as the last paint drew it.
    ghost: Option<Sprite>,
    /// The reference images of the maps opened so far.
    references: HashMap<i32, References>,
    /// What a click on the reference images would take hold of.
    hold: Option<Hold>,
    /// The current map's width and height in map pixels.
    map_size: (i32, i32),
    /// The layers the last paint showed, below and above the player.
    shown: [bool; 2],
    /// The arrows moved the selected sprite since the last other change, so
    /// the next arrow joins that change.
    nudging: bool,
    /// A message for the user, shown once the state is no longer borrowed.
    notice: Option<String>,
    /// What the last undo or redo did, for the status bar, and when.
    note: Option<(String, u32)>,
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

/// What the palette has to place.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Brush {
    #[default]
    None,
    Region,
    /// Only tiles that sprites do not hold.
    Autotile,
    /// Its width and height in tiles.
    Tiles(usize, usize),
}

/// What the toolbar and the status bar show.
#[derive(Clone, PartialEq, Default)]
pub struct Status {
    /// A map is open.
    pub open: bool,
    /// The map uses the mapper.
    pub tagged: bool,
    pub tool: Tool,
    pub snap: bool,
    /// See ANCHOR.
    pub anchor: usize,
    pub brush: Brush,
    pub selected: usize,
    /// How many groups the selected sprites are in, and whether they are one
    /// group.
    pub groups: usize,
    pub whole_group: bool,
    pub can_redo: bool,
    /// Where the sprite is that the mouse moves.
    pub moving: Option<(i32, i32)>,
    /// The mouse draws a rectangle or a lasso.
    pub selecting: bool,
    /// The layers shown, below and above the player.
    pub shown: (bool, bool),
    pub blocked: bool,
    /// The number and name of the tileset the palette shows, and whether it
    /// is another than the map's.
    pub tileset: String,
    pub other_tileset: bool,
    /// How many reference images the map has, whether they show, and the
    /// name and the opacity in percent of the selected one.
    pub references: usize,
    pub references_shown: bool,
    pub reference_name: String,
    pub reference_opacity: Option<u8>,
    pub reference_blend: Blend,
    /// What the last undo or redo did, for a moment.
    pub note: Option<String>,
}

/// How long a note stays in the status bar, in milliseconds.
const NOTE_TIME: u32 = 4000;

pub fn objects(n: usize) -> String {
    if n == 1 { "1 object".into() } else { format!("{n} objects") }
}

impl Status {
    pub fn can_group(&self) -> bool {
        self.selected > 1 && !self.whole_group
    }

    /// The parallax mode is on.
    pub fn mode(&self) -> bool {
        self.tagged && self.tool != Tool::Paint
    }
}

pub fn status() -> Status {
    let mut status = with(|m| m.status());
    (status.tool, status.snap, status.shown) = (tool(), SNAP.load(Relaxed), overlay::shown());
    status.anchor = ANCHOR.load(Relaxed);
    status.blocked = overlay::SHOW_PASSAGE.load(Relaxed);
    status.tagged = TAGGED.load(Relaxed);
    let view = VIEW.load(Relaxed) as *const u8;
    if !view.is_null() {
        status.brush = unsafe {
            match palette::brush(view, status.other_tileset) {
                _ if palette::region_mode(view) => Brush::Region,
                None => Brush::None,
                Some(b) if with(|m| m.draws(&b)) => Brush::Tiles(b.width, b.height),
                Some(_) => Brush::Autotile,
            }
        };
    }
    status
}

/// Whether something was done on the open map that can be undone.
pub fn can_undo() -> bool {
    with(|m| m.histories.get(&m.map_id).is_some_and(History::can_undo))
}

/// The main map view's C++ object, once it was painted.
pub fn view() -> Option<*mut u8> {
    Some(VIEW.load(Relaxed) as *mut u8).filter(|view| !view.is_null())
}

/// The editor painted on the open map, or is about to, and its Table was
/// `before`.
pub fn on_stroke(before: Vec<u16>) {
    with(|m| {
        m.settle_as(Some(&before));
        m.history().stroke(before);
    });
    crate::toolbar::update();
}

/// The editor changed something else on the open map. `change` puts it back.
pub fn on_editor_change(change: Change) {
    with(|m| m.record(change));
    crate::toolbar::update();
}

/// The editor opens map `id`, or the user changed the properties of the one
/// that is open. A new size has no undo.
pub fn on_map(id: i32) {
    with(|m| {
        m.settle();
        let (width, height) = m.map_size;
        let same = |_: &mut [u16], size: (usize, usize)| size == ((width / T) as usize, (height / T) as usize);
        if id == m.map_id && crate::ruby::with_map_table(id, same) != Some(true) {
            m.history().forget_editors();
        }
    });
}

/// Whether the tool in use has something selected.
pub fn can_delete() -> bool {
    tool() == Tool::Reference || with(|m| !m.selected.is_empty())
}

/// True when the open map uses the mapper.
pub fn tagged() -> bool {
    TAGGED.load(Relaxed)
}

pub fn tool() -> Tool {
    TOOLS[TOOL.load(Relaxed)]
}

/// True while the parallax mode is on: the mapper handles the mouse on the map
/// view.
pub fn mode() -> bool {
    TAGGED.load(Relaxed) && tool() != Tool::Paint
}

/// Turns the parallax mode on. In a map that does not use the mapper, asks the
/// user first.
pub fn enter_mode() {
    if !TAGGED.load(Relaxed) {
        use_in_map(true);
    } else if !mode() {
        set_tool(TOOLS[MODE_TOOL.load(Relaxed)]);
    }
}

/// Does that after the message that is being handled.
pub fn enter_mode_soon() {
    unsafe { PostMessageW(VIEW_HWND.load(Relaxed) as HWND, WM_ENTER_MODE, 0, 0) };
}

pub fn set_tool(tool: Tool) {
    let index = TOOLS.iter().position(|&t| t == tool).unwrap_or(0);
    let before = TOOLS[TOOL.swap(index, Relaxed)];
    if before == tool {
        return;
    }
    if tool == Tool::Reference {
        TOOL_BEFORE.store(TOOLS.iter().position(|&t| t == before).unwrap_or(0), Relaxed);
    } else if tool != Tool::Paint {
        MODE_TOOL.store(index, Relaxed);
    }
    with(|m| {
        if tool == Tool::Paint || tool == Tool::Reference {
            m.selected.clear();
        }
        m.note = None;
        m.hold = None;
        m.drag = None;
        m.hovered = None;
        m.nudging = false;
    });
    crate::log!("tool: {tool:?}");
    if before == Tool::Paint {
        // The other tools are for tiles, not for events or regions.
        let frame = FRAME.load(Relaxed) as HWND;
        SENDING.store(true, Relaxed);
        unsafe { SendMessageW(frame, WM_COMMAND, EDITOR_MAP_MODE, 0) };
        SENDING.store(false, Relaxed);
        show_hidden_layers();
    }
    if tool == Tool::Reference {
        with(|m| m.show_references(true));
    }
    // Paint shows the map's own tileset.
    crate::palette_view::redraw();
    overlay::redraw();
}

/// Shows the layers if both are hidden. The parallax mode does this when it
/// starts: the user may have forgotten, and then no object would show. Hidden
/// again in the mode, they stay so.
fn show_hidden_layers() {
    if overlay::shown() == (false, false) {
        overlay::show(true, true);
    }
}

/// True when the palette shows another tileset than the map's.
pub fn other_tileset() -> bool {
    with(|m| m.active_tileset() != 0)
}

/// Draws the part of the active tileset that the palette shows in tab
/// `tab`, scrolled by `scroll` pixels, on `target`.
pub fn draw_palette(target: &mut Pixels, tab: i32, scroll: (i32, i32)) {
    with(|m| {
        let tileset = m.tilesets.get(m.active_tileset());
        let rows = scroll.1 / T..=(scroll.1 + target.height as i32) / T;
        for (row, col) in rows.flat_map(|row| (0..8).map(move |col| (row, col))) {
            if let Some(id) = palette::id_at(tab, col, row) {
                tileset.draw_in_palette(target, (col * T - scroll.0) as i64, (row * T - scroll.1) as i64, id);
            }
        }
    })
}

/// How many rows of autotiles tab A has above the tiles of A5, in the map's
/// own tileset. The palette leaves out the images the tileset doesn't have.
pub fn autotile_rows() -> i32 {
    with(|m| m.tilesets.map.names().iter().zip([2, 4, 4, 6]).filter(|(name, _)| !name.is_empty()).map(|(_, rows)| rows).sum())
}

/// Opens the menu that chooses the tileset for new sprites.
pub unsafe fn tileset_menu(owner: HWND, at: POINT) {
    let map_id = with(|m| m.map_id);
    // Only tilesets with tiles that sprites hold: A5 and B to E.
    let code = format!("(o = $data_maps[{map_id}].tileset_id; [o] + $data_tilesets.compact.select {{ |t| t.id == o || t.tileset_names[4..8].any? {{ |n| !n.empty? }} }}.map {{ |t| '%d %03d: %s' % [t.id, t.id, t.name] }}).join(10.chr)");
    let answer = crate::ruby::get_string(&code).unwrap_or_default();
    let mut lines = answer.lines();
    let own: u32 = lines.next().and_then(|l| l.parse().ok()).unwrap_or(0);
    let mut sets: Vec<(u32, String)> = lines.filter_map(|l| l.split_once(' ')).filter_map(|(id, text)| Some((id.parse().ok()?, text.to_string()))).collect();
    // The map's own comes first.
    sets.sort_by_key(|s| s.0 != own);
    let current = with(|m| m.active_tileset());
    let shown = if current == 0 { own } else { current };
    let texts: Vec<String> = sets.iter().map(|(id, text)| if *id == own { format!("{text} (this map's)") } else { text.clone() }).collect();
    let mut entries: Vec<Entry> = texts.iter().zip(&sets).map(|(text, set)| Entry::new(None, text, "", true, set.0 == shown)).collect();
    entries.insert(1.min(entries.len()), Entry::line());
    let End::Chosen(chosen) = menu::open(owner, at, None, entries) else { return };
    if let Some((id, text)) = sets.get(chosen - (chosen > 1) as usize) {
        crate::log!("tileset {text}");
        if tool() == Tool::Paint && *id != own {
            // Paint shows the map's own.
            set_tool(Tool::Place);
        }
        use_tileset(if *id == own { 0 } else { *id });
    }
}

/// Has the palette show tileset `id`, or the map's own for 0.
fn use_tileset(id: u32) {
    with(|m| {
        if id == 0 {
            m.chosen.remove(&m.map_id);
        } else {
            m.chosen.insert(m.map_id, id);
        }
        m.read_tilesets();
        m.refresh_ghost();
    });
    crate::palette_view::redraw();
    crate::toolbar::update();
}

/// Reads the tilesets of the open map's sprites again. The database can
/// change them.
pub fn read_tilesets() {
    with(|m| m.read_tilesets());
}

pub fn toggle_snap() {
    SNAP.fetch_xor(true, Relaxed);
    with(|m| m.refresh_ghost());
}

pub fn set_anchor(point: usize) {
    ANCHOR.store(point.min(8), Relaxed);
    with(|m| m.refresh_ghost());
}

/// Whether sprites go on the grid now, while Shift is `shift`.
fn snaps(shift: bool) -> bool {
    SNAP.load(Relaxed) != shift
}

/// Undoes the last thing done on the open map, or with `back` false redoes
/// what was undone last. That can be a change of the editor's own.
pub fn undo(back: bool) {
    // The editor is in the middle of a stroke.
    let painting = unsafe { GetCapture() } as usize == VIEW_HWND.load(Relaxed) && with(|m| m.drag.is_none());
    if painting || !with(|m| m.undo(back)) {
        unsafe { MessageBeep(MB_ICONWARNING) };
    }
    crate::toolbar::update();
}

pub fn group(join: bool) {
    with(|m| m.group(join));
}

pub fn delete() {
    if tool() != Tool::Reference {
        return with(|m| m.delete());
    }
    if let Some(index) = with(|m| m.references().selected) {
        remove_reference(index);
    }
}

/// Goes back to the tool from before the Reference tool.
pub fn stop_moving_references() {
    if tool() == Tool::Reference {
        set_tool(TOOLS[TOOL_BEFORE.load(Relaxed)]);
    }
}

/// The file names and images of the map's reference images, and the place of
/// the selected one.
pub fn reference_images() -> (Vec<(String, Option<Arc<FogImage>>)>, Option<usize>) {
    with(|m| {
        let references = m.references();
        (references.list.iter().map(|r| (r.file.clone(), r.image.clone())).collect(), references.selected)
    })
}

pub fn choose_reference(index: usize) {
    with(|m| {
        m.repaint_reference();
        m.references().selected = Some(index);
        m.repaint_reference();
    });
}

/// Takes the reference image at `index` off the map.
pub fn remove_reference(index: usize) {
    let left = with(|m| {
        m.remove_reference(index);
        m.references().list.len()
    });
    if left == 0 {
        stop_moving_references();
    }
}

pub fn toggle_references() {
    let shown = with(|m| {
        let shown = !m.references().shown;
        m.show_references(shown);
        shown
    });
    if !shown {
        stop_moving_references();
    }
}

/// Has the user choose a picture, and adds it to the map as a reference.
/// False when that did not happen.
pub unsafe fn add_reference() -> bool {
    let frame = FRAME.load(Relaxed) as HWND;
    let Some(path) = choose_picture(frame) else { return false };
    let reference = match references::import(&path) {
        Ok(reference) => reference,
        Err(error) => {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            message_box(&format!("\"{name}\" could not be added.\n\n{error}"), MB_ICONWARNING);
            return false;
        }
    };
    let (_, _, width, height) = reference.rect();
    with(|m| m.add_reference(reference));
    show_top_left(width, height);
    overlay::redraw();
    true
}

/// The file the user chooses in the usual dialog.
unsafe fn choose_picture(owner: HWND) -> Option<PathBuf> {
    let filter: Vec<u16> = "Pictures\0*.png;*.jpg;*.jpeg;*.bmp;*.gif;*.tif;*.tiff\0All files\0*.*\0\0".encode_utf16().collect();
    let title = wide("Add a reference image");
    let mut file = [0u16; 1024];
    let mut info: OPENFILENAMEW = core::mem::zeroed();
    info.size = core::mem::size_of::<OPENFILENAMEW>() as u32;
    info.owner = owner;
    info.filter = filter.as_ptr();
    info.file = file.as_mut_ptr();
    info.file_size = file.len() as u32;
    info.title = title.as_ptr();
    info.flags = OFN_NOCHANGEDIR | OFN_FILEMUSTEXIST | OFN_HIDEREADONLY;
    // The dialog can change the current folder in spite of the flag. The
    // editor needs it to be the project's.
    let folder = std::env::current_dir();
    let chosen = GetOpenFileNameW(&mut info) != 0;
    if let Ok(folder) = folder {
        let _ = std::env::set_current_dir(folder);
    }
    chosen.then(|| PathBuf::from(from_wide(&file)))
}

/// Scrolls the map view to the map's top left corner when an image of `width`
/// by `height` map pixels there is out of sight.
unsafe fn show_top_left(width: i32, height: i32) {
    let (hwnd, view) = (VIEW_HWND.load(Relaxed) as HWND, VIEW.load(Relaxed) as *const u8);
    if hwnd.is_null() || view.is_null() {
        return;
    }
    let Some(tile) = tile_size(view) else { return };
    if GetScrollPos(hwnd, SB_HORZ) >= width * tile / T || GetScrollPos(hwnd, SB_VERT) >= height * tile / T {
        SendMessageW(hwnd, WM_HSCROLL, SB_TOP, 0);
        SendMessageW(hwnd, WM_VSCROLL, SB_TOP, 0);
    }
}

/// Covers the map with the selected reference image.
pub fn cover_reference() {
    with(|m| {
        let map = m.map_size;
        m.change_reference(|r| r.cover(map));
    });
    overlay::redraw();
}

/// Puts the selected reference image on the map pixel by pixel, from the top
/// left corner.
pub fn match_reference() {
    with(|m| m.change_reference(Reference::match_pixels));
    overlay::redraw();
}

/// Sets the opacity of the selected reference image, in percent. `first` is
/// true when the user starts to change it.
pub fn set_reference_opacity(percent: u8, first: bool) {
    with(|m| {
        m.show_references(true);
        if first {
            m.record_references();
        }
        let references = m.references();
        if let Some(r) = references.current() {
            r.opacity = percent.clamp(*references::OPACITY.start(), *references::OPACITY.end());
        }
        m.repaint_reference();
    });
}

/// Moves the selected reference image to an edge or the middle of the map, and
/// the map view to where it can be seen.
pub fn align_reference(align: Align) {
    let rect = with(|m| {
        let map = m.map_size;
        let before = m.references().current().map(|r| (r.x, r.y))?;
        let mut moved = m.references().current()?.clone();
        moved.align(align, map);
        if (moved.x, moved.y) != before {
            m.change_reference(|r| r.align(align, map));
        }
        Some((moved.rect(), map))
    });
    if let Some((rect, map)) = rect {
        unsafe { scroll_to(rect, map, align) };
    }
}

/// Scrolls the map view just as far as it takes to show `rect`, in map pixels
/// on a map of `map` pixels. What is larger than the view shows where `align`
/// put it.
unsafe fn scroll_to((x, y, width, height): Rect, map: (i32, i32), align: Align) {
    let (hwnd, view) = (VIEW_HWND.load(Relaxed) as HWND, VIEW.load(Relaxed) as *const u8);
    if hwnd.is_null() || view.is_null() {
        return;
    }
    let Some(tile) = tile_size(view) else { return };
    let mut client = RECT::default();
    GetClientRect(hwnd, &mut client);
    let (across, down) = match align {
        Align::Left => (Some(0), None),
        Align::Center => (Some(1), None),
        Align::Right => (Some(2), None),
        Align::Top => (None, Some(0)),
        Align::Middle => (None, Some(1)),
        Align::Bottom => (None, Some(2)),
    };
    for (bar, message, start, size, map, view, part) in [(SB_HORZ, WM_HSCROLL, x, width, map.0, client.right, across), (SB_VERT, WM_VSCROLL, y, height, map.1, client.bottom, down)] {
        let zoomed = |v: i32| v * tile / T;
        let now = GetScrollPos(hwnd, bar);
        let to = scroll_target(now, view, zoomed(start), zoomed(size), part).clamp(0, (zoomed(map) - view).max(0));
        if to != now {
            // The view does nothing with SB_THUMBPOSITION.
            SendMessageW(hwnd, message, SB_THUMBTRACK | (to as usize) << 16, 0);
        }
    }
}

/// Where a view of `view` pixels, scrolled to `now`, goes to show the `size`
/// pixels from `start`. When they do not fit, `part` is 0 for their start, 1
/// for the middle and 2 for the end, and None for whatever is nearest.
fn scroll_target(now: i32, view: i32, start: i32, size: i32, part: Option<i32>) -> i32 {
    let end = start + size - view;
    match part {
        Some(part) if end > start => start + (end - start) * part / 2,
        _ => now.clamp(start.min(end), start.max(end)),
    }
}

pub fn set_reference_blend(blend: Blend) {
    if status().reference_blend != blend {
        with(|m| m.change_reference(|r| r.blend = blend));
    }
}

/// Writes the reference images of the map after the user let go of one.
pub fn save_references() {
    with(|m| m.save_references());
}

/// The reference images of map `map_id`, and the corners of the selected one
/// while the tool works on it. None when they do not show.
pub fn references(map_id: i32) -> Option<(Vec<Placed>, Option<[(i32, i32); 4]>)> {
    with(|m| {
        let editing = mode() && tool() == Tool::Reference;
        let references = m.references.entry(map_id).or_insert_with(|| references::load(map_id));
        if !references.shown || references.list.is_empty() {
            return None;
        }
        let place = |r: &Reference| {
            let (x, y, width, height) = r.rect();
            Some(Placed { x, y, width, height, opacity: (r.opacity as u32 * 255 / 100) as u8, blend: r.blend, image: r.image.clone()? })
        };
        let corners = references.selected.and_then(|i| references.list.get(i)).filter(|_| editing).map(Reference::corners);
        Some((references.list.iter().filter_map(place).collect(), corners))
    })
}

/// Gives the map view the keyboard.
pub fn focus_view() {
    let view = VIEW_HWND.load(Relaxed) as HWND;
    if !view.is_null() {
        unsafe { SetFocus(view) };
    }
}

/// Called by each paint of the map view with the map it shows, its size in map
/// pixels and whether its note has the tag.
pub fn show_map(map_id: i32, size: (i32, i32), tagged: bool) {
    with(|m| {
        m.show_map(map_id);
        m.map_size = size;
    });
    let view = VIEW_HWND.load(Relaxed) as HWND;
    if TAGGED.swap(tagged, Relaxed) != tagged && !view.is_null() {
        unsafe { PostMessageW(view, WM_LAYOUT, 0, 0) };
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
    let frame = GetAncestor(hwnd, GA_ROOT);
    if FRAME.swap(frame as usize, Relaxed) != frame as usize {
        FRAME_PROC.store(SetWindowLongW(frame, GWL_WNDPROC, frame_proc as *const () as usize as i32) as u32 as usize, Relaxed);
    }
    PostMessageW(hwnd, WM_LAYOUT, 0, 0);
}

unsafe extern "system" fn frame_proc(hwnd: HWND, msg: u32, wparam: usize, lparam: isize) -> isize {
    if msg == WM_COMMAND && !SENDING.load(Relaxed) && catch_unwind(AssertUnwindSafe(|| on_command(wparam & 0xffff))).unwrap_or(false) {
        return 0;
    }
    CallWindowProcW(FRAME_PROC.load(Relaxed), hwnd, msg, wparam, lparam)
}

/// Handles the editor's command `id`, from a menu, the toolbar or a key.
/// True when the editor must not run it.
fn on_command(id: usize) -> bool {
    if id == EDITOR_UNDO {
        undo(true);
        return true;
    }
    if id == EDITOR_SHIFT_MAP {
        // The last stroke has to be found before the tiles move.
        with(|m| m.settle());
        return false;
    }
    if EDITOR_MODES.contains(&id) {
        // The user wants one of the editor's own modes or tools. In a map
        // that does not use the mapper, that counts for the next one that
        // does.
        set_tool(Tool::Paint);
        return false;
    }
    if !mode() {
        return false;
    }
    match id {
        EDITOR_DELETE if tool() == Tool::Reference || with(|m| !m.selected.is_empty()) => delete(),
        _ => return false,
    }
    crate::toolbar::update();
    true
}

/// What the map view draws for the mapper on map `map_id`, whose tileset
/// has the images `tileset` and the flags `flags`: the sprites' tiles on the
/// layers `shown`, below and above the player, the brush under the mouse,
/// the outlines of the selected sprites and of the rectangle being drawn,
/// and the lasso being drawn.
pub fn items(map_id: i32, tileset: &[String], flags: &[u16], shown: [bool; 2], fogs: &[Option<Fog>; 2]) -> (Vec<Item>, Vec<Outline>, Vec<(i32, i32)>) {
    with(|m| m.items(map_id, tileset, flags, shown, fogs))
}

/// Whether the tiles of map `map_id`'s sprites, and of the brush under the
/// mouse as the last `items` drew it, block each cell of the `width` by
/// `height` map.
pub fn blocked(map_id: i32, width: usize, height: usize) -> Vec<bool> {
    with(|m| {
        let placed = m.maps.get(&map_id).map_or(&[][..], |s| s.sprites.as_slice());
        let all: Vec<&Sprite> = placed.iter().chain(m.ghost.as_ref()).collect();
        passage::blocked(&all, width, height, |tileset, id| m.tilesets.get(tileset).blocks(id))
    })
}

/// The cells of map `map_id` that the user keeps open, row by row. Empty when
/// there is none.
pub fn open_cells(map_id: i32) -> Vec<bool> {
    let is_open = |&v: &u16| (v >> 8) as i32 == regions::OPEN;
    let read = |table: &mut [u16], (width, height): (usize, usize)| {
        let layer = table.get(REGION_LAYER * width * height..).unwrap_or_default();
        if layer.iter().any(|v| is_open(v)) { layer.iter().map(|v| is_open(v)).collect() } else { Vec::new() }
    };
    crate::ruby::with_map_table(map_id, read).unwrap_or_default()
}

/// The same, as cells. None when the editor does not have the map in memory.
fn read_open(map_id: i32) -> Option<BTreeSet<Cell>> {
    let width = crate::ruby::with_map_table(map_id, |_, size| size.0)?;
    Some(cells_where(&open_cells(map_id), width).collect())
}

/// Gives the cells `open` of map `map_id` their region, where they have none.
fn set_open(map_id: i32, open: &BTreeSet<Cell>) {
    crate::ruby::with_map_table(map_id, |table, (width, height)| {
        for &[x, y] in open.iter().filter(|c| c[0] < width && c[1] < height) {
            if let Some(v) = table.get_mut((REGION_LAYER * height + y) * width + x).filter(|v| **v >> 8 == 0) {
                *v |= (regions::OPEN as u16) << 8;
            }
        }
    });
}

/// Runs `save`, which writes map `map_id`'s file. Meanwhile the map has no
/// region in the cells that the user keeps open, as the file must not.
fn without_open<R>(map_id: i32, save: impl FnOnce() -> R) -> R {
    let open = take_open(map_id);
    let result = save();
    set_open(map_id, &open);
    result
}

fn take_open(map_id: i32) -> BTreeSet<Cell> {
    let open = read_open(map_id).unwrap_or_default();
    if !open.is_empty() {
        crate::ruby::with_map_table(map_id, |table, (width, height)| {
            for &[x, y] in &open {
                table[(REGION_LAYER * height + y) * width + x] &= 0xff;
            }
        });
    }
    open
}

/// What `before_eval` leaves for `after_eval`.
#[derive(Default)]
pub struct Before {
    /// The code saves this map, and these cells get their region back.
    saves: Option<(i32, BTreeSet<Cell>)>,
    /// The code loads this map.
    loads: Option<i32>,
}

/// Runs before the editor evaluates `code` in Ruby.
pub fn before_eval(code: &[u8]) -> Before {
    let code = code.trim_ascii();
    let mut before = Before::default();
    if let Some(rest) = code.strip_prefix(SAVE_MAP) {
        let id = core::str::from_utf8(rest).ok().and_then(|r| r.split(']').next()?.parse().ok());
        before.saves = id.map(|id| (id, take_open(id)));
    } else if code.starts_with(LOAD_MAP) && crate::ruby::get_int("$data_maps.has_key?(@map_id) ? 1 : 0") == Some(0) {
        before.loads = crate::ruby::get_int("@map_id");
    }
    before
}

/// The editor read map `id` from its file, which does not say which cells stay
/// open.
fn on_load(id: i32) {
    let note = crate::ruby::get_string(&format!("$data_maps[{id}].note.to_s")).unwrap_or_default();
    if uses_mapper(&note) {
        let open = with(|m| m.maps.entry(id).or_insert_with(|| load(id)).open.clone());
        set_open(id, &open);
    }
}

/// True when the map with the note `note` uses the mapper.
pub fn uses_mapper(note: &str) -> bool {
    note.to_ascii_lowercase().contains(TAG)
}

/// Asks the user, and puts the tag in the open map's note, or with `on`
/// false takes it out.
pub fn use_in_map(on: bool) {
    let id = with(|m| m.map_id);
    if id <= 0 {
        return;
    }
    let name = crate::ruby::get_string(&format!("$data_mapinfos[{id}].name.to_s")).unwrap_or_default();
    let count = format!("(t = $data_maps[{id}].data; n = 0; t.ysize.times {{ |y| t.xsize.times {{ |x| n += 1 if t[x, y, 3] >> 8 == {BLOCK_REGION} }} }}; n)");
    let by_hand = if on { crate::ruby::get_int(&count).unwrap_or(0) } else { 0 };
    let mut flags = MB_OKCANCEL | MB_ICONINFORMATION;
    let mut text = if on {
        format!("Use the parallax mapper in \"{name}\"?\n\nYou can then put tiles anywhere on this map, off the grid. When you save the project, the mapper draws them as images for the game and gives region {BLOCK_REGION} to the cells they block.\n\nThis adds {TAG} to the map's note.")
    } else {
        format!("Stop using the parallax mapper in \"{name}\"?\n\nThe objects, their images and the cells with region {BLOCK_REGION} stay as they are, but you can't change the objects until you turn the mapper on again.\n\nThis takes {TAG} out of the map's note.")
    };
    if by_hand > 0 {
        text += &format!("\n\nThis map already has region {BLOCK_REGION} in {by_hand} cells. The mapper keeps them. If you made this map without the mapper, you may want to leave it as it is.");
        flags = MB_OKCANCEL | MB_ICONWARNING | MB_DEFBUTTON2;
    }
    if unsafe { message_box(&text, flags) } != IDOK {
        return;
    }
    if let Err(error) = run_ruby(&note_code(id, on)) {
        unsafe { message_box(&format!("The map's note could not change.\n\n{error}"), MB_ICONERROR) };
        return;
    }
    crate::log!("map {id}: mapper turned {}", if on { "on" } else { "off" });
    // The editor saves only the maps it changed itself. The mapper saves the
    // ones whose sprites changed, with their notes.
    with(|m| m.map().dirty = true);
    mark_modified();
    overlay::read_note_again();
    set_tool(if on { Tool::Place } else { Tool::Paint });
}

/// The Ruby code that puts the tag in the note of map `id`, or takes it out.
fn note_code(id: i32, on: bool) -> String {
    let note = if on { format!(r#""{TAG}\r\n" + m.note.to_s"#) } else { format!(r"m.note.to_s.gsub(/{TAG}(\r?\n)?/i, '')") };
    format!("begin; m = $data_maps[{id}]; m.note = {note}; 'ok'; rescue Exception => e; '!' + e.message.to_s; end")
}

/// The menu of a right click on the map view.
unsafe fn selection_menu(hwnd: HWND, at: POINT) {
    let s = status();
    let entries = vec![
        Entry::new(Some(Icon::Group), "Group", "Ctrl+G", s.can_group(), false),
        Entry::new(Some(Icon::Ungroup), "Ungroup", "Ctrl+Shift+G", s.groups > 0, false),
        Entry::new(Some(Icon::Delete), "Delete", "Del", s.selected > 0, false),
        Entry::line(),
        Entry::new(None, "Select All", "Ctrl+A", true, false),
        Entry::new(None, "Deselect", "Esc", s.selected > 0, false),
    ];
    match menu::open(hwnd, at, None, entries) {
        End::Chosen(0) => group(true),
        End::Chosen(1) => group(false),
        End::Chosen(2) => delete(),
        End::Chosen(4) => select_all(),
        End::Chosen(5) => {
            with(|m| m.deselect());
        }
        _ => {}
    }
}

/// Opens the window that says how to use the mapper.
pub fn show_help() {
    unsafe { crate::help::show(FRAME.load(Relaxed) as HWND) };
}

pub fn select_all() {
    if tool() != Tool::Lasso {
        set_tool(Tool::Select);
    }
    with(|m| m.select_all());
}

/// Handles a key while the map view has the focus. True when the editor must
/// not see it.
pub unsafe fn on_key(msg: &MSG) -> bool {
    if !TAGGED.load(Relaxed) || msg.hwnd as usize != VIEW_HWND.load(Relaxed) {
        return false;
    }
    let handled = handle_key(msg);
    crate::toolbar::update();
    handled
}

unsafe fn handle_key(msg: &MSG) -> bool {
    let key = msg.wparam;
    if key == VK_SHIFT || key == VK_CONTROL || key == VK_MENU {
        // Shift moves the brush under the mouse to the grid or off it. Ctrl
        // and Alt hide it, and Ctrl shows what a click would select.
        with(|m| {
            m.refresh_ghost();
            m.refresh_hovered();
        });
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
    let repeated = msg.lparam & (1 << 30) != 0;
    match key {
        // Held down, these would flicker.
        KEY_B | KEY_R if repeated && !ctrl => {}
        KEY_P if !ctrl => set_tool(Tool::Place),
        KEY_S if !ctrl => set_tool(Tool::Select),
        KEY_L if !ctrl => set_tool(Tool::Lasso),
        KEY_R if !ctrl => Command::Reference.run(),
        KEY_B if !ctrl => overlay::toggle_blocked(),
        // The rest is the editor's while it paints.
        _ if !mode() => return false,
        VK_DELETE | VK_BACK => delete(),
        KEY_G if repeated => {}
        KEY_G if ctrl => group(!shift),
        KEY_G => toggle_snap(),
        KEY_A if ctrl => select_all(),
        VK_ESCAPE | VK_RETURN if tool() == Tool::Reference => stop_moving_references(),
        VK_ESCAPE => {
            if !with(|m| m.deselect()) {
                set_tool(Tool::Select);
            }
        }
        VK_LEFT | VK_UP | VK_RIGHT | VK_DOWN if tool() == Tool::Reference => return with(|m| m.nudge_reference(key, shift)),
        VK_LEFT | VK_UP | VK_RIGHT | VK_DOWN => return with(|m| m.nudge(key, shift)),
        _ => return false,
    }
    true
}

/// Runs after the editor evaluates `code` in Ruby. Saves the sprites when
/// the editor saves the project, after the database and before the maps,
/// and forgets them when it closes or opens a project.
pub fn after_eval(code: &[u8], before: Before) {
    if let Some((id, open)) = before.saves {
        set_open(id, &open);
    }
    if let Some(id) = before.loads {
        on_load(id);
    }
    let code = code.trim_ascii();
    match code {
        b"rpgvx_save" => save_all(),
        b"rpgvx_load" | CLOSE_PROJECT => {
            crate::log!("project {}", if code == CLOSE_PROJECT { "closed" } else { "loaded" });
            with(|m| {
                *m = Mapper::default();
            });
            TOOL.store(0, Relaxed);
            TAGGED.store(false, Relaxed);
            // The next paint of the map view gives it.
            VIEW.store(0, Relaxed);
            crate::toolbar::update();
        }
        _ if code.starts_with(b"for event in ") => {
            if let Some((id, by)) = core::str::from_utf8(code).ok().and_then(shift::parse) {
                let painted = overlay::painted_layers();
                with(|m| m.on_shift(id, by, &painted));
                crate::toolbar::update();
            }
        }
        _ if code.starts_with(b"$data_maps.delete(") && code.windows(DELETE_MAP.len()).any(|c| c == DELETE_MAP) => {
            // The next new map can get its ID.
            let id = String::from_utf8_lossy(&code[18..]).split(')').next().and_then(|id| id.parse().ok()).unwrap_or(0);
            with(|m| m.histories.remove(&id));
        }
        _ => {}
    }
}

unsafe extern "system" fn view_proc(hwnd: HWND, msg: u32, wparam: usize, lparam: isize) -> isize {
    let handled = catch_unwind(AssertUnwindSafe(|| {
        let handled = on_view_message(hwnd, msg, wparam, lparam);
        if (WM_MOUSEMOVE..=WM_LBUTTONDBLCLK).contains(&msg) || msg == WM_RBUTTONUP || msg == WM_CAPTURECHANGED {
            crate::toolbar::update();
        }
        handled
    }));
    match handled {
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
    let selects = matches!(tool(), Tool::Select | Tool::Lasso) && mode();
    match msg {
        WM_LAYOUT => {
            let tagged = TAGGED.load(Relaxed);
            crate::palette_view::show_button(tagged);
            crate::palette_view::drop_open();
            if mode() {
                // Back from a map that does not use the mapper.
                show_hidden_layers();
            }
            crate::toolbar::update();
            Some(0)
        }
        WM_NOTICE => {
            show_notice();
            Some(0)
        }
        WM_ENTER_MODE => {
            enter_mode();
            crate::toolbar::update();
            Some(0)
        }
        WM_SETCURSOR if lparam as usize & 0xffff == HTCLIENT && mode() => {
            let cursor = with(|m| Some(m.cursor()))?;
            SetCursor(LoadCursorW(core::ptr::null_mut(), cursor as *const u16));
            Some(1)
        }
        // The editor would copy a tile of the map.
        WM_RBUTTONDOWN | WM_RBUTTONUP if mode() && tool() == Tool::Reference => Some(0),
        // The editor copies a tile of the map, which is from the map's tileset.
        WM_RBUTTONDOWN if mode() && !selects && other_tileset() => {
            use_tileset(0);
            None
        }
        WM_RBUTTONDOWN if selects => {
            SetFocus(hwnd);
            let point = to_map(hwnd, view, lparam)?;
            with(|m| m.select_at(point));
            Some(0)
        }
        WM_RBUTTONUP if selects => {
            let mut at = POINT { x: lparam as i16 as i32, y: (lparam >> 16) as i16 as i32 };
            ClientToScreen(hwnd, &mut at);
            selection_menu(hwnd, at);
            Some(0)
        }
        WM_MOUSEMOVE => {
            let point = to_map(hwnd, view, lparam)?;
            let dragging = with(|m| m.mouse_move(hwnd, point, snaps(wparam & MK_SHIFT != 0)));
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
                m.refresh_hovered();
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
            with(|m| {
                m.refresh_ghost();
                m.refresh_hovered();
            });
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

    /// What was done on the current map.
    fn history(&mut self) -> &mut History {
        self.histories.entry(self.map_id).or_default()
    }

    /// Adds `change` to what can be undone.
    fn record(&mut self, change: Change) {
        self.settle();
        self.history().record(change);
    }

    /// Records the sprites as they are, to undo the change about to happen.
    fn record_objects(&mut self) {
        let map = self.map();
        map.dirty = true;
        let sprites = map.sprites.clone();
        self.record(Change::Objects(sprites));
    }

    /// Records the reference images as they are, to undo the change about to
    /// happen.
    fn record_references(&mut self) {
        let list = self.references().list.clone();
        self.record(Change::References(list));
    }

    /// Finds what the editor's last stroke changed.
    fn settle(&mut self) {
        self.settle_as(None);
    }

    /// The same, with the map's Table as it was right after the stroke when
    /// it has changed again since.
    fn settle_as(&mut self, after: Option<&[u16]>) {
        let id = self.map_id;
        let Some(history) = self.histories.get_mut(&id).filter(|h| h.has_stroke()) else { return };
        let none = Marks::new();
        let marks = self.maps.get(&id).map_or(&none, |m| &m.marks);
        crate::ruby::with_map_table(id, |now, size| history.settle(after.unwrap_or(now), size, marks));
    }

    /// The tileset the palette shows and new sprites come from: 0 for the
    /// map's, and always that while the editor paints the map.
    fn active_tileset(&self) -> u32 {
        if mode() { self.chosen.get(&self.map_id).copied().unwrap_or(0) } else { 0 }
    }

    /// The tilesets, besides the map's, that the open map's sprites and the
    /// palette use.
    fn used_tilesets(&self) -> BTreeSet<u32> {
        let sprites = self.maps.get(&self.map_id).map_or(&[][..], |m| m.sprites.as_slice());
        sprites.iter().map(|s| s.tileset).chain(self.chosen.get(&self.map_id).copied()).filter(|&id| id != 0).collect()
    }

    fn read_tilesets(&mut self) {
        for id in self.used_tilesets() {
            self.tilesets.set(id, &read_tileset(id));
        }
        let id = match self.active_tileset() {
            0 => format!("$data_maps[{}].tileset_id", self.map_id),
            id => id.to_string(),
        };
        self.tileset_label = crate::ruby::get_string(&format!("(t = $data_tilesets[{id}]; '%03d: %s' % [t.id, t.name] rescue '')")).unwrap_or_default();
    }

    /// True when some tile of `brush` can be drawn.
    fn draws(&self, brush: &palette::Brush) -> bool {
        let tileset = self.tilesets.get(self.active_tileset());
        brush.tiles.iter().flatten().any(|&id| tileset.draws(id))
    }

    /// The current map's reference images, read from their file the first
    /// time.
    fn references(&mut self) -> &mut References {
        let id = self.map_id;
        self.references.entry(id).or_insert_with(|| references::load(id))
    }

    fn save_references(&mut self) {
        let id = self.map_id;
        if id > 0 {
            references::save(id, self.references());
        }
    }

    fn show_references(&mut self, shown: bool) {
        if self.map_id <= 0 || self.references().shown == shown {
            return;
        }
        self.references().shown = shown;
        self.save_references();
        overlay::redraw();
    }

    /// Repaints where the selected reference image is, with its handles.
    fn repaint_reference(&mut self) {
        let margin = reach();
        if let Some((x, y, w, h)) = self.references().current().map(|r| r.rect()) {
            unsafe { invalidate(Some((x - margin, y - margin, w + 2 * margin, h + 2 * margin))) };
        }
    }

    /// Changes the selected reference image as one step of undo.
    fn change_reference(&mut self, change: impl FnOnce(&mut Reference)) {
        self.show_references(true);
        self.nudging = false;
        self.repaint_reference();
        self.record_references();
        if let Some(r) = self.references().current() {
            change(r);
        }
        self.repaint_reference();
        self.save_references();
    }

    fn add_reference(&mut self, reference: Reference) {
        if self.map_id <= 0 {
            return;
        }
        crate::log!("map {}: reference image {}", self.map_id, reference.file);
        self.record_references();
        let references = self.references();
        references.list.push(reference);
        references.selected = Some(references.list.len() - 1);
        references.shown = true;
        self.save_references();
    }

    fn remove_reference(&mut self, index: usize) {
        self.drag = None;
        self.nudging = false;
        if index >= self.references().list.len() {
            return;
        }
        self.record_references();
        let references = self.references();
        references.list.remove(index);
        references.selected = references.list.len().checked_sub(1);
        self.save_references();
        overlay::redraw();
    }

    /// Moves the selected reference image by arrow `key`, a tile when `tile`
    /// is true.
    fn nudge_reference(&mut self, key: usize, tile: bool) -> bool {
        if self.references().selected.is_none() {
            return false;
        }
        let (dx, dy) = arrow(key, tile);
        self.repaint_reference();
        if !std::mem::replace(&mut self.nudging, true) {
            self.record_references();
        }
        if let Some(r) = self.references().current() {
            (r.x, r.y) = (r.x + dx, r.y + dy);
        }
        self.repaint_reference();
        self.save_references();
        true
    }

    /// Selects the reference image at `point`. Returns what the mouse has of
    /// it.
    fn select_reference(&mut self, point: (i32, i32)) -> Option<Hold> {
        let (index, hold) = self.references().hit(point, reach())?;
        self.repaint_reference();
        self.references().selected = Some(index);
        self.repaint_reference();
        Some(hold)
    }

    fn press_reference(&mut self, point: (i32, i32)) -> bool {
        self.nudging = false;
        let Some(hold) = self.select_reference(point) else { return false };
        let Some(r) = self.references().current() else { return false };
        let grab = (point.0 - r.x, point.1 - r.y);
        let opposite = match hold {
            Hold::Corner(corner) => r.corners()[(corner + 2) % 4],
            Hold::Inside => (0, 0),
        };
        self.drag = Some(Drag::Reference { hold, grab, opposite, moved: false });
        true
    }

    /// Moves what the mouse has of the reference image to `point`.
    fn drag_reference(&mut self, point: (i32, i32), snap: bool) {
        let Some(Drag::Reference { hold, grab, opposite, moved }) = self.drag else { return };
        self.repaint_reference();
        let before = self.references().list.clone();
        let on_grid = |(x, y): (i32, i32)| if snap { (round_to_tile(x), round_to_tile(y)) } else { (x, y) };
        let Some(r) = self.references().current() else { return };
        let from = r.rect();
        match hold {
            Hold::Inside => (r.x, r.y) = on_grid((point.0 - grab.0, point.1 - grab.1)),
            Hold::Corner(corner) => r.resize(corner, opposite, on_grid(point)),
        }
        if r.rect() != from && !moved {
            self.record(Change::References(before));
            if let Some(Drag::Reference { moved, .. }) = &mut self.drag {
                *moved = true;
            }
        }
        self.repaint_reference();
    }

    fn status(&self) -> Status {
        let (tileset, other_tileset) = (self.tileset_label.clone(), self.active_tileset() != 0);
        let mut status = Status { open: self.map_id > 0, selected: self.selected.len(), tileset, other_tileset, ..Default::default() };
        let now = unsafe { GetTickCount() };
        status.note = self.note.as_ref().filter(|note| now.wrapping_sub(note.1) < NOTE_TIME).map(|note| note.0.clone());
        status.can_redo = self.histories.get(&self.map_id).is_some_and(History::can_redo);
        if let Some(references) = self.references.get(&self.map_id) {
            status.references = references.list.len();
            status.references_shown = references.shown && !references.list.is_empty();
            if let Some(r) = references.selected.and_then(|i| references.list.get(i)) {
                (status.reference_name, status.reference_opacity, status.reference_blend) = (r.file.clone(), Some(r.opacity), r.blend);
            }
        }
        let Some(map) = self.maps.get(&self.map_id) else { return status };
        let mut groups: Vec<u32> = self.selected.iter().filter_map(|&i| map.sprites.get(i)).map(|s| s.group).collect();
        groups.sort_unstable();
        groups.dedup();
        status.whole_group = groups.len() == 1 && groups[0] != 0;
        status.groups = groups.iter().filter(|&&g| g != 0).count();
        match &self.drag {
            Some(Drag::Move { anchor, moved: true, .. }) => status.moving = map.sprites.get(*anchor).map(|s| (s.x, s.y)),
            Some(Drag::Area { .. }) => status.selecting = true,
            _ => {}
        }
        status
    }

    /// The frames around the groups that `sprites` are in.
    fn group_frames(&self, sprites: &[usize]) -> Vec<Rect> {
        let Some(map) = self.maps.get(&self.map_id) else { return Vec::new() };
        let mut frames: Vec<(u32, Rect)> = Vec::new();
        for s in sprites.iter().filter_map(|&i| map.sprites.get(i)).filter(|s| s.group != 0) {
            match frames.iter_mut().find(|f| f.0 == s.group) {
                Some(frame) => frame.1 = union(frame.1, s.rect()),
                None => frames.push((s.group, s.rect())),
            }
        }
        let m = GROUP_MARGIN;
        frames.into_iter().map(|(_, (x, y, w, h))| (x - m, y - m, w + 2 * m, h + 2 * m)).collect()
    }

    fn rects(&self, sprites: &[usize]) -> Vec<Rect> {
        let Some(map) = self.maps.get(&self.map_id) else { return Vec::new() };
        sprites.iter().filter_map(|&i| map.sprites.get(i)).map(Sprite::rect).collect()
    }

    /// The sprite under the mouse and its group, unless they are selected.
    fn hovered_unit(&self) -> Vec<usize> {
        let Some(map) = self.maps.get(&self.map_id) else { return Vec::new() };
        self.hovered.filter(|&i| i < map.sprites.len() && !self.selected.contains(&i)).map(|i| unit_of(&map.sprites, i)).unwrap_or_default()
    }

    /// Repaints the outlines of the selection and of what is under the
    /// mouse. Call it before and after they change.
    fn repaint_marks(&self) {
        let hovered = self.hovered_unit();
        for sprites in [&self.selected, &hovered] {
            for rect in self.rects(sprites) {
                unsafe { invalidate(Some(rect)) };
            }
            for frame in self.group_frames(sprites) {
                unsafe { invalidate_frame(frame) };
            }
        }
    }

    /// Selects `sprites`, repainting the outlines that change.
    fn select(&mut self, sprites: Vec<usize>) {
        if sprites == self.selected {
            return;
        }
        self.repaint_marks();
        self.selected = sprites;
        self.repaint_marks();
    }

    fn select_all(&mut self) {
        let all = (0..self.map().sprites.len()).collect();
        self.nudging = false;
        self.select(all);
    }

    /// Selects the sprite at `point` and its group for a right click, unless
    /// it is selected.
    fn select_at(&mut self, point: (i32, i32)) {
        let Some(hit) = self.pick(point).filter(|hit| !self.selected.contains(hit)) else { return };
        let unit = unit_of(&self.maps[&self.map_id].sprites, hit);
        self.nudging = false;
        self.select(unit);
    }

    /// Finds again what a click where the mouse is would select or drag.
    fn refresh_hovered(&mut self) {
        let point = self.hover.filter(|_| mode() && self.drag.is_none());
        self.hold = point.filter(|_| tool() == Tool::Reference).and_then(|p| self.references().hit(p, reach())).map(|h| h.1);
        let hit = point.and_then(|point| match tool() {
            Tool::Select => self.pick(point),
            _ if unsafe { key_down(VK_CONTROL) } => self.pick(point),
            Tool::Lasso => self.pick(point).filter(|hit| self.selected.contains(hit)),
            _ => None,
        });
        if hit != self.hovered {
            self.repaint_marks();
            self.hovered = hit;
            self.repaint_marks();
        }
    }

    /// The mouse cursor over the map view, a system cursor's ID.
    fn cursor(&self) -> usize {
        match &self.drag {
            Some(Drag::Area { .. }) => IDC_CROSS,
            Some(Drag::Move { .. }) => IDC_SIZEALL,
            Some(Drag::Reference { hold, .. }) => hold_cursor(*hold),
            None if self.hold.is_some() => self.hold.map_or(IDC_ARROW, hold_cursor),
            None if self.hovered.is_some() => IDC_SIZEALL,
            None if tool() == Tool::Lasso => IDC_CROSS,
            // The palette has nothing that can be placed.
            None if tool() == Tool::Place && !self.places() => IDC_NO,
            None => IDC_ARROW,
        }
    }

    /// True when the palette has tiles that the Place tool can place.
    fn places(&self) -> bool {
        let view = VIEW.load(Relaxed) as *const u8;
        !view.is_null() && unsafe { palette::brush(view, self.active_tileset() != 0) }.is_some_and(|b| self.draws(&b))
    }

    /// The mouse in map pixels, if the brush shows under it.
    unsafe fn ghost_point(&self) -> Option<(i32, i32)> {
        let hidden = !mode() || tool() != Tool::Place || self.drag.is_some() || key_down(VK_CONTROL) || key_down(VK_MENU);
        self.hover.filter(|_| !hidden)
    }

    /// Repaints where the brush under the mouse was and where it is now.
    fn refresh_ghost(&mut self) {
        unsafe {
            invalidate(self.ghost.as_ref().map(Sprite::rect));
            let view = VIEW.load(Relaxed) as *const u8;
            if let (Some(point), Some(size)) = (self.ghost_point(), palette::brush_size(view)) {
                // The brush can be smaller than this, without its empty rows
                // and columns, and then the grid can move it by a tile.
                let (x, y) = place_at(point, size, ANCHOR.load(Relaxed), false);
                invalidate(Some((x - T, y - T, (size.0 as i32 + 2) * T, (size.1 as i32 + 2) * T)));
            }
        }
    }

    /// Works on map `map_id` from now on.
    fn show_map(&mut self, map_id: i32) {
        if map_id == self.map_id {
            return;
        }
        self.map_id = map_id;
        // The new map can have another tileset chosen.
        crate::palette_view::redraw();
        self.selected.clear();
        self.hovered = None;
        self.drag = None;
        self.nudging = false;
        self.note = None;
        if tool() == Tool::Reference {
            TOOL.store(TOOL_BEFORE.load(Relaxed), Relaxed);
        }
    }

    fn items(&mut self, map_id: i32, names: &[String], flags: &[u16], shown: [bool; 2], fogs: &[Option<Fog>; 2]) -> (Vec<Item>, Vec<Outline>, Vec<(i32, i32)>) {
        self.ghost = None;
        self.shown = shown;
        if map_id <= 0 {
            return Default::default();
        }
        self.tilesets.map.set_names(names);
        if self.tilesets.map.flags != flags {
            self.tilesets.map.flags = flags.to_vec();
        }
        self.maps.entry(map_id).or_insert_with(|| load(map_id));
        if self.used_tilesets().into_iter().any(|id| !self.tilesets.has(id)) {
            self.read_tilesets();
        }
        let tileset = self.active_tileset();
        let view = VIEW.load(Relaxed) as *const u8;
        if let Some(point) = unsafe { self.ghost_point() } {
            let brush = unsafe { palette::brush(view, tileset != 0) };
            if let Some(b) = brush.filter(|b| self.draws(b)) {
                let (x, y) = place_at(point, (b.width, b.height), ANCHOR.load(Relaxed), snaps(unsafe { key_down(VK_SHIFT) }));
                self.ghost = Some(Sprite { x, y, width: b.width, height: b.height, group: 0, tileset, tiles: b.tiles });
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
            for (layer, tiles) in self.tilesets.get(s.tileset).split(&s.tiles).into_iter().enumerate() {
                if shown[layer] && tiles.iter().flatten().any(|&id| id != 0) {
                    let image = self.tilesets.image(s.tileset, s.width, s.height, &tiles);
                    // Before the first save the note has no fog for the layer.
                    let (id, depth, fog_opacity, blend) = fogs[layer].as_ref().map_or((LAYERS[layer].id, LAYERS[layer].depth, 255, 0), |f| (f.id, f.depth, f.opacity.clamp(0, 255), f.blend));
                    items.push(Item { x: s.x, y: s.y, opacity: mul(opacity, fog_opacity as u8), blend, depth, id, image });
                }
            }
        }
        let (mut area, mut lasso) = (Vec::new(), Vec::new());
        match &self.drag {
            Some(Drag::Area { points, lasso: true, .. }) => lasso = points.clone(),
            Some(Drag::Area { points, .. }) => area.push(area_rect(points)),
            _ => {}
        }
        let hovered = self.hovered_unit();
        let kinds = [
            (self.rects(&hovered), OutlineKind::Hovered),
            (self.group_frames(&hovered), OutlineKind::Group),
            (self.group_frames(&self.selected), OutlineKind::Group),
            (self.rects(&self.selected), OutlineKind::Selected),
            (area, OutlineKind::Selected),
        ];
        let outlines = kinds.into_iter().flat_map(|(rects, kind)| rects.into_iter().map(move |(x, y, width, height)| Outline { x, y, width, height, kind })).collect();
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
                    self.refresh_hovered();
                }
                return false;
            }
            Some(Drag::Move { anchor, grab, from, moved, .. }) => {
                let Some(map) = self.maps.get(&self.map_id) else { return true };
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
                let places: Vec<_> = from.iter().map(|&(i, fx, fy)| (i, fx + x - ax, fy + y - ay)).collect();
                if !std::mem::replace(moved, true) {
                    self.record_objects();
                }
                self.move_to(&places);
                return true;
            }
            Some(Drag::Reference { .. }) => {
                self.drag_reference(point, snap);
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

    /// Moves each sprite of `places`, which are the selected ones, to its new
    /// place.
    fn move_to(&mut self, places: &[(usize, i32, i32)]) {
        self.repaint_marks();
        let map = self.map();
        for &(i, x, y) in places {
            if let Some(sprite) = map.sprites.get_mut(i) {
                (sprite.x, sprite.y) = (x, y);
            }
        }
        self.repaint_marks();
        mark_modified();
    }

    /// Ends a drag, `done` when the mouse button was released. False when
    /// there was none.
    fn release(&mut self, done: bool) -> bool {
        match self.drag.take() {
            None => return false,
            Some(Drag::Reference { moved: true, .. }) => self.save_references(),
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

    /// Handles a click at `point`, with `keys` held. It places the brush, or
    /// starts to move the selection, or starts to select by area, depending
    /// on the tool, the keys and what is at `point`. True when the mouse now
    /// drags.
    unsafe fn press(&mut self, view: *const u8, point: (i32, i32), keys: Keys) -> bool {
        self.nudging = false;
        if self.map_id <= 0 {
            return false;
        }
        if let Some(error) = self.map().error.clone() {
            self.notice = Some(format!("The parallax sprites of this map could not be read, so it cannot change.\n\n{}: {error}", sprites::file(self.map_id)));
            return false;
        }
        if tool() == Tool::Reference {
            return self.press_reference(point);
        }
        let selects = matches!(tool(), Tool::Select | Tool::Lasso) || keys.ctrl || keys.alt;
        let lasso = keys.alt || (tool() == Tool::Lasso && !keys.ctrl);
        let add = keys.shift || (tool() == Tool::Select && keys.ctrl);
        if selects {
            let hit = if keys.alt { None } else { self.pick(point) };
            // A lasso can start on a sprite, but selected ones move.
            if let Some(hit) = hit.filter(|hit| !lasso || self.selected.contains(hit)) {
                self.grab(hit, point, add);
                return true;
            }
            let kept = if add { self.selected.clone() } else { Vec::new() };
            self.select(kept.clone());
            let units = units(&self.maps[&self.map_id].sprites, &self.tilesets, self.shown);
            let points = if lasso { vec![point] } else { vec![point, point] };
            self.drag = Some(Drag::Area { points, lasso, kept, units });
            if keys.alt {
                LASSO_ALT.store(true, Relaxed);
            }
            return true;
        }
        self.select(Vec::new());
        let tileset = self.active_tileset();
        let brush = palette::brush(view, tileset != 0).filter(|b| self.draws(b));
        let Some(brush) = brush else {
            // Region mode, every tile left out, or only autotiles, which
            // sprites do not hold.
            MessageBeep(MB_ICONWARNING);
            return false;
        };
        let (x, y) = place_at(point, (brush.width, brush.height), ANCHOR.load(Relaxed), snaps(keys.shift));
        let sprite = Sprite { x, y, width: brush.width, height: brush.height, group: 0, tileset, tiles: brush.tiles };
        let rect = sprite.rect();
        self.record_objects();
        let map = self.map();
        map.sprites.push(sprite);
        let index = map.sprites.len() - 1;
        self.select(vec![index]);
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
                let tiles = &self.tilesets.get(s.tileset).split(&s.tiles)[layer];
                if tiles.iter().flatten().all(|&id| id == 0) {
                    continue;
                }
                let image = self.tilesets.image(s.tileset, s.width, s.height, tiles);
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
        for frame in self.group_frames(&selected) {
            unsafe { invalidate_frame(frame) };
        }
        self.hovered = None;
        self.record_objects();
        let map = self.map();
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
        let Some(map) = self.maps.get(&self.map_id) else {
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
        self.record_objects();
        self.repaint_marks();
        let map = self.map();
        for &i in &selected {
            if let Some(sprite) = map.sprites.get_mut(i) {
                sprite.group = group;
            }
        }
        self.repaint_marks();
        mark_modified();
    }

    /// Undoes the last change of the current map, or with `back` false redoes
    /// the last undone. False when there is none.
    fn undo(&mut self, back: bool) -> bool {
        self.drag = None;
        self.nudging = false;
        self.note = None;
        if self.map_id <= 0 {
            return false;
        }
        self.settle();
        while let Some(change) = self.history().take(back) {
            if let Some((other, did)) = self.swap(change, back) {
                self.history().put_back(back, other);
                self.note = Some((format!("{}: {did}", if back { "Undone" } else { "Redone" }), unsafe { GetTickCount() }));
                mark_modified();
                overlay::redraw();
                return true;
            }
        }
        false
    }

    /// Puts things as `change` has them. Returns the change that takes that
    /// back, and what the user had done, or did again with `back` false. None
    /// when that is nothing.
    fn swap(&mut self, change: Change, back: bool) -> Option<(Change, String)> {
        let id = self.map_id;
        match change {
            Change::Objects(mut sprites) => {
                self.selected.clear();
                self.hovered = None;
                let map = self.map();
                std::mem::swap(&mut map.sprites, &mut sprites);
                map.dirty = true;
                let did = if back { describe(&map.sprites, &sprites) } else { describe(&sprites, &map.sprites) };
                Some((Change::Objects(sprites), did))
            }
            Change::References(mut list) => {
                let references = self.references();
                references.swap(&mut list);
                let did = if back { references::describe(&references.list, &list) } else { references::describe(&list, &references.list) };
                self.save_references();
                Some((Change::References(list), did))
            }
            Change::Tiles(mut tiles) => {
                let mut none = Marks::new();
                let marks = self.maps.get_mut(&id).map_or(&mut none, |m| &mut m.marks);
                if crate::ruby::with_map_table(id, |table, size| tiles.swap(table, size, marks)) != Some(true) {
                    crate::log!("map {id}: its tiles changed, so what the editor did is not undone");
                    self.history().forget_editors();
                    return None;
                }
                self.show_editors_change();
                let did = format!("painted {}", tiles.what());
                Some((Change::Tiles(tiles), did))
            }
            Change::Event { id: event, data } => {
                let answer = run_ruby(&swap_event_code(event, data.as_deref()));
                let answer = answer.map_err(|e| crate::log!("map {id}: event {event} could not go back: {e}")).ok()?;
                let mut parts = answer.splitn(3, '/');
                let (old, moved, name) = (parts.next()?, parts.next()?, parts.next()?);
                let old = Some(old.to_string()).filter(|old| !old.is_empty());
                if old == data {
                    return None;
                }
                self.show_editors_change();
                let did = match (if back { &data } else { &old }, if back { &old } else { &data }) {
                    (None, _) => "added",
                    (_, None) => "deleted",
                    _ if moved == "1" => "moved",
                    _ => "changed",
                };
                Some((Change::Event { id: event, data: old }, format!("{did} event {name}")))
            }
            Change::Shift { by, mut placed } => {
                let size = ((self.map_size.0 / T) as usize, (self.map_size.1 / T) as usize);
                if let Err(e) = run_ruby(&shift::code(id, size, by)) {
                    crate::log!("map {id}: could not shift back: {e}");
                    self.history().forget_editors();
                    return None;
                }
                crate::ruby::with_map_table(id, |table, size| shift::table(table, size, by));
                if let Some((sprites, list)) = &mut placed {
                    self.selected.clear();
                    self.hovered = None;
                    std::mem::swap(&mut self.map().sprites, sprites);
                    self.references().swap(list);
                    self.shift_marks(by);
                    self.save_references();
                }
                self.show_editors_change();
                Some((Change::Shift { by: (-by.0, -by.1), placed }, "shifted the map".into()))
            }
            Change::Start { who, place } => {
                let [map, x, y] = place;
                let code = format!("begin; s = position_base({who}); o = [s.start_map_id, s.start_x, s.start_y]; s.start_map_id, s.start_x, s.start_y = {map}, {x}, {y}; o.join(','); rescue Exception => e; '!' + e.message.to_s; end");
                let old: Vec<i32> = run_ruby(&code).ok()?.split(',').filter_map(|n| n.parse().ok()).collect();
                let old: [i32; 3] = old.try_into().ok()?;
                if old == place {
                    return None;
                }
                self.show_editors_change();
                let what = ["player", "boat", "ship", "airship"].get(who as usize)?;
                Some((Change::Start { who, place: old }, format!("moved the {what}'s start")))
            }
        }
    }

    /// The editor moves map `id` by `by` cells with its tiles, events and start
    /// positions. What the mapper has on it goes along.
    /// The images `painted` of other fogs stay, and the user should know.
    fn on_shift(&mut self, id: i32, by: By, painted: &[String]) {
        if id != self.map_id || by == (0, 0) {
            return;
        }
        crate::log!("map {id}: shifted by {by:?}");
        self.drag = None;
        self.nudging = false;
        self.note = None;
        let placed = TAGGED.load(Relaxed).then(|| {
            let before = (self.map().sprites.clone(), self.references().list.clone());
            let size = self.map_size;
            shift::sprites(&mut self.map().sprites, size, by);
            shift::references(&mut self.references().list, size, by);
            self.shift_marks(by);
            before
        });
        self.record(Change::Shift { by: (-by.0, -by.1), placed });
        self.save_references();
        if !painted.is_empty() {
            self.notice = Some(shift::notice(painted, by, (self.map_size.0 / T, self.map_size.1 / T)));
            unsafe { PostMessageW(VIEW_HWND.load(Relaxed) as HWND, WM_NOTICE, 0, 0) };
        }
        overlay::redraw();
    }

    /// Moves the cells that the mapper blocked, and has the map saved again.
    fn shift_marks(&mut self, by: By) {
        let size = ((self.map_size.0 / T) as usize, (self.map_size.1 / T) as usize);
        let map = self.map();
        map.marks = shift::marks(&map.marks, size, by);
        map.dirty = true;
    }

    /// Shows the map's tiles and events as they are now, and has the editor
    /// save them.
    fn show_editors_change(&self) {
        if let (Some(build), Some(view)) = (overlay::build(), view()) {
            unsafe { crate::native_undo::refresh(build, view, palette::document(view), self.map_id) };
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
        let (dx, dy) = arrow(key, tile);
        if !std::mem::replace(&mut self.nudging, true) {
            self.record_objects();
        }
        let selected = self.selected.clone();
        let map = self.map();
        let places: Vec<_> = selected.iter().filter_map(|&i| map.sprites.get(i).map(|s| (i, s.x + dx, s.y + dy))).collect();
        self.move_to(&places);
        true
    }
}

/// How far arrow `key` moves things, in map pixels: a pixel, or a tile.
fn arrow(key: usize, tile: bool) -> (i32, i32) {
    let step = if tile { T } else { 1 };
    match key {
        VK_LEFT => (-step, 0),
        VK_RIGHT => (step, 0),
        VK_UP => (0, -step),
        _ => (0, step),
    }
}

/// How near the mouse must be to a corner of a reference image to take it, in
/// map pixels: the same on screen at every zoom.
fn reach() -> i32 {
    let view = VIEW.load(Relaxed) as *const u8;
    let tile = if view.is_null() { T } else { unsafe { tile_size(view) }.unwrap_or(T) };
    overlay::HANDLE * T / tile
}

fn hold_cursor(hold: Hold) -> usize {
    match hold {
        Hold::Inside => IDC_SIZEALL,
        Hold::Corner(0 | 2) => IDC_SIZENWSE,
        Hold::Corner(_) => IDC_SIZENESW,
    }
}

/// The Ruby code that makes event `id` of the open map the one in `data`, or
/// takes it off the map for None. Its value is what the event was, in the same
/// form, whether it moved, and its name, with slashes between them.
fn swap_event_code(id: i32, data: Option<&str>) -> String {
    let new = data.map_or("nil".into(), |hex| format!("Marshal.load(['{hex}'].pack('H*'))"));
    format!("begin; o = $data_events[{id}]; n = {new}; n ? $data_events[{id}] = n : $data_events.delete({id}); [o ? Marshal.dump(o).unpack('H*')[0] : '', o && n && [o.x, o.y] != [n.x, n.y] ? 1 : 0, (n || o).name].join('/'); rescue Exception => e; '!' + e.message.to_s; end")
}

/// What turned the sprites `before` into `after`, such as "moved 3 objects".
fn describe(before: &[Sprite], after: &[Sprite]) -> String {
    if before.len() != after.len() {
        let what = if after.len() > before.len() { "placed" } else { "deleted" };
        return format!("{what} {}", objects(after.len().abs_diff(before.len())));
    }
    let count = |changed: fn(&Sprite, &Sprite) -> bool| before.iter().zip(after).filter(|(a, b)| changed(a, b)).count();
    let moved = count(|a, b| (a.x, a.y) != (b.x, b.y));
    if moved > 0 {
        return format!("moved {}", objects(moved));
    }
    let grouped = before.iter().zip(after).any(|(a, b)| a.group != b.group && b.group != 0);
    format!("{} {}", if grouped { "grouped" } else { "ungrouped" }, objects(count(|a, b| a.group != b.group)))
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
fn units(sprites: &[Sprite], tilesets: &Tilesets, shown: [bool; 2]) -> Vec<Unit> {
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
        let [below, above] = tilesets.get(s.tileset).split(&s.tiles);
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

/// The top left corner of a brush of `width` by `height` tiles placed with the
/// mouse at (`x`, `y`): its point `anchor` is there, or with `snap` as near as
/// the grid allows. See ANCHOR.
fn place_at((x, y): (i32, i32), (width, height): (usize, usize), anchor: usize, snap: bool) -> (i32, i32) {
    // 0 is the start of a side, 1 its middle and 2 its end.
    let (across, down) = (anchor as i32 % 3, anchor as i32 / 3);
    let (left, top) = (x - width as i32 * T * across / 2, y - height as i32 * T * down / 2);
    if snap { (round_to_tile(left), round_to_tile(top)) } else { (left, top) }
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

unsafe fn message_box(text: &str, flags: u32) -> i32 {
    let view = VIEW_HWND.load(Relaxed) as HWND;
    let owner = if view.is_null() { view } else { GetAncestor(view, GA_ROOT) };
    MessageBoxW(owner, wide(text).as_ptr(), wide(CAPTION).as_ptr(), flags)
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
    // The save changes regions, which are not the user's to undo.
    with(|m| m.settle());
    let maps: Vec<(i32, Vec<Sprite>, Option<Saved>, bool, Marks, BTreeSet<Cell>)> = with(|m| {
        let saved = |s: &MapSprites| Some(Saved { signature: s.signature.clone()?, blocked: s.blocked.clone(), open: s.open.clone() });
        m.maps.iter().filter(|(_, s)| s.error.is_none()).map(|(&id, s)| (id, s.sprites.clone(), saved(s), s.dirty, s.marks.clone(), s.open.clone())).collect()
    });
    let mut errors = Vec::new();
    for (id, list, saved, dirty, mut marks, was_open) in maps {
        let open = read_open(id).unwrap_or_else(|| was_open.clone());
        if !dirty && saved.is_none() && open == was_open {
            // No sprites and no file.
            continue;
        }
        match save_map(id, &list, saved.filter(|_| !dirty), &mut marks, &open, &was_open) {
            Ok(saved) => with(|m| {
                if let Some(s) = m.maps.get_mut(&id) {
                    s.dirty = false;
                    s.signature = Some(saved.signature);
                    s.blocked = saved.blocked;
                    s.saved_marks = marks.clone();
                    s.marks = marks;
                    s.open = saved.open;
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
    blocked: Option<Vec<Cell>>,
    /// See MapSprites::open.
    open: BTreeSet<Cell>,
}

/// Runs `code`, whose value is a string that starts with "!" for an error.
fn run_ruby(code: &str) -> Result<String, String> {
    let answer = crate::ruby::get_string(code).ok_or("Ruby gave no answer")?;
    match answer.strip_prefix('!') {
        Some(error) => Err(error.to_string()),
        None => Ok(answer),
    }
}

/// Tileset `id` in the database, or an empty one when it is gone. Its sprites
/// stay in the map's file, and show again when it is back.
fn read_tileset(id: u32) -> Info {
    let code = format!("begin; t = $data_tilesets[{id}]; t.flags._dump(0).unpack('H*')[0] + ',' + t.tileset_names.join('|'); rescue Exception => e; '!' + e.message.to_s; end");
    let read = || {
        let text = run_ruby(&code).ok()?;
        let (flags, names) = text.split_once(',')?;
        Some(Info { names: names.split('|').map(String::from).collect(), flags: Table::from_hex(flags)?.data })
    };
    read().unwrap_or_else(|| {
        crate::log!("tileset {id} is not in the database");
        Info::default()
    })
}

/// Saves map `id`'s sprites, `list`: their images, fog blocks and file when
/// they or the tileset changed since `saved`, then the regions of the cells
/// they block when the map has the tag. `saved` is None when the sprites
/// changed. `marks` are the map's, see regions.rs, and `open` the cells that
/// the user keeps open, which were `was_open` in the file.
fn save_map(id: i32, list: &[Sprite], saved: Option<Saved>, marks: &mut Marks, open: &BTreeSet<Cell>, was_open: &BTreeSet<Cell>) -> Result<Saved, String> {
    let info = run_ruby(&format!(
        "begin; m = $data_maps[{id}] || load_data(sprintf('Data/Map%03d.rvdata2', {id})); t = $data_tilesets[m.tileset_id]; [m.width, m.height, m.note.to_s.downcase.include?('{TAG}') ? 1 : 0, t.flags._dump(0).unpack('H*')[0], t.tileset_names.join('|')].join(','); rescue Exception => e; '!' + e.message.to_s; end"
    ))?;
    let mut parts = info.splitn(5, ',');
    let mut number = || parts.next().and_then(|v| v.parse::<usize>().ok()).filter(|&v| v > 0).ok_or(format!("the map's size is {info:?}"));
    let (width, height) = (number()?, number()?);
    let tagged = parts.next() == Some("1");
    let flags = parts.next().and_then(Table::from_hex).ok_or("could not read the tileset's flags")?.data;
    let names: Vec<String> = parts.next().unwrap_or_default().split('|').map(String::from).collect();
    let others: BTreeSet<u32> = list.iter().map(|s| s.tileset).filter(|&t| t != 0).collect();
    if let Some(saved) = saved.as_ref().filter(|_| !tagged) {
        // A map that does not use the mapper stays as it is, also after a
        // change to its tileset.
        return Ok(Saved { signature: saved.signature.clone(), blocked: saved.blocked.clone(), open: was_open.clone() });
    }
    let open = if tagged { open } else { was_open };
    let mut infos: HashMap<u32, Info> = others.into_iter().map(|t| (t, read_tileset(t))).collect();
    infos.insert(0, Info { names, flags });
    let signature = sprites::signature(list, &infos);
    let saved = saved.filter(|s| s.signature == signature);
    let mut blocked = saved.as_ref().and_then(|s| s.blocked.clone());
    if saved.is_none() || (tagged && blocked.is_none()) {
        let mut tilesets = Tilesets::default();
        for (&tileset, info) in &infos {
            tilesets.set(tileset, info);
        }
        if saved.is_none() {
            let started = unsafe { GetTickCount() };
            save_images(id, list, &mut tilesets, (width, height), &signature, marks, open)?;
            crate::log!("map {id}: saved {} sprites in {} ms", list.len(), unsafe { GetTickCount() }.wrapping_sub(started));
        }
        let all: Vec<&Sprite> = list.iter().collect();
        let cells = passage::blocked(&all, width, height, |tileset, id| tilesets.get(tileset).blocks(id));
        blocked = Some(cells_where(&cells, width).collect());
    }
    if let Some(blocked) = blocked.as_ref().filter(|_| tagged) {
        if mark_regions(id, blocked, marks, open)? || open != was_open {
            run_ruby(&format!("begin; {}; 'ok'; rescue Exception => e; '!' + e.message.to_s; end", sprites::save_code(id, list, &signature, marks, open)))?;
        }
    }
    Ok(Saved { signature, blocked, open: open.clone() })
}

/// Draws the layers of map `id`, `size` cells large, to images, puts their
/// fog blocks in the map's note, and saves the map and the sprites' file.
fn save_images(id: i32, list: &[Sprite], tilesets: &mut Tilesets, size: (usize, usize), signature: &str, marks: &Marks, open: &BTreeSet<Cell>) -> Result<(), String> {
    // Without the sprites' file, images with these names are not the mapper's.
    let taken = (0..LAYERS.len()).map(|l| format!("{FOGS}/{}.png", fog_name(id, l))).find(|path| Path::new(path).exists());
    if let Some(path) = taken.filter(|_| !Path::new(&sprites::file(id)).exists()) {
        return Err(format!("{path} is there already, and the mapper did not make it. Give it another name, and save again."));
    }
    let split: Vec<_> = list.iter().map(|s| tilesets.get(s.tileset).split(&s.tiles)).collect();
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
            let image = tilesets.image(s.tileset, s.width, s.height, &split[i][layer]);
            let src = image.at_zoom(0);
            pixels.draw(s.x as i64, s.y as i64, src, 0, 0, src.width, src.height);
        }
        std::fs::create_dir_all(FOGS).map_err(|e| format!("{FOGS}: {e}"))?;
        pixels.save(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        layers.push(layer);
    }
    let own: Vec<Own> = (0..LAYERS.len()).map(|l| Own { name: fog_name(id, l), depth: LAYERS[l].depth, id: LAYERS[l].id, exists: layers.contains(&l) }).collect();
    let map = format!("m = $data_maps[{id}] || load_data(sprintf('Data/Map%03d.rvdata2', {id}))");
    let hex = run_ruby(&format!("begin; {map}; m.note.to_s.unpack('H*')[0]; rescue Exception => e; '!' + e.message.to_s; end"))?;
    let bytes: Option<Vec<u8>> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok()).collect();
    let note = bytes.and_then(|b| String::from_utf8(b).ok()).ok_or("the map's note could not be read")?;
    let new = fog_note::with_own(&note, &own);
    let set = if new == note {
        String::new()
    } else {
        let hex: String = new.bytes().map(|b| format!("{b:02x}")).collect();
        format!("m.note = ['{hex}'].pack('H*').force_encoding('UTF-8'); ")
    };
    let code = format!(
        "begin; {map}; {set}save_data(m, sprintf('Data/Map%03d.rvdata2', {id})); {save}; 'ok'; rescue Exception => e; '!' + e.message.to_s; end",
        save = sprites::save_code(id, list, signature, marks, open),
    );
    without_open(id, || run_ruby(&code))?;
    for path in emptied {
        std::fs::remove_file(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        crate::log!("map {id}: deleted {}, its layer has no tiles", path.display());
    }
    Ok(())
}

/// The cells of a map `width` cells wide that are true in `cells`, row by
/// row.
fn cells_where(cells: &[bool], width: usize) -> impl Iterator<Item = Cell> + '_ {
    (0..cells.len()).filter(|&i| cells[i]).map(move |i| [i % width, i / width])
}

/// The code that reads map `id` into `m` and its Table into `t`.
fn map_code(id: i32) -> String {
    format!("m = $data_maps[{id}] || load_data('Data/Map{id:03}.rvdata2'); t = m.data")
}

/// The region of each of `cells` of map `id`. Cells off the map are left out.
fn read_cells(id: i32, cells: &BTreeSet<Cell>) -> Result<HashMap<Cell, i32>, String> {
    if cells.is_empty() {
        return Ok(HashMap::new());
    }
    let list: Vec<&Cell> = cells.iter().collect();
    let code = format!("begin; {}; {list:?}.map {{ |x, y| (v = t[x, y, 3]) ? v >> 8 : -1 }}.join(','); rescue Exception => e; '!' + e.message.to_s; end", map_code(id));
    let regions: Vec<i32> = run_ruby(&code)?.split(',').map(|r| r.parse().map_err(|_| format!("the regions of the map are {r:?}"))).collect::<Result<_, _>>()?;
    Ok(cells.iter().copied().zip(regions).filter(|&(_, r)| r >= 0).collect())
}

/// Brings the regions of map `id` up to date with the cells `blocked`, see
/// regions.rs. The shadow in the low byte stays. The Table changes in place,
/// as the editor paints on it. The cells `open` never get the blocking region.
/// True when `marks` changed.
fn mark_regions(id: i32, blocked: &[Cell], marks: &mut Marks, open: &BTreeSet<Cell>) -> Result<bool, String> {
    let blocked: BTreeSet<Cell> = blocked.iter().copied().collect();
    let found = read_cells(id, &blocked.iter().copied().chain(marks.keys().copied()).collect())?;
    let before = with(|m| m.maps.get(&id).map(|s| s.saved_marks.clone())).unwrap_or_default();
    // A map that is not in memory comes from its file, which does not say that
    // a cell is open.
    let region = |cell: Cell| found.get(&cell).map(|&r| if r == 0 && open.contains(&cell) { regions::OPEN } else { r });
    let changes = regions::update(marks, &blocked, region);
    if !changes.is_empty() {
        let list: Vec<[i32; 3]> = changes.iter().map(|&([x, y], region)| [x as i32, y as i32, region]).collect();
        let code = format!(
            "begin; {}; {list:?}.each {{ |x, y, r| t[x, y, 3] = r << 8 | t[x, y, 3] & 0xff }}; save_data(m, 'Data/Map{id:03}.rvdata2'); 'ok'; rescue Exception => e; '!' + e.message.to_s; end",
            map_code(id)
        );
        without_open(id, || run_ruby(&code))?;
        let set = changes.iter().filter(|c| c.1 == BLOCK_REGION).count();
        crate::log!("map {id}: {set} cells got region {BLOCK_REGION}, {} got theirs back", changes.len() - set);
        overlay::redraw();
    }
    Ok(*marks != before)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_tells_what_the_selection_can_do() {
        let mut m = mapper(&[(0, 0, 0), (64, 0, 1), (128, 0, 1)]);
        let selected = |m: &mut Mapper, sprites: &[usize]| {
            m.selected = sprites.to_vec();
            let s = m.status();
            (s.groups, s.whole_group, s.can_group())
        };
        assert_eq!(selected(&mut m, &[]), (0, false, false));
        assert_eq!(selected(&mut m, &[0]), (0, false, false));
        assert_eq!(selected(&mut m, &[1, 2]), (1, true, false));
        assert_eq!(selected(&mut m, &[0, 1, 2]), (1, false, true));
        m.group(true);
        assert!(m.status().whole_group);
    }

    #[test]
    fn a_group_frame_goes_around_all_its_sprites() {
        let m = mapper(&[(0, 0, 1), (64, 96, 1), (200, 0, 0)]);
        assert_eq!(m.group_frames(&[0, 1, 2]), [(-4, -4, 104, 136)]);
        assert!(m.group_frames(&[2]).is_empty());
    }

    #[test]
    fn the_tag_goes_in_and_out_of_the_note() {
        assert!(uses_mapper("a\r\n<Integrated Parallax>\r\nb"));
        assert!(!uses_mapper("<fog effect>"));
        assert!(note_code(13, true).contains(r#"m.note = "<integrated parallax>\r\n" + m.note.to_s"#));
        assert!(note_code(13, false).contains(r"gsub(/<integrated parallax>(\r?\n)?/i, '')"));
    }

    #[test]
    fn the_brush_has_its_anchor_at_the_mouse() {
        let middle = |point, size, snap| place_at(point, size, 4, snap);
        assert_eq!((middle((40, 70), (1, 1), false), middle((40, 70), (3, 4), false)), ((24, 54), (-8, 6)));
        // On the grid, one tile goes in the square under the mouse.
        assert_eq!([(32, 64), (63, 95), (-1, 0)].map(|p| middle(p, (1, 1), true)), [(32, 64), (32, 64), (-32, 0)]);
        // Two go on the line nearest to it, and three around its square.
        assert_eq!([79, 80, 111, 112].map(|x| middle((x, 0), (2, 1), true).0), [32, 64, 64, 96]);
        assert_eq!([64, 95].map(|x| middle((x, 0), (3, 1), true).0), [32, 32]);
        // The nine points of two by three tiles.
        let points: Vec<_> = (0..9).map(|anchor| place_at((100, 200), (2, 3), anchor, false)).collect();
        assert_eq!(points, [(100, 200), (68, 200), (36, 200), (100, 152), (68, 152), (36, 152), (100, 104), (68, 104), (36, 104)]);
        // A corner goes to the nearest corner of the grid.
        assert_eq!((place_at((47, 80), (2, 3), 0, true), place_at((100, 200), (2, 3), 8, true)), ((32, 96), (32, 96)));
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

    use crate::tileset::Tileset;

    const CTRL: Keys = Keys { ctrl: true, shift: false, alt: false };
    const CTRL_SHIFT: Keys = Keys { ctrl: true, shift: true, alt: false };
    const ALT: Keys = Keys { ctrl: false, shift: false, alt: true };

    /// A mapper on map 1 with a sprite of one opaque tile at each (x, y) of
    /// `at`, in the group given with it.
    fn mapper(at: &[(i32, i32, u32)]) -> Mapper {
        let sprites = at.iter().map(|&(x, y, group)| Sprite { x, y, width: 1, height: 1, group, tileset: 0, tiles: vec![[0, 0, 1]] }).collect();
        let mut m = Mapper { map_id: 1, tilesets: Tilesets::with_map(Tileset::opaque(vec![0; 2048])), shown: [true, true], ..Default::default() };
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
    fn the_view_scrolls_only_as_far_as_an_image_needs() {
        // One that fits: seen already, past the end, and before the start.
        assert_eq!((scroll_target(100, 500, 150, 200, Some(0)), scroll_target(100, 500, 900, 200, Some(2)), scroll_target(800, 500, 150, 200, None)), (100, 600, 150));
        // One that does not.
        assert_eq!([Some(0), Some(1), Some(2), None].map(|part| scroll_target(0, 500, 200, 900, part)), [200, 400, 600, 200]);
        assert_eq!(scroll_target(300, 500, 200, 900, None), 300);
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
