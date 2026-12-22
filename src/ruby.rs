// Calls into the editor's Ruby VM through the original RGSS301 exports.
// Every function here must run on the editor's UI thread, because Ruby 1.9
// is not thread safe.

use crate::sys::*;
use core::ffi::{c_char, CStr};
use std::ffi::CString;
use std::sync::OnceLock;

type EvalFn = unsafe extern "C" fn(*const c_char) -> i32;
type GetIntFn = unsafe extern "C" fn(*const c_char) -> i32;
type GetStringFn = unsafe extern "C" fn(*const c_char) -> *const c_char;
type GetTableFn = unsafe extern "C" fn(*const c_char) -> RawTable;

/// RGSS's Table: its sizes, and its numbers, which are Ruby's.
#[repr(C)]
struct RawTable {
    width: i32,
    height: i32,
    depth: i32,
    data: *mut u16,
}

struct Api {
    eval: EvalFn,
    get_int: GetIntFn,
    get_string: GetStringFn,
    get_table: GetTableFn,
}

static API: OnceLock<Option<Api>> = OnceLock::new();

pub fn init(orig: HMODULE) {
    API.get_or_init(|| unsafe {
        let eval = GetProcAddress(orig, c"RGSSEval".as_ptr() as *const u8);
        let get_int = GetProcAddress(orig, c"RGSSGetInt".as_ptr() as *const u8);
        let get_string = GetProcAddress(orig, c"RGSSGetStringUTF8".as_ptr() as *const u8);
        let get_table = GetProcAddress(orig, c"RGSSGetTable".as_ptr() as *const u8);
        if eval.is_null() || get_int.is_null() || get_string.is_null() || get_table.is_null() {
            return None;
        }
        Some(Api {
            eval: core::mem::transmute::<*const core::ffi::c_void, EvalFn>(eval),
            get_int: core::mem::transmute::<*const core::ffi::c_void, GetIntFn>(get_int),
            get_string: core::mem::transmute::<*const core::ffi::c_void, GetStringFn>(get_string),
            get_table: core::mem::transmute::<*const core::ffi::c_void, GetTableFn>(get_table),
        })
    });
}

fn api() -> Option<&'static Api> {
    API.get().and_then(|a| a.as_ref())
}

/// Evaluates `code`, a NUL-terminated string, with the original RGSSEval;
/// returns what it returns, Ruby's error state.
pub unsafe fn eval_raw(code: *const c_char) -> i32 {
    match api() {
        Some(api) => (api.eval)(code),
        None => -1,
    }
}

pub fn get_int(expr: &str) -> Option<i32> {
    let api = api()?;
    let expr = CString::new(expr).ok()?;
    Some(unsafe { (api.get_int)(expr.as_ptr()) })
}

/// Returns the value of `expr` when it is a String. The DLL returns a pointer
/// into a Ruby string the GC may free, so this copies it at once.
pub fn get_string(expr: &str) -> Option<String> {
    let api = api()?;
    let expr = CString::new(expr).ok()?;
    let ptr = unsafe { (api.get_string)(expr.as_ptr()) };
    if ptr.is_null() {
        return None;
    }
    Some(unsafe { CStr::from_ptr(ptr) }.to_string_lossy().into_owned())
}

/// Runs `f` on the tiles of map `id`, which it can change, and the map's
/// width and height in cells. None when the editor does not have the map.
pub fn with_map_table<R>(id: i32, f: impl FnOnce(&mut [u16], (usize, usize)) -> R) -> Option<R> {
    if get_int(&format!("$data_maps[{id}] ? 1 : 0"))? != 1 {
        return None;
    }
    let expr = CString::new(format!("$data_maps[{id}].data")).ok()?;
    let table = unsafe { (api()?.get_table)(expr.as_ptr()) };
    let (width, height, depth) = (table.width.max(0) as usize, table.height.max(0) as usize, table.depth.max(0) as usize);
    if table.data.is_null() || width * height * depth == 0 {
        return None;
    }
    // Ruby does not run until `f` is done, so the Table stays where it is.
    Some(f(unsafe { core::slice::from_raw_parts_mut(table.data, width * height * depth) }, (width, height)))
}
