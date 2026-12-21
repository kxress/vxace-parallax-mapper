// The editor copies its own RGSS301.dll, the game's runtime, into a
// project's System folder when it saves the project, through
// SHFileOperationW. Here that is this DLL, which the game cannot start with:
// the game's folder has no RGSS301_orig.dll. So the editor's
// SHFileOperationW and CopyFileW copy RGSS301_orig.dll wherever the editor
// copies this DLL.

use crate::sys::*;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

type CopyFileW = unsafe extern "system" fn(*const u16, *const u16, BOOL) -> BOOL;
type SHFileOperationW = unsafe extern "system" fn(*mut FileOperation) -> i32;

/// The start of SHFILEOPSTRUCTW.
#[repr(C)]
struct FileOperation {
    hwnd: HWND,
    func: u32,
    /// Paths, each followed by a 0, then another 0.
    from: *const u16,
    to: *const u16,
}

const FO_COPY: u32 = 2;

/// The editor's imports, before install.
static COPY_FILE: AtomicUsize = AtomicUsize::new(0);
static FILE_OPERATION: AtomicUsize = AtomicUsize::new(0);

pub fn install() {
    let hook = |dll, function, target, previous: &AtomicUsize| match unsafe { crate::patch::hook_import(dll, function, target) } {
        Some(original) => previous.store(original, Ordering::SeqCst),
        None => crate::log!("the editor does not import {function}; it may copy this DLL into projects"),
    };
    hook("kernel32.dll", "CopyFileW", copy_file as CopyFileW as usize, &COPY_FILE);
    hook("shell32.dll", "SHFileOperationW", file_operation as SHFileOperationW as usize, &FILE_OPERATION);
}

/// The path at `text`, up to its 0.
unsafe fn path(text: *const u16) -> PathBuf {
    let len = (0..).take_while(|&i| *text.add(i) != 0).count();
    PathBuf::from(String::from_utf16_lossy(core::slice::from_raw_parts(text, len)))
}

/// The file to copy in place of `path`: RGSS301_orig.dll when `path` is
/// this DLL.
fn source(path: PathBuf) -> PathBuf {
    let own = crate::own_path();
    match (std::fs::canonicalize(&path), std::fs::canonicalize(&own)) {
        (Ok(a), Ok(b)) if a == b => own.with_file_name("RGSS301_orig.dll"),
        _ => path,
    }
}

fn log_swap(from: &Path, to: &Path) {
    crate::log!("copying {} to {} in place of this DLL", from.display(), to.display());
}

unsafe extern "system" fn copy_file(from: *const u16, to: *const u16, fail_if_exists: BOOL) -> BOOL {
    let copy = core::mem::transmute::<usize, CopyFileW>(COPY_FILE.load(Ordering::SeqCst));
    if from.is_null() || to.is_null() {
        return copy(from, to, fail_if_exists);
    }
    let original = path(from);
    let swapped = source(original.clone());
    if swapped == original {
        return copy(from, to, fail_if_exists);
    }
    log_swap(&swapped, &path(to));
    copy(wide(&swapped.to_string_lossy()).as_ptr(), to, fail_if_exists)
}

unsafe extern "system" fn file_operation(op: *mut FileOperation) -> i32 {
    let call = core::mem::transmute::<usize, SHFileOperationW>(FILE_OPERATION.load(Ordering::SeqCst));
    if op.is_null() || (*op).func != FO_COPY || (*op).from.is_null() {
        return call(op);
    }
    let from = (*op).from;
    let mut paths = Vec::new();
    let mut next = from;
    while *next != 0 {
        let p = path(next);
        next = next.add(p.as_os_str().encode_wide().count() + 1);
        paths.push(p);
    }
    let swapped: Vec<PathBuf> = paths.iter().cloned().map(source).collect();
    if swapped == paths {
        return call(op);
    }
    let mut list = Vec::new();
    for (old, new) in paths.iter().zip(&swapped) {
        if old != new && !(*op).to.is_null() {
            log_swap(new, &path((*op).to));
        }
        list.extend(new.as_os_str().encode_wide().chain(Some(0)));
    }
    list.push(0);
    (*op).from = list.as_ptr();
    let result = call(op);
    (*op).from = from;
    result
}
