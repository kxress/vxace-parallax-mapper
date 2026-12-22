// The editor's own buttons, menu bar and status bar, as the mapper uses them.
// Undo is enabled when the mapper's history has something. In the parallax
// mode Delete works on objects, so here it is enabled for those, and neither
// Map mode nor a drawing tool looks on. The editor's buttons and its Help menu
// move to the right, so that the mapper's fit among them.

use crate::mapper;
use crate::patch;
use crate::sys::*;
use core::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};

const MAP_MODE: u32 = 6012;
pub const REGION_MODE: u32 = 6014;
/// The first of the editor's five drawing tools, which share a handler.
const PENCIL: u32 = 6021;
const DRAWING_TOOLS: u32 = 5;
pub const UNDO: u32 = 57643;
/// The last of the editor's zooms.
pub const ZOOM_1_8: u32 = 6034;
const DELETE: u32 = 57632;
/// The toolbar's control ID, AFX_IDW_TOOLBAR.
const TOOLBAR_ID: i32 = 59392;
/// The menu bar's control ID, AFX_IDW_MENUBAR, and how far its object is
/// before the toolbar's in the main window's.
const MENU_BAR_ID: i32 = 59398;
const MENU_BAR_BEFORE: usize = 0xd60;
/// The windows of the editor's open menus, and what they have inside.
const MENU_CLASS: &str = "Afx:";
const MENU_CHILD_CLASS: &str = "BCGPToolBar:";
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
static UPDATE_MAP_MODE: AtomicUsize = AtomicUsize::new(0);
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
    if let Some(slot) = main(MAP_MODE) {
        UPDATE_MAP_MODE.store(patch::replace_pointer(slot, update_map_mode as UpdateFn as usize), Relaxed);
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
    update_off(&UPDATE_DRAWING, this, ui);
}

unsafe extern "thiscall" fn update_map_mode(this: *mut c_void, ui: *mut CmdUi) {
    update_off(&UPDATE_MAP_MODE, this, ui);
}

/// What does not look on in the parallax mode, but can be clicked to leave it.
unsafe fn update_off(handler: &AtomicUsize, this: *mut c_void, ui: *mut CmdUi) {
    if !mapper::mode() {
        return original(handler, this, ui);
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

/// The main toolbar, once the editor has updated its Undo button. It has no
/// window any more while the editor closes.
pub unsafe fn toolbar() -> Option<HWND> {
    let toolbar = TOOLBAR.load(Relaxed) as *const u8;
    (!toolbar.is_null()).then(|| window_of(toolbar)).filter(|window| !window.is_null())
}

/// The menu bar's object. It is a toolbar too.
unsafe fn menu_bar_object() -> Option<*const u8> {
    toolbar()?;
    let bar = (TOOLBAR.load(Relaxed) - MENU_BAR_BEFORE) as *const u8;
    (GetDlgCtrlID(window_of(bar)) == MENU_BAR_ID).then_some(bar)
}

pub unsafe fn menu_bar() -> Option<HWND> {
    menu_bar_object().map(|bar| window_of(bar))
}

/// The menu that is open now, of the editor's own. The main window is of the
/// same kind and has a toolbar inside too, but only it has a caption.
pub unsafe fn open_menu() -> Option<HWND> {
    let has_caption = |hwnd: HWND| GetWindowLongW(hwnd, GWL_STYLE) as u32 & WS_CAPTION == WS_CAPTION;
    let is_menu = |hwnd: &HWND| IsWindowVisible(*hwnd) != 0 && !has_caption(*hwnd) && class_name(*hwnd).starts_with(MENU_CLASS) && class_name(GetWindow(*hwnd, GW_CHILD)).starts_with(MENU_CHILD_CLASS);
    thread_windows().into_iter().find(is_menu)
}

unsafe fn thread_windows() -> Vec<HWND> {
    unsafe extern "system" fn add(hwnd: HWND, list: isize) -> BOOL {
        (*(list as *mut Vec<HWND>)).push(hwnd);
        1
    }
    let mut windows: Vec<HWND> = Vec::new();
    EnumThreadWindows(GetCurrentThreadId(), add, &mut windows as *mut Vec<HWND> as isize);
    windows
}

/// Where `window` starts in the client area of `parent`.
pub unsafe fn left_of(window: HWND, parent: HWND) -> i32 {
    let mut origin = POINT::default();
    ClientToScreen(parent, &mut origin);
    let mut rect = RECT::default();
    GetWindowRect(window, &mut rect);
    rect.left - origin.x
}

/// The buttons of the toolbar `bar`, in order.
unsafe fn buttons(bar: *const u8) -> Vec<*mut u8> {
    let mut buttons: Vec<*mut u8> = Vec::new();
    let mut node = *(bar.add(FIRST_BUTTON) as *const *const usize);
    while !node.is_null() && buttons.len() < 100 {
        buttons.push(*node.add(2) as *mut u8);
        node = *node as *const usize;
    }
    buttons
}

unsafe fn rect(button: *mut u8) -> *mut RECT {
    button.add(BUTTON_RECT) as *mut RECT
}

/// Moves the buttons after the one at `place` `width` pixels to the right,
/// unless they are there. The editor puts them back when it lays the bar out.
/// Returns where the free space is.
unsafe fn open_gap(bar: *const u8, buttons: &[*mut u8], place: usize, width: i32) -> Option<i32> {
    let (left, after) = ((*rect(*buttons.get(place)?)).right, &buttons[place + 1..]);
    if (*rect(*after.first()?)).left == left {
        // Buttons that do not fit in the bar have an empty one.
        for r in after.iter().map(|&b| rect(b)).filter(|&r| (*r).right > (*r).left) {
            ((*r).left, (*r).right) = ((*r).left + width, (*r).right + width);
        }
        InvalidateRect(window_of(bar), core::ptr::null(), 1);
    }
    Some(left)
}

/// Makes free space on the main toolbar after each button in `gaps`, as wide
/// as it says. Returns where each is, and where the drawing tools start.
pub unsafe fn make_room<const N: usize>(gaps: [(u32, i32); N]) -> Option<([i32; N], i32)> {
    let hwnd = toolbar()?;
    let toolbar = TOOLBAR.load(Relaxed) as *const u8;
    let buttons = buttons(toolbar);
    let place = |id: u32| buttons.iter().position(|b| *(b.add(BUTTON_ID) as *const u32) == id);
    let mut lefts = [0; N];
    for ((id, width), free) in gaps.into_iter().zip(&mut lefts) {
        *free = open_gap(toolbar, &buttons, place(id)?, width)?;
    }
    place_native_tips(hwnd, &buttons);
    Some((lefts, (*rect(buttons[place(PENCIL)?])).left))
}

/// Makes free space in the menu bar before Help, its last item. Returns where
/// it is, and the items before and after it.
pub unsafe fn make_room_in_menu_bar(width: i32) -> Option<(i32, Vec<RECT>, Vec<RECT>)> {
    let bar = menu_bar_object()?;
    let buttons = buttons(bar);
    let last = buttons.len().checked_sub(1)?;
    let left = open_gap(bar, &buttons, last.checked_sub(1)?, width)?;
    let rects: Vec<RECT> = buttons.iter().map(|&b| *rect(b)).collect();
    Some((left, rects[..last].to_vec(), rects[last..].to_vec()))
}

/// Puts each of the toolbar's own tooltips over its button. The number of a
/// tooltip is its button's place, from 1. The editor adds some of them again
/// when it lays the toolbar out, and those would stay where the button was.
unsafe fn place_native_tips(toolbar: HWND, buttons: &[*mut u8]) {
    for tips in thread_windows().into_iter().filter(|&w| class_name(w) == TIPS_CLASS) {
        let mut tools: Vec<(usize, RECT)> = Vec::new();
        for i in 0..SendMessageW(tips, TTM_GETTOOLCOUNT, 0, 0).clamp(0, 200) as usize {
            let mut text = [0u16; 512];
            let mut info = tool(toolbar, 0, RECT::default());
            info.text = text.as_mut_ptr();
            if SendMessageW(tips, TTM_ENUMTOOLSW, i, &mut info as *mut TOOLINFOW as isize) != 0 && info.hwnd == toolbar {
                tools.push((info.id, info.rect));
            }
        }
        for (place, &button) in buttons.iter().enumerate() {
            let info = tool(toolbar, place + 1, *rect(button));
            let own: Vec<RECT> = tools.iter().filter(|t| t.0 == info.id).map(|t| t.1).collect();
            for _ in 1..own.len() {
                SendMessageW(tips, TTM_DELTOOLW, 0, &info as *const TOOLINFOW as isize);
            }
            if own.len() > 1 || own.first().is_some_and(|&r| r != info.rect) {
                SendMessageW(tips, TTM_NEWTOOLRECTW, 0, &info as *const TOOLINFOW as isize);
            }
        }
    }
}

/// How the tooltips' messages name the tooltip `id` of `window`.
unsafe fn tool(window: HWND, id: usize, rect: RECT) -> TOOLINFOW {
    let mut info: TOOLINFOW = core::mem::zeroed();
    (info.size, info.hwnd, info.id, info.rect) = (core::mem::size_of::<TOOLINFOW>() as u32, window, id, rect);
    info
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
