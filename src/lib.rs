// Proxy RGSS301.dll for the RPG Maker VX Ace editor. The editor loads it in
// place of the original, which is renamed to RGSS301_orig.dll. forward.rs
// passes every export through except two this file wraps: RGSSInitialize3,
// to patch the map view's drawing, add the layer keys and buttons and keep
// this DLL out of projects (see game_runtime.rs), and RGSSEval, to save the
// mapper's sprites when the editor saves.
#![allow(non_snake_case)]

mod commands;
mod fog_image;
mod fog_note;
mod forward;
mod game_runtime;
mod help;
mod hints;
mod history;
mod hotkeys;
mod icons;
mod log;
mod mapper;
mod menu;
mod menu_bar;
mod native;
mod native_undo;
mod overlay;
mod palette;
mod palette_view;
mod passage;
mod patch;
mod picture;
mod reference_panel;
mod references;
mod regions;
mod ruby;
mod shift;
mod sprites;
mod sys;
mod tileset;
mod toolbar;
mod ui;

use core::ffi::{c_char, c_void, CStr};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicUsize, Ordering};
use sys::*;

static SELF_MODULE: AtomicUsize = AtomicUsize::new(0);
static ORIG_MODULE: AtomicUsize = AtomicUsize::new(0);

type InitFn = unsafe extern "C" fn(HMODULE) -> usize;

#[no_mangle]
pub unsafe extern "system" fn DllMain(module: HMODULE, reason: u32, _reserved: *mut c_void) -> BOOL {
    if reason == DLL_PROCESS_ATTACH {
        SELF_MODULE.store(module as usize, Ordering::SeqCst);
        DisableThreadLibraryCalls(module);
    }
    1
}

/// This DLL's path.
pub fn own_path() -> std::path::PathBuf {
    let mut buf = [0u16; 1024];
    let len = unsafe { GetModuleFileNameW(SELF_MODULE.load(Ordering::SeqCst) as HMODULE, buf.as_mut_ptr(), buf.len() as u32) };
    std::path::PathBuf::from(String::from_utf16_lossy(&buf[..len as usize]))
}

fn own_dir() -> std::path::PathBuf {
    own_path().parent().map(|p| p.to_path_buf()).unwrap_or_default()
}

/// This DLL's module handle.
pub fn self_module() -> HMODULE {
    SELF_MODULE.load(Ordering::SeqCst) as HMODULE
}

/// Loads RGSS301_orig.dll from this DLL's folder on first use. Never call it
/// from DllMain.
pub fn orig_module() -> HMODULE {
    let cached = ORIG_MODULE.load(Ordering::SeqCst);
    if cached != 0 {
        return cached as HMODULE;
    }
    let dir = own_dir();
    log::open(&dir.join("vxace-parallax-mapper.log"));
    let orig = unsafe { LoadLibraryW(wide(&dir.join("RGSS301_orig.dll").to_string_lossy()).as_ptr()) };
    crate::log!("loaded RGSS301_orig.dll at {:x}", orig as usize);
    ORIG_MODULE.store(orig as usize, Ordering::SeqCst);
    orig
}

/// The editor calls this once from its UI thread, with the handle of the
/// DLL it loaded. The original uses that handle to load its error strings,
/// so it gets its own handle instead of this DLL's.
#[no_mangle]
pub unsafe extern "C" fn RGSSInitialize3(_module: HMODULE) -> usize {
    forward::resolve_all();
    let orig = orig_module();
    if orig.is_null() {
        return 0;
    }
    let init = GetProcAddress(orig, c"RGSSInitialize3".as_ptr() as *const u8);
    let result = core::mem::transmute::<*const c_void, InitFn>(init)(orig);
    ruby::init(orig);
    game_runtime::install();
    if overlay::install() {
        hotkeys::install();
        native::install();
        menu::install();
        menu_bar::install();
        toolbar::install();
        palette_view::install();
        reference_panel::install();
        help::install();
    }
    result
}

/// The editor runs all its Ruby, such as loading and saving the project,
/// through this.
#[no_mangle]
pub unsafe extern "C" fn RGSSEval(code: *const c_char) -> i32 {
    ruby::init(orig_module());
    if code.is_null() {
        return ruby::eval_raw(code);
    }
    let text = CStr::from_ptr(code).to_bytes();
    let before = catch_unwind(AssertUnwindSafe(|| mapper::before_eval(text))).unwrap_or_default();
    let result = ruby::eval_raw(code);
    let _ = catch_unwind(AssertUnwindSafe(|| mapper::after_eval(text, before)));
    result
}
