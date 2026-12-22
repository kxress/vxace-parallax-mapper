// F2 shows or hides the layers below the player, F3 those above it, F4 all
// layers. Ctrl+Y and Ctrl+Shift+Z redo; the editor has a key for Undo and none
// for that. The hook takes these keys in the editor's main window before the
// editor sees them. Dialogs, such as the script editor, keep their own F3.
// The mapper gets the keys first, for its mode.

use crate::overlay;
use crate::sys::*;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::Ordering::Relaxed;

const KEY_Y: usize = 0x59;
const KEY_Z: usize = 0x5a;

/// Installs the keyboard hook on the calling thread, the editor's UI thread.
pub unsafe fn install() {
    let hook = SetWindowsHookExW(WH_GETMESSAGE, on_message, core::ptr::null_mut(), GetCurrentThreadId());
    crate::log!("key hook {:x}", hook as usize);
}

unsafe extern "system" fn on_message(code: i32, wparam: usize, lparam: isize) -> isize {
    if code == HC_ACTION && wparam == PM_REMOVE {
        let _ = catch_unwind(AssertUnwindSafe(|| on_key(&mut *(lparam as *mut MSG))));
    }
    CallNextHookEx(core::ptr::null_mut(), code, wparam, lparam)
}

unsafe fn on_key(msg: &mut MSG) {
    let key_message = [WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP].contains(&msg.message);
    if key_message && crate::mapper::on_key(msg) {
        msg.message = WM_NULL;
        return;
    }
    if msg.message != WM_KEYDOWN || overlay::in_dialog(msg.hwnd) {
        return;
    }
    if key_down(VK_CONTROL) && (msg.wparam == KEY_Y || msg.wparam == KEY_Z && key_down(VK_SHIFT)) {
        crate::mapper::undo(false);
        msg.message = WM_NULL;
        return;
    }
    // Bit 30 of lParam is set for auto-repeat.
    if msg.lparam & (1 << 30) != 0 {
        return;
    }
    let (flag, what) = match msg.wparam {
        VK_F2 => (&overlay::SHOW_LOWER, "layers below the player"),
        VK_F3 => (&overlay::SHOW_UPPER, "layers above the player"),
        VK_F4 => (&overlay::SHOW_ALL, "all layers"),
        _ => return,
    };
    let shown = !flag.fetch_xor(true, Relaxed);
    crate::log!("{what}: {}", if shown { "shown" } else { "hidden" });
    msg.message = WM_NULL;
    overlay::redraw();
}
