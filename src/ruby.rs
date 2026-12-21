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

struct Api {
    eval: EvalFn,
    get_int: GetIntFn,
    get_string: GetStringFn,
}

static API: OnceLock<Option<Api>> = OnceLock::new();

pub fn init(orig: HMODULE) {
    API.get_or_init(|| unsafe {
        let eval = GetProcAddress(orig, c"RGSSEval".as_ptr() as *const u8);
        let get_int = GetProcAddress(orig, c"RGSSGetInt".as_ptr() as *const u8);
        let get_string = GetProcAddress(orig, c"RGSSGetStringUTF8".as_ptr() as *const u8);
        if eval.is_null() || get_int.is_null() || get_string.is_null() {
            return None;
        }
        Some(Api {
            eval: core::mem::transmute::<*const core::ffi::c_void, EvalFn>(eval),
            get_int: core::mem::transmute::<*const core::ffi::c_void, GetIntFn>(get_int),
            get_string: core::mem::transmute::<*const core::ffi::c_void, GetStringFn>(get_string),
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
