//! The scanf family for byte streams and strings; `scan` has the engine.

use super::printf::{RawVa, Va};
use super::scan::{scan, Era, Input};
use super::stdio::{self, FILE};
use crate::fl;
use alloc::vec::Vec;
use core::ffi::VaList;

type c_char = u8;
type c_int = i32;

struct StrIn {
    p: *const u8,
}
impl Input for StrIn {
    const WIDE: bool = false;
    fn get(&mut self) -> Option<u32> {
        // SAFETY: a NUL-terminated string; p never moves past the NUL.
        unsafe {
            let c = *self.p;
            self.p = self.p.add(usize::from(c != 0));
            (c != 0).then_some(u32::from(c))
        }
    }
    fn unget(&mut self, _: u32) {
        // SAFETY: only after a successful get.
        unsafe { self.p = self.p.sub(1) }
    }
}
struct FileIn(*mut FILE);
impl Input for FileIn {
    const WIDE: bool = false;
    fn get(&mut self) -> Option<u32> {
        // SAFETY: the stream is locked by the caller.
        u32::try_from(unsafe { stdio::getc_unl(self.0) }).ok()
    }
    fn unget(&mut self, c: u32) {
        // SAFETY: as above (ungetc takes the lock recursively).
        unsafe { stdio::ungetc(c as c_int, self.0) };
    }
}
unsafe fn units(fmt: *const c_char) -> Vec<u32> {
    fl::mem::cstr(fmt).iter().map(|b| u32::from(*b)).collect()
}

pub unsafe fn vsscanf_va(s: *const c_char, fmt: *const c_char, va: &mut Va, era: Era) -> c_int {
    scan(&mut StrIn { p: s }, &units(fmt), va, era)
}

pub unsafe fn vfscanf_va(f: *mut FILE, fmt: *const c_char, va: &mut Va, era: Era) -> c_int {
    let _l = stdio::locked(f);
    scan(&mut FileIn(f), &units(fmt), va, era)
}

macro_rules! va_of {
    ($args:ident) => {
        Va(&mut $args as *mut _ as *mut RawVa)
    };
}

macro_rules! scan_family {
    ($era:expr, $sscanf:ident, $fscanf:ident, $scanf:ident, $vsscanf:ident, $vfscanf:ident, $vscanf:ident) => {
        #[no_mangle]
        pub unsafe extern "C" fn $sscanf(s: *const c_char, fmt: *const c_char, mut args: ...) -> c_int {
            vsscanf_va(s, fmt, &mut va_of!(args), $era)
        }
        #[no_mangle]
        pub unsafe extern "C" fn $fscanf(f: *mut FILE, fmt: *const c_char, mut args: ...) -> c_int {
            vfscanf_va(f, fmt, &mut va_of!(args), $era)
        }
        #[no_mangle]
        pub unsafe extern "C" fn $scanf(fmt: *const c_char, mut args: ...) -> c_int {
            vfscanf_va(stdio::stdin_file(), fmt, &mut va_of!(args), $era)
        }
        #[no_mangle]
        pub unsafe extern "C" fn $vsscanf(s: *const c_char, fmt: *const c_char, mut ap: VaList) -> c_int {
            vsscanf_va(s, fmt, &mut Va(&mut ap as *mut VaList as *mut RawVa), $era)
        }
        #[no_mangle]
        pub unsafe extern "C" fn $vfscanf(f: *mut FILE, fmt: *const c_char, mut ap: VaList) -> c_int {
            vfscanf_va(f, fmt, &mut Va(&mut ap as *mut VaList as *mut RawVa), $era)
        }
        #[no_mangle]
        pub unsafe extern "C" fn $vscanf(fmt: *const c_char, mut ap: VaList) -> c_int {
            vfscanf_va(stdio::stdin_file(), fmt, &mut Va(&mut ap as *mut VaList as *mut RawVa), $era)
        }
    };
}

scan_family!(Era::Gnu, sscanf, fscanf, scanf, vsscanf, vfscanf, vscanf);
scan_family!(Era::C99, __isoc99_sscanf, __isoc99_fscanf, __isoc99_scanf, __isoc99_vsscanf, __isoc99_vfscanf, __isoc99_vscanf);
scan_family!(Era::C23, __isoc23_sscanf, __isoc23_fscanf, __isoc23_scanf, __isoc23_vsscanf, __isoc23_vfscanf, __isoc23_vscanf);
