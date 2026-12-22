// The editor's own buttons and status bar, as the mapper uses them. While one
// of the mapper's tools is on, the editor's Undo and Delete work on objects,
// so here they are enabled for those, and none of the editor's drawing tools
// looks on.

use crate::mapper;
use crate::patch;
use crate::sys::*;
use core::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};

/// The first of the editor's five drawing tools, which share a handler.
const PENCIL: u32 = 6021;
const DRAWING_TOOLS: u32 = 5;
const UNDO: u32 = 57643;
const DELETE: u32 = 57632;
/// The status bar's control ID, AFX_IDW_STATUS_BAR.
const STATUS_BAR_ID: i32 = 59393;
const STATUS_BAR_CLASS: &str = "BCGPStatusBar:";

/// MFC's CCmdUI, which a handler tells how a button looks.
#[repr(C)]
struct CmdUi {
    vtable: *const CmdUiVtable,
}

#[repr(C)]
struct CmdUiVtable {
    enable: unsafe extern "thiscall" fn(*mut CmdUi, i32),
    set_check: unsafe extern "thiscall" fn(*mut CmdUi, i32),
}

type UpdateFn = unsafe extern "thiscall" fn(*mut c_void, *mut CmdUi);

/// The editor's handlers from before.
static UPDATE_DRAWING: AtomicUsize = AtomicUsize::new(0);
static UPDATE_UNDO: AtomicUsize = AtomicUsize::new(0);
static UPDATE_DELETE: AtomicUsize = AtomicUsize::new(0);
static STATUS_BAR: AtomicUsize = AtomicUsize::new(0);
/// The status bar has a text of the mapper's.
static WROTE: AtomicBool = AtomicBool::new(false);

/// Takes over how the buttons look. An editor without these handlers keeps
/// its own.
pub unsafe fn install() {
    let table = read_only_data();
    let Some(pencil) = handlers(table, PENCIL).next() else {
        crate::log!("no handler for the drawing tools; the editor's buttons stay as they are");
        return;
    };
    for id in PENCIL..PENCIL + DRAWING_TOOLS {
        for slot in handlers(table, id) {
            UPDATE_DRAWING.store(patch::replace_pointer(slot, update_drawing as UpdateFn as usize), Relaxed);
        }
    }
    for (id, before, handler) in [(UNDO, &UPDATE_UNDO, update_undo as UpdateFn), (DELETE, &UPDATE_DELETE, update_delete as UpdateFn)] {
        // MFC's text windows have one too. The main window's is in the same
        // table as the pencil's.
        if let Some(slot) = handlers(table, id).find(|slot| slot.abs_diff(pencil) < 0x1000) {
            before.store(patch::replace_pointer(slot, handler as usize), Relaxed);
        }
    }
}

/// The exe's section .rdata, as numbers.
unsafe fn read_only_data() -> &'static [u32] {
    let base = GetModuleHandleW(core::ptr::null()) as usize;
    let u32_at = |address: usize| core::ptr::read_unaligned(address as *const u32) as usize;
    let header = base + u32_at(base + 0x3c);
    let sections = header + 24 + (u32_at(header + 20) & 0xffff);
    for section in (sections..).step_by(40).take(u32_at(header + 4) >> 16) {
        if core::slice::from_raw_parts(section as *const u8, 7) == b".rdata\0" {
            return core::slice::from_raw_parts((base + u32_at(section + 12)) as *const u32, u32_at(section + 8) / 4);
        }
    }
    &[]
}

/// Where `table` has the functions that say how the command `id` looks. An
/// entry of an MFC message map is WM_COMMAND, CN_UPDATE_COMMAND_UI, the first
/// and the last command, the kind of function and the function.
fn handlers(table: &[u32], id: u32) -> impl Iterator<Item = usize> + '_ {
    let entry = [WM_COMMAND, u32::MAX, id, id];
    table.windows(6).filter(move |w| w[..4] == entry).map(|w| &w[5] as *const u32 as usize)
}

unsafe fn original(handler: &AtomicUsize, this: *mut c_void, ui: *mut CmdUi) {
    core::mem::transmute::<usize, UpdateFn>(handler.load(Relaxed))(this, ui);
}

unsafe extern "thiscall" fn update_drawing(this: *mut c_void, ui: *mut CmdUi) {
    if !mapper::mode() {
        return original(&UPDATE_DRAWING, this, ui);
    }
    ((*(*ui).vtable).enable)(ui, 1);
    ((*(*ui).vtable).set_check)(ui, 0);
}

unsafe extern "thiscall" fn update_undo(this: *mut c_void, ui: *mut CmdUi) {
    if !mapper::mode() {
        return original(&UPDATE_UNDO, this, ui);
    }
    ((*(*ui).vtable).enable)(ui, mapper::can_undo() as i32);
}

unsafe extern "thiscall" fn update_delete(this: *mut c_void, ui: *mut CmdUi) {
    if !mapper::mode() {
        return original(&UPDATE_DELETE, this, ui);
    }
    ((*(*ui).vtable).enable)(ui, mapper::can_delete() as i32);
}

/// The child window of `frame` with the control ID `id` and a class whose
/// name starts with `class`.
pub unsafe fn child(frame: HWND, id: i32, class: &str) -> Option<HWND> {
    let mut child = GetWindow(frame, GW_CHILD);
    while !child.is_null() {
        if GetDlgCtrlID(child) == id && class_name(child).starts_with(class) {
            return Some(child);
        }
        child = GetWindow(child, GW_HWNDNEXT);
    }
    None
}

/// Writes `text` at the left of the main window's status bar, where the
/// editor has nothing.
pub unsafe fn write_status(frame: HWND, text: &str) {
    let mut bar = STATUS_BAR.load(Relaxed) as HWND;
    if bar.is_null() || IsWindow(bar) == 0 {
        let Some(found) = child(frame, STATUS_BAR_ID, STATUS_BAR_CLASS) else { return };
        bar = found;
        STATUS_BAR.store(bar as usize, Relaxed);
    }
    if text.is_empty() && !WROTE.load(Relaxed) {
        return;
    }
    // The editor clears it when a menu closes, so what it says now counts.
    let mut now = [0u16; 512];
    SendMessageW(bar, WM_GETTEXT, now.len(), now.as_mut_ptr() as isize);
    if from_wide(&now) != text {
        SendMessageW(bar, WM_SETTEXT, 0, wide(text).as_ptr() as isize);
    }
    WROTE.store(!text.is_empty(), Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_functions_of_a_command() {
        let entry = |code: u32, id: u32, function: u32| [WM_COMMAND, code, id, id, 0x41, function];
        let table = [[7; 6], entry(0, UNDO, 1), entry(u32::MAX, UNDO, 2), entry(u32::MAX, DELETE, 3), entry(u32::MAX, UNDO, 4)].concat();
        let found = |id| handlers(&table, id).map(|slot| unsafe { *(slot as *const u32) }).collect::<Vec<_>>();
        assert_eq!((found(UNDO), found(DELETE), found(PENCIL)), (vec![2, 4], vec![3], vec![]));
    }
}
