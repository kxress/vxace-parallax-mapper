// The editor's own buttons and status bar, as the mapper uses them. Undo is
// enabled when the mapper's history has something. While one of the mapper's
// tools is on, Delete works on objects, so here it is enabled for those, and
// none of the editor's drawing tools looks on. The buttons after Undo move to
// the right, so that Redo fits beside it.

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
/// The toolbar's control ID, AFX_IDW_TOOLBAR.
const TOOLBAR_ID: i32 = 59392;
const TIPS_CLASS: &str = "tooltips_class32";
/// The status bar's control ID, AFX_IDW_STATUS_BAR.
const STATUS_BAR_ID: i32 = 59393;
const STATUS_BAR_CLASS: &str = "BCGPStatusBar:";

/// CWnd::m_hWnd.
const HWND_FIELD: usize = 0x20;
/// A toolbar's buttons, a CObList. Its nodes are next, prev and button.
const FIRST_BUTTON: usize = 0xb94;
/// A button's command, and its RECT in the toolbar.
const BUTTON_ID: usize = 0x8;
const BUTTON_RECT: usize = 0x34;

/// MFC's CCmdUI, which a handler tells how a button looks.
#[repr(C)]
struct CmdUi {
    vtable: *const CmdUiVtable,
    id: u32,
    index: u32,
    menu: *mut c_void,
    sub_menu: *mut c_void,
    /// The window the button is in, as a C++ object.
    window: *mut u8,
}

#[repr(C)]
struct CmdUiVtable {
    enable: unsafe extern "thiscall" fn(*mut CmdUi, i32),
    set_check: unsafe extern "thiscall" fn(*mut CmdUi, i32),
}

type UpdateFn = unsafe extern "thiscall" fn(*mut c_void, *mut CmdUi);

/// The editor's handlers from before.
static UPDATE_DRAWING: AtomicUsize = AtomicUsize::new(0);
/// The main toolbar's C++ object.
static TOOLBAR: AtomicUsize = AtomicUsize::new(0);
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
    // MFC's text windows have the others too. The main window's are in the
    // same table as the pencil's.
    let main = |id| handlers(table, id).find(|slot| slot.abs_diff(pencil) < 0x1000);
    if let Some(slot) = main(UNDO) {
        patch::replace_pointer(slot, update_undo as UpdateFn as usize);
    }
    if let Some(slot) = main(DELETE) {
        UPDATE_DELETE.store(patch::replace_pointer(slot, update_delete as UpdateFn as usize), Relaxed);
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

unsafe extern "thiscall" fn update_undo(_this: *mut c_void, ui: *mut CmdUi) {
    let window = (*ui).window;
    // The menu has the command too, in a window like a toolbar.
    if !window.is_null() && TOOLBAR.load(Relaxed) == 0 && GetDlgCtrlID(window_of(window)) == TOOLBAR_ID {
        TOOLBAR.store(window as usize, Relaxed);
    }
    ((*(*ui).vtable).enable)(ui, mapper::can_undo() as i32);
}

/// The window of an MFC window object.
unsafe fn window_of(object: *const u8) -> HWND {
    *(object.add(HWND_FIELD) as *const HWND)
}

/// The main toolbar, once the editor has updated its Undo button.
pub unsafe fn toolbar() -> Option<HWND> {
    let toolbar = TOOLBAR.load(Relaxed) as *const u8;
    (!toolbar.is_null()).then(|| window_of(toolbar))
}

/// Moves the main toolbar's buttons after Undo `width` pixels to the right,
/// unless they are there. The editor puts them back when it lays the toolbar
/// out. Returns where the free space is, and where the last button ends.
pub unsafe fn make_room(width: i32) -> Option<(i32, i32)> {
    let toolbar = TOOLBAR.load(Relaxed) as *const u8;
    if toolbar.is_null() {
        return None;
    }
    let mut buttons: Vec<*mut u8> = Vec::new();
    let mut node = *(toolbar.add(FIRST_BUTTON) as *const *const usize);
    while !node.is_null() && buttons.len() < 100 {
        buttons.push(*node.add(2) as *mut u8);
        node = *node as *const usize;
    }
    let rect = |button: &*mut u8| button.add(BUTTON_RECT) as *mut RECT;
    let undo = buttons.iter().position(|b| *(b.add(BUTTON_ID) as *const u32) == UNDO)?;
    let (left, after) = ((*rect(&buttons[undo])).right, &buttons[undo + 1..]);
    if (*rect(after.first()?)).left == left {
        // Buttons that do not fit in the toolbar have an empty one.
        for r in after.iter().map(rect).filter(|&r| (*r).right > (*r).left) {
            ((*r).left, (*r).right) = ((*r).left + width, (*r).right + width);
        }
        InvalidateRect(window_of(toolbar), core::ptr::null(), 1);
    }
    move_native_tips(window_of(toolbar), left, width);
    Some((left, buttons.iter().map(|b| (*rect(b)).right).max()?))
}

/// Moves the toolbar's tooltips after `left` by `width` pixels, unless they
/// are there: then none starts in the free space.
unsafe fn move_native_tips(toolbar: HWND, left: i32, width: i32) {
    unsafe extern "system" fn add(hwnd: HWND, list: isize) -> BOOL {
        if class_name(hwnd) == TIPS_CLASS {
            (*(list as *mut Vec<HWND>)).push(hwnd);
        }
        1
    }
    let mut windows: Vec<HWND> = Vec::new();
    EnumThreadWindows(GetCurrentThreadId(), add, &mut windows as *mut Vec<HWND> as isize);
    for tips in windows {
        let mut tools = Vec::new();
        for i in 0..SendMessageW(tips, TTM_GETTOOLCOUNT, 0, 0).clamp(0, 200) as usize {
            let mut text = [0u16; 512];
            let mut info: TOOLINFOW = core::mem::zeroed();
            (info.size, info.text) = (core::mem::size_of::<TOOLINFOW>() as u32, text.as_mut_ptr());
            if SendMessageW(tips, TTM_ENUMTOOLSW, i, &mut info as *mut TOOLINFOW as isize) != 0 && info.hwnd == toolbar && info.rect.left >= left {
                tools.push(info);
            }
        }
        if tools.iter().any(|t| t.rect.left < left + width) {
            for mut info in tools {
                (info.rect.left, info.rect.right) = (info.rect.left + width, info.rect.right + width);
                SendMessageW(tips, TTM_NEWTOOLRECTW, 0, &info as *const TOOLINFOW as isize);
            }
        }
    }
}

unsafe extern "thiscall" fn update_delete(this: *mut c_void, ui: *mut CmdUi) {
    if !mapper::mode() {
        return original(&UPDATE_DELETE, this, ui);
    }
    ((*(*ui).vtable).enable)(ui, mapper::can_delete() as i32);
}

/// The child window of `frame` with the control ID `id` and a class whose
/// name starts with `class`.
unsafe fn child(frame: HWND, id: i32, class: &str) -> Option<HWND> {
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
