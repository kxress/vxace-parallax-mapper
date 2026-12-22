// What the editor would keep for its own Undo goes to the mapper's history
// (history.rs) instead, so that there is one for everything. The map view's
// C++ object has a small undo list, and these are the four functions that add
// to it: before the tiles, an event or a start position change, or just after.
// They stay in use for the map views of dialogs.
//
// The list of the main map view stays empty, so its Undo has nothing to take
// back and only shows the map's events and tiles again. `refresh` uses that.

use crate::history::Change;
use crate::mapper;
use crate::overlay::Build;
use crate::patch;
use crate::ruby;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

/// The map view's undo list.
const UNDO_LIST: usize = 0xb030;
/// In the document, a BOOL for each map: it changed since the last save.
const CHANGED_MAPS: usize = 0xff8;

// Functions, at the Workshop build's addresses. The first bytes of each are
// checked, and those that differ from build to build come after them.
const ADD_TILES: usize = 0x5003c0;
const ADD_CHANGED_EVENT: usize = 0x500430;
const ADD_NEW_EVENT: usize = 0x500490;
const ADD_START: usize = 0x5004f0;
/// Empties the list, for the map that the view shows from now on.
const START_MAP: usize = 0x5000c0;
/// The map view's Undo.
const VIEW_UNDO: usize = 0x4e7070;
/// The end of a stroke, which sets the map's CHANGED_MAPS.
const STROKE_END: usize = 0x4f4fd1;

pub const CODE: [(usize, &[u8]); 7] = [
    (ADD_TILES, &[0x55, 0x8b, 0xec, 0x83, 0xec, 0x14, 0x89, 0x4d, 0xec, 0xc7, 0x45, 0xf4, 0, 0, 0, 0, 0x8b, 0x45, 0x0c, 0x50, 0xe8]),
    (ADD_CHANGED_EVENT, &[0x55, 0x8b, 0xec, 0x83, 0xec, 0x14, 0x89, 0x4d, 0xec, 0xc7, 0x45, 0xf4, 1, 0, 0, 0, 0x6a, 0x04, 0xe8]),
    (ADD_NEW_EVENT, &[0x55, 0x8b, 0xec, 0x83, 0xec, 0x14, 0x89, 0x4d, 0xec, 0xc7, 0x45, 0xf4, 2, 0, 0, 0, 0x6a, 0x04, 0xe8]),
    (ADD_START, &[0x55, 0x8b, 0xec, 0x83, 0xec, 0x14, 0x89, 0x4d, 0xec, 0xc7, 0x45, 0xf4, 3, 0, 0, 0, 0x6a, 0x10, 0xe8]),
    (START_MAP, &[0x55, 0x8b, 0xec, 0x51, 0x89, 0x4d, 0xfc, 0x8b, 0x45, 0xfc, 0x8b, 0x4d, 0x08, 0x89, 0x48, 0x18]),
    // push ebp; mov ebp, esp; push ecx; mov [ebp-4], ecx; mov ecx, [ebp-4];
    // add ecx, UNDO_LIST; call <undo>
    (VIEW_UNDO, &[0x55, 0x8b, 0xec, 0x51, 0x89, 0x4d, 0xfc, 0x8b, 0x4d, 0xfc, 0x81, 0xc1, 0x30, 0xb0, 0, 0, 0xe8]),
    // mov [ebp-4], edx; mov eax, [ebp-0xc]; mov ecx, [eax+0xaf6c]; mov edx,
    // [ebp-4]; mov [edx+ecx*4+CHANGED_MAPS], 1
    (STROKE_END, &[0x89, 0x55, 0xfc, 0x8b, 0x45, 0xf4, 0x8b, 0x88, 0x6c, 0xaf, 0, 0, 0x8b, 0x55, 0xfc, 0xc7, 0x84, 0x8a, 0xf8, 0x0f, 0, 0, 1, 0, 0, 0]),
];

type TilesFn = unsafe extern "thiscall" fn(*mut u8, *const u16, usize);
type IdFn = unsafe extern "thiscall" fn(*mut u8, i32);
type StartFn = unsafe extern "thiscall" fn(*mut u8, i32, i32, i32, i32);
type ViewFn = unsafe extern "thiscall" fn(*mut u8);

static ORIG_TILES: AtomicUsize = AtomicUsize::new(0);
static ORIG_CHANGED: AtomicUsize = AtomicUsize::new(0);
static ORIG_NEW: AtomicUsize = AtomicUsize::new(0);
static ORIG_START: AtomicUsize = AtomicUsize::new(0);
static ORIG_MAP: AtomicUsize = AtomicUsize::new(0);

/// Takes over the functions, in the editor build `build`, which has CODE.
pub unsafe fn install(build: &Build) {
    // The first two or three instructions of each make up `len` bytes.
    let functions = [
        (ADD_TILES, 6, on_tiles as *const () as usize, &ORIG_TILES),
        (ADD_CHANGED_EVENT, 6, on_changed_event as *const () as usize, &ORIG_CHANGED),
        (ADD_NEW_EVENT, 6, on_new_event as *const () as usize, &ORIG_NEW),
        (ADD_START, 6, on_start as *const () as usize, &ORIG_START),
        (START_MAP, 7, on_map as *const () as usize, &ORIG_MAP),
    ];
    for (address, len, target, original) in functions {
        match patch::detour(build.code(address), len, target) {
            Some(code) => original.store(code, Relaxed),
            None => crate::log!("could not take over the editor's undo at {address:x}"),
        }
    }
}

/// True for the undo list of the main map view.
fn is_main(list: *mut u8) -> bool {
    mapper::view().is_some_and(|view| view as usize + UNDO_LIST == list as usize)
}

/// Runs `f` for the main map view's list. False for another.
fn for_main(list: *mut u8, f: impl FnOnce()) -> bool {
    let main = is_main(list);
    if main {
        let _ = catch_unwind(AssertUnwindSafe(f));
    }
    main
}

/// The map's Table is, or was until a moment ago, the `bytes` at `table`.
unsafe extern "thiscall" fn on_tiles(list: *mut u8, table: *const u16, bytes: usize) {
    if !for_main(list, || mapper::on_stroke(core::slice::from_raw_parts(table, bytes / 2).to_vec())) {
        core::mem::transmute::<usize, TilesFn>(ORIG_TILES.load(Relaxed))(list, table, bytes);
    }
}

/// Event `id` was $data_um_event.
unsafe extern "thiscall" fn on_changed_event(list: *mut u8, id: i32) {
    let record = || {
        let data = ruby::get_string("Marshal.dump($data_um_event).unpack('H*')[0]").filter(|data| !data.is_empty());
        match data {
            Some(_) => mapper::on_editor_change(Change::Event { id, data }),
            // Without it, undo would take the event off the map.
            None => crate::log!("could not read event {id}, so its change has no undo"),
        }
    };
    if !for_main(list, record) {
        core::mem::transmute::<usize, IdFn>(ORIG_CHANGED.load(Relaxed))(list, id);
    }
}

unsafe extern "thiscall" fn on_new_event(list: *mut u8, id: i32) {
    if !for_main(list, || mapper::on_editor_change(Change::Event { id, data: None })) {
        core::mem::transmute::<usize, IdFn>(ORIG_NEW.load(Relaxed))(list, id);
    }
}

unsafe extern "thiscall" fn on_start(list: *mut u8, who: i32, map: i32, x: i32, y: i32) {
    if !for_main(list, || mapper::on_editor_change(Change::Start { who, place: [map, x, y] })) {
        core::mem::transmute::<usize, StartFn>(ORIG_START.load(Relaxed))(list, who, map, x, y);
    }
}

/// The view shows map `id` from now on, or shows it again after it changed.
unsafe extern "thiscall" fn on_map(list: *mut u8, id: i32) {
    for_main(list, || mapper::on_map(id));
    core::mem::transmute::<usize, IdFn>(ORIG_MAP.load(Relaxed))(list, id);
}

/// Has map view `view` show the map's tiles and events as they are now, and
/// the editor save map `id`.
pub unsafe fn refresh(build: &Build, view: *mut u8, document: *mut u8, id: i32) {
    if !document.is_null() && id > 0 {
        *(document.add(CHANGED_MAPS) as *mut i32).add(id as usize) = 1;
    }
    core::mem::transmute::<usize, ViewFn>(build.code(VIEW_UNDO))(view);
}
