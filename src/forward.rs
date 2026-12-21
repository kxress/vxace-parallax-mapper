// Jump stubs for every RGSS export this DLL does not wrap. Each stub jumps
// to the same function in RGSS301_orig.dll, so the caller's arguments and
// return address reach the original untouched. The first call loads the
// original and fills every slot; that happens on the editor's thread, outside
// the loader lock that DllMain holds.

use crate::sys::*;

macro_rules! forward {
    ($($name:ident),* $(,)?) => {
        $(
            mod $name {
                pub static mut SLOT: usize = 0;
            }

            #[unsafe(naked)]
            #[no_mangle]
            pub unsafe extern "C" fn $name() {
                core::arch::naked_asm!(
                    "mov eax, dword ptr [{slot}]",
                    "test eax, eax",
                    "jnz 2f",
                    "call {resolve}",
                    "mov eax, dword ptr [{slot}]",
                    "2:",
                    "jmp eax",
                    slot = sym $name::SLOT,
                    resolve = sym resolve_all,
                );
            }
        )*

        /// Loads the original DLL and fills every slot. Idempotent.
        pub extern "C" fn resolve_all() {
            let orig = crate::orig_module();
            unsafe {
                $(
                    let name = concat!(stringify!($name), "\0");
                    *core::ptr::addr_of_mut!($name::SLOT) = GetProcAddress(orig, name.as_ptr()) as usize;
                )*
            }
        }
    };
}

forward!(
    RGSSAddRTPPath, RGSSAudioFinalize, RGSSAudioInitialize, RGSSClearRTPPath,
    RGSSErrorMessage, RGSSErrorType, RGSSFinalize, RGSSGC,
    RGSSGameMain, RGSSGetBool, RGSSGetDouble, RGSSGetInt, RGSSGetPathWithRTP,
    RGSSGetRTPPath, RGSSGetStringACP, RGSSGetStringUTF16, RGSSGetStringUTF8,
    RGSSGetSymbol, RGSSGetTable, RGSSSetString, RGSSSetStringACP,
    RGSSSetStringUTF16, RGSSSetStringUTF8, RGSSSetupFonts, RGSSSetupRTP,
);
