//! What only programs built long ago still ask for: glibc keeps these for them, and new ones cannot
//! use them. Sun's RPC and NIS are not here.

use crate::fl;
use core::ffi::c_void;
use core::ptr;

type c_char = u8;
type c_int = i32;
type P = *mut c_void;

const ENOSYS: c_int = 38;

fn refused() -> c_int {
    fl::errno::set(ENOSYS);
    -1
}
macro_rules! refuse {
    ($($name:ident($($t:ty),*);)*) => { $(
        /// The kernel has not had this for a long time.
        #[no_mangle]
        pub extern "C" fn $name($(_: $t),*) -> c_int {
            refused()
        }
    )* };
}
refuse! {
    __sysctl(P);
    sysctl(P, c_int, P, P, P, usize);
    bdflush(c_int, i64);
    create_module(P, usize);
    fattach(c_int, P);
    fdetach(P);
    get_kernel_syms(P);
    getmsg(c_int, P, P, P);
    getpmsg(c_int, P, P, P, P);
    putmsg(c_int, P, P, c_int);
    putpmsg(c_int, P, P, c_int, c_int);
    query_module(P, c_int, P, usize, P);
    nfsservctl(c_int, P, P);
    uselib(P);
    sstk(c_int);
    vtimes(P, P);
}
/// Is this a stream (System V's kind)? It never is.
#[no_mangle]
pub unsafe extern "C" fn isastream(fd: c_int) -> c_int {
    if fl::sys::ret_i(fl::sys::sc2(72, fd as usize, 1)) < 0 { -1 } else { 0 }
}
#[no_mangle]
pub unsafe extern "C" fn ustat(dev: u64, u: P) -> c_int {
    fl::sys::ret_i(fl::sys::sc2(136, dev as usize, u as usize))
}
/// For the threads before NPTL, which were processes
#[no_mangle]
pub extern "C" fn pthread_kill_other_threads_np() {}

// --- tables that macros read --------------------------------------------------------------------------------

#[no_mangle]
pub static mut __ctype_b: *const u16 = ptr::null();
#[no_mangle]
pub static mut __ctype_tolower: *const i32 = ptr::null();
#[no_mangle]
pub static mut __ctype_toupper: *const i32 = ptr::null();
#[no_mangle]
pub static mut __ctype32_tolower: *const i32 = ptr::null();
#[no_mangle]
pub static mut __ctype32_toupper: *const i32 = ptr::null();
#[no_mangle]
pub static mut __ctype32_b: *const u32 = ptr::null();
static mut WIDE: [u32; 256] = [0; 256];
/// 0 POSIX: how math functions report errors
#[no_mangle]
pub static mut _LIB_VERSION: c_int = 2;
/// Programs could put their own malloc here, until 2.34 stopped looking.
#[no_mangle]
pub static mut __malloc_hook: P = ptr::null_mut();
#[no_mangle]
pub static mut __free_hook: P = ptr::null_mut();
#[no_mangle]
pub static mut __realloc_hook: P = ptr::null_mut();
#[no_mangle]
pub static mut __memalign_hook: P = ptr::null_mut();
#[no_mangle]
pub static mut __after_morecore_hook: P = ptr::null_mut();
#[no_mangle]
pub static mut __malloc_initialize_hook: P = ptr::null_mut();
#[no_mangle]
pub static mut __morecore: P = ptr::null_mut();
#[no_mangle]
pub unsafe extern "C" fn __default_morecore(n: isize) -> P {
    let p = super::more::sbrk(n);
    if p as usize == usize::MAX { ptr::null_mut() } else { p }
}
/// Where mtrace should stop
#[no_mangle]
pub static mut mallwatch: P = ptr::null_mut();
#[no_mangle]
pub extern "C" fn tr_break() {}
/// The obstack that obstack.h's functions share
#[no_mangle]
pub static mut _obstack: P = ptr::null_mut();

pub unsafe fn init() {
    let (b, lo, up) = super::string::ctype_tables();
    (__ctype_b, __ctype_tolower, __ctype_toupper, __ctype32_tolower, __ctype32_toupper) = (b, lo, up, lo, up);
    for i in 0..256 {
        // The same twelve kinds, but the bytes in the order of a longer number
        let v = *b.add(i);
        WIDE[i] = (0..12).filter(|k| v.swap_bytes() >> k & 1 == 1).map(|k| (1u32 << k).swap_bytes()).sum();
    }
    __ctype32_b = ptr::addr_of!(WIDE).cast();
}

// --- pieces of old inline functions --------------------------------------------------------------------------------

unsafe fn span(s: *const c_char, in_set: impl Fn(u8) -> bool) -> usize {
    (0..).find(|i| !in_set(*s.add(*i))).unwrap_or(0)
}
macro_rules! spans {
    ($($spn:ident $cspn:ident $pbrk:ident $sep:ident($($c:ident),*);)*) => { $(
        #[no_mangle]
        pub unsafe extern "C" fn $spn(s: *const c_char, $($c: c_int),*) -> usize {
            span(s, |x| x != 0 && ($(x == $c as u8)||*))
        }
        #[no_mangle]
        pub unsafe extern "C" fn $cspn(s: *const c_char, $($c: c_int),*) -> usize {
            span(s, |x| x != 0 && $(x != $c as u8)&&*)
        }
        #[no_mangle]
        pub unsafe extern "C" fn $pbrk(s: *const c_char, $($c: c_int),*) -> *mut c_char {
            let p = s.add($cspn(s, $($c),*));
            if *p == 0 { ptr::null_mut() } else { p.cast_mut() }
        }
        #[no_mangle]
        pub unsafe extern "C" fn $sep(s: *mut *mut c_char, $($c: c_char),*) -> *mut c_char {
            let from = *s;
            if !from.is_null() {
                let e = $pbrk(from, $($c.into()),*);
                if !e.is_null() {
                    *e = 0;
                }
                *s = if e.is_null() { e } else { e.add(1) };
            }
            from
        }
    )* };
}
spans! {
    __strspn_c1 __strcspn_c1 __strpbrk_c1 __strsep_1c(a);
    __strspn_c2 __strcspn_c2 __strpbrk_c2 __strsep_2c(a, b);
    __strspn_c3 __strcspn_c3 __strpbrk_c3 __strsep_3c(a, b, c);
}
#[no_mangle]
pub unsafe extern "C" fn __strtok_r_1c(s: *mut c_char, sep: c_char, next: *mut *mut c_char) -> *mut c_char {
    let mut p = if s.is_null() { *next } else { s };
    while *p == sep && sep != 0 {
        p = p.add(1);
    }
    if *p == 0 {
        *next = p;
        return ptr::null_mut();
    }
    let e = p.add(span(p, |x| x != 0 && x != sep));
    *next = if *e == 0 { e } else { e.add(1) };
    *e = 0;
    p
}

core::arch::global_asm!(
    // __gamma_r_finite(x, sign): the gamma function; what is returned has the sign already.
    ".macro GAMMA name, to",
    ".globl \\name",
    ".type \\name,@function",
    "\\name:",
    "mov dword ptr [rdi], 1",
    "jmp \\to",
    ".endm",
    "GAMMA __gamma_r_finite, tgamma",
    "GAMMA __gammaf_r_finite, tgammaf",
    "GAMMA __gammal_r_finite, tgammal",
    "GAMMA __gammaf128_r_finite, tgammaf128",
);

// --- signals the BSD way ----------------------------------------------------------------------------------------------

/// struct sigvec: handler, mask, flags
#[repr(C)]
pub struct SigVec {
    handler: usize,
    mask: c_int,
    flags: c_int,
}
/// Signals 1 to 32 only. Flags: 1 use the other stack, 2 interrupt system calls, 4 only once
#[no_mangle]
pub unsafe extern "C" fn sigvec(sig: c_int, new: *const SigVec, old: *mut SigVec) -> c_int {
    extern "C" {
        fn sigaction(sig: c_int, new: *const c_void, old: *mut c_void) -> c_int;
    }
    const ONSTACK: u64 = 0x0800_0000;
    const RESTART: u64 = 0x1000_0000;
    const ONCE: u64 = 0x8000_0000;
    let mut a = [0u64; 19];
    if let Some(n) = new.as_ref() {
        a[0] = n.handler as u64;
        a[1] = u64::from(n.mask as u32);
        a[17] = if n.flags & 1 != 0 { ONSTACK } else { 0 } | if n.flags & 2 == 0 { RESTART } else { 0 } | if n.flags & 4 != 0 { ONCE } else { 0 };
    }
    let mut o = [0u64; 19];
    if sigaction(sig, if new.is_null() { ptr::null() } else { a.as_ptr().cast() }, o.as_mut_ptr().cast()) < 0 {
        return -1;
    }
    if let Some(p) = old.as_mut() {
        let f = o[17] & 0xffff_ffff;
        *p = SigVec { handler: o[0] as usize, mask: o[1] as c_int, flags: c_int::from(f & ONSTACK != 0) | c_int::from(f & RESTART == 0) << 1 | c_int::from(f & ONCE != 0) << 2 };
    }
    0
}
