//! Wide text: wprintf and wscanf, numbers from wide strings, the wcs functions `locale` does not
//! have, char8_t to char32_t, and the checked (_FORTIFY_SOURCE) versions.

use super::locale::{self, ctype_utf8, utf8_encode, MbState};
use super::mathx::{strto_bytes, Real, X87};
use super::printf::{self, RawVa, Sink, Va, BAD};
use super::scan::{scan, Era, Input};
use super::start::__chk_fail;
use super::stdio::{self, FILE};
use crate::fl;
use alloc::vec::Vec;
use core::ffi::{c_void, VaList};
use core::ptr;

type c_char = u8;
type c_int = i32;
type wchar_t = i32;
type size_t = usize;
type P = *mut c_void;

/// Does the locale have this character?
pub fn known(c: u32) -> bool {
    // Like glibc, up to what four bytes can hold.
    c < 0x80 || ctype_utf8() && c < 0x20_0000 && !(0xd800..0xe000).contains(&c)
}
/// The length of the character at `p`; 0 if it is none.
pub unsafe fn char_len(p: *const u8) -> usize {
    let (n, low) = match *p {
        0..=0x7f => return 1,
        0xc2..=0xdf => (2, 0x80),
        0xe0 => (3, 0xa0),
        0xe1..=0xef => (3, 0x80),
        0xf0 => (4, 0x90),
        0xf1..=0xf4 => (4, 0x80),
        _ => return 0,
    };
    if !ctype_utf8() || *p.add(1) < low || (1..n).any(|i| *p.add(i) & 0xc0 != 0x80) { 0 } else { n }
}
unsafe fn units<'a>(s: *const wchar_t) -> &'a [u32] {
    core::slice::from_raw_parts(s.cast(), locale::wcslen(s))
}
/// A wide string as UTF-8, or None if the locale lacks one of its characters.
unsafe fn narrow(s: *const wchar_t) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    for c in units(s) {
        if !known(*c) {
            fl::errno::set(84);
            return None;
        }
        let mut b = [0; 4];
        let n = utf8_encode(*c, &mut b);
        out.extend_from_slice(&b[..n]);
    }
    Some(out)
}

// --- wprintf ------------------------------------------------------------------------------------

/// Takes UTF-8 and stores wide characters.
struct WideBuf {
    buf: *mut wchar_t,
    cap: usize,
    len: usize,
    part: u32,
    left: u8,
}
impl Sink for WideBuf {
    fn put(&mut self, b: &[u8]) {
        for c in b {
            let c = u32::from(*c);
            (self.part, self.left) = match c {
                0..=0x7f => (c, 0),
                0x80..=0xbf => (self.part << 6 | c & 0x3f, self.left - 1),
                0xc0..=0xdf => (c & 0x1f, 1),
                0xe0..=0xef => (c & 0xf, 2),
                _ => (c & 7, 3),
            };
            if self.left == 0 {
                if self.len < self.cap {
                    // SAFETY: inside the caller's buffer of `cap` characters.
                    unsafe { *self.buf.add(self.len) = self.part as wchar_t };
                }
                self.len += 1;
            }
        }
    }
}
unsafe fn vfwprintf_va(f: *mut FILE, fmt: *const wchar_t, va: &mut Va) -> c_int {
    if stdio::fwide(f, 1) != 1 {
        return -1;
    }
    let Some(t) = narrow(fmt) else { return -1 };
    let _l = stdio::locked(f);
    let mut s = printf::FileSink(f, false);
    let n = printf::format_in(&mut s, &t, va, true);
    if s.1 { -1 } else { printf::ret(n) }
}
unsafe fn vswprintf_va(b: *mut wchar_t, cap: size_t, fmt: *const wchar_t, va: &mut Va) -> c_int {
    if cap == 0 {
        return -1;
    }
    let Some(t) = narrow(fmt) else { return -1 };
    let mut s = WideBuf { buf: b, cap: cap - 1, len: 0, part: 0, left: 0 };
    let n = printf::format_in(&mut s, &t, va, true);
    *b.add(s.len.min(cap - 1)) = 0;
    if n < BAD - 1 && s.len >= cap {
        fl::errno::set(7);
        return -1;
    }
    printf::ret(n)
}
macro_rules! va {
    ($args:ident) => {
        &mut Va(ptr::addr_of_mut!($args).cast::<RawVa>())
    };
}
#[no_mangle]
pub unsafe extern "C" fn vfwprintf(f: *mut FILE, fmt: *const wchar_t, ap: VaList) -> c_int {
    vfwprintf_va(f, fmt, &mut Va::from(ap))
}
#[no_mangle]
pub unsafe extern "C" fn vwprintf(fmt: *const wchar_t, ap: VaList) -> c_int {
    vfwprintf_va(stdio::stdout_file(), fmt, &mut Va::from(ap))
}
#[no_mangle]
pub unsafe extern "C" fn vswprintf(b: *mut wchar_t, n: size_t, fmt: *const wchar_t, ap: VaList) -> c_int {
    vswprintf_va(b, n, fmt, &mut Va::from(ap))
}
#[no_mangle]
pub unsafe extern "C" fn fwprintf(f: *mut FILE, fmt: *const wchar_t, mut args: ...) -> c_int {
    vfwprintf_va(f, fmt, va!(args))
}
#[no_mangle]
pub unsafe extern "C" fn wprintf(fmt: *const wchar_t, mut args: ...) -> c_int {
    vfwprintf_va(stdio::stdout_file(), fmt, va!(args))
}
#[no_mangle]
pub unsafe extern "C" fn swprintf(b: *mut wchar_t, n: size_t, fmt: *const wchar_t, mut args: ...) -> c_int {
    vswprintf_va(b, n, fmt, va!(args))
}
#[no_mangle]
pub unsafe extern "C" fn __vfwprintf_chk(f: *mut FILE, _flag: c_int, fmt: *const wchar_t, ap: VaList) -> c_int {
    vfwprintf(f, fmt, ap)
}
#[no_mangle]
pub unsafe extern "C" fn __vwprintf_chk(_flag: c_int, fmt: *const wchar_t, ap: VaList) -> c_int {
    vwprintf(fmt, ap)
}
#[no_mangle]
pub unsafe extern "C" fn __fwprintf_chk(f: *mut FILE, _flag: c_int, fmt: *const wchar_t, mut args: ...) -> c_int {
    vfwprintf_va(f, fmt, va!(args))
}
#[no_mangle]
pub unsafe extern "C" fn __wprintf_chk(_flag: c_int, fmt: *const wchar_t, mut args: ...) -> c_int {
    vfwprintf_va(stdio::stdout_file(), fmt, va!(args))
}
#[no_mangle]
pub unsafe extern "C" fn __swprintf_chk(b: *mut wchar_t, n: size_t, _flag: c_int, have: size_t, fmt: *const wchar_t, mut args: ...) -> c_int {
    check(n, have);
    vswprintf_va(b, n, fmt, va!(args))
}
#[no_mangle]
pub unsafe extern "C" fn __vswprintf_chk(b: *mut wchar_t, n: size_t, _flag: c_int, have: size_t, fmt: *const wchar_t, ap: VaList) -> c_int {
    check(n, have);
    vswprintf(b, n, fmt, ap)
}

// --- wscanf --------------------------------------------------------------------------------------

struct WideStr(*const u32);
impl Input for WideStr {
    const WIDE: bool = true;
    fn get(&mut self) -> Option<u32> {
        // SAFETY: a string ending in 0, which is never passed.
        unsafe {
            let c = *self.0;
            self.0 = self.0.add(usize::from(c != 0));
            (c != 0).then_some(c)
        }
    }
    fn unget(&mut self, _: u32) {
        // SAFETY: only after a successful get.
        unsafe { self.0 = self.0.sub(1) }
    }
}
struct WideFile(*mut FILE);
impl Input for WideFile {
    const WIDE: bool = true;
    fn get(&mut self) -> Option<u32> {
        // SAFETY: a stream the caller has locked.
        let c = unsafe { stdio::fgetwc(self.0) };
        (c != u32::MAX).then_some(c)
    }
    fn unget(&mut self, c: u32) {
        // SAFETY: as above.
        unsafe { stdio::ungetwc(c, self.0) };
    }
}
unsafe fn vfwscanf_va(f: *mut FILE, fmt: *const wchar_t, va: &mut Va, era: Era) -> c_int {
    if stdio::fwide(f, 1) != 1 {
        return -1;
    }
    let _l = stdio::locked(f);
    scan(&mut WideFile(f), units(fmt), va, era)
}
unsafe fn vswscanf_va(s: *const wchar_t, fmt: *const wchar_t, va: &mut Va, era: Era) -> c_int {
    scan(&mut WideStr(s.cast()), units(fmt), va, era)
}
macro_rules! family {
    ($era:expr, $sw:ident $fw:ident $w:ident $vsw:ident $vfw:ident $vw:ident) => {
        #[no_mangle]
        pub unsafe extern "C" fn $sw(s: *const wchar_t, fmt: *const wchar_t, mut args: ...) -> c_int {
            vswscanf_va(s, fmt, va!(args), $era)
        }
        #[no_mangle]
        pub unsafe extern "C" fn $fw(f: *mut FILE, fmt: *const wchar_t, mut args: ...) -> c_int {
            vfwscanf_va(f, fmt, va!(args), $era)
        }
        #[no_mangle]
        pub unsafe extern "C" fn $w(fmt: *const wchar_t, mut args: ...) -> c_int {
            vfwscanf_va(stdio::stdin_file(), fmt, va!(args), $era)
        }
        #[no_mangle]
        pub unsafe extern "C" fn $vsw(s: *const wchar_t, fmt: *const wchar_t, ap: VaList) -> c_int {
            vswscanf_va(s, fmt, &mut Va::from(ap), $era)
        }
        #[no_mangle]
        pub unsafe extern "C" fn $vfw(f: *mut FILE, fmt: *const wchar_t, ap: VaList) -> c_int {
            vfwscanf_va(f, fmt, &mut Va::from(ap), $era)
        }
        #[no_mangle]
        pub unsafe extern "C" fn $vw(fmt: *const wchar_t, ap: VaList) -> c_int {
            vfwscanf_va(stdio::stdin_file(), fmt, &mut Va::from(ap), $era)
        }
    };
}
family!(Era::Gnu, swscanf fwscanf wscanf vswscanf vfwscanf vwscanf);
family!(Era::C99, __isoc99_swscanf __isoc99_fwscanf __isoc99_wscanf __isoc99_vswscanf __isoc99_vfwscanf __isoc99_vwscanf);
family!(Era::C23, __isoc23_swscanf __isoc23_fwscanf __isoc23_wscanf __isoc23_vswscanf __isoc23_vfwscanf __isoc23_vwscanf);

// --- numbers ---------------------------------------------------------------------------------------------

/// The start of a wide string as bytes: numbers have only ASCII, and one byte per character keeps
/// positions the same.
unsafe fn ascii(s: *const wchar_t) -> Vec<u8> {
    let mut v: Vec<u8> = units(s).iter().map(|c| if *c < 0x80 { *c as u8 } else if locale::iswspace(*c) != 0 { b' ' } else { 1 }).collect();
    v.push(0);
    v
}
unsafe fn wcsto<T: Real>(s: *const wchar_t, end: *mut *mut wchar_t) -> T {
    let b = ascii(s);
    let (v, used) = strto_bytes(&b[..b.len() - 1]);
    if !end.is_null() {
        *end = s.add(used).cast_mut();
    }
    v
}
macro_rules! wcsto {
    ($($name:ident $t:ty;)*) => { $(
        #[no_mangle]
        pub unsafe extern "C" fn $name(s: *const wchar_t, end: *mut *mut wchar_t) -> $t {
            wcsto(s, end)
        }
    )* };
}
wcsto! {
    wcstof f32; wcstof_l f32; __wcstof_l f32; __wcstof_internal f32;
    wcstod f64; wcstod_l f64; __wcstod_l f64; __wcstod_internal f64;
    wcstof128 f128; wcstof128_l f128; __wcstof128_internal f128;
}
macro_rules! wcsto_long {
    ($($name:ident)*) => { $(super::mathx::x87!($name, real, |_a, r, i, j| *r = wcsto::<X87>(i as *const wchar_t, j as *mut *mut wchar_t));)* };
}
wcsto_long!(wcstold wcstold_l __wcstold_l __wcstold_internal);

unsafe fn whole<R>(s: *const wchar_t, end: *mut *mut wchar_t, f: impl FnOnce(*const u8, *mut *mut u8) -> R) -> R {
    let b = ascii(s);
    let mut e = b.as_ptr().cast_mut();
    let r = f(b.as_ptr(), &mut e);
    if !end.is_null() {
        *end = s.add(e.offset_from(b.as_ptr()) as usize).cast_mut();
    }
    r
}
macro_rules! wcstol {
    ($t:ty, $f:path: $($name:ident)*) => { $(
        #[no_mangle]
        pub unsafe extern "C" fn $name(s: *const wchar_t, end: *mut *mut wchar_t, base: c_int) -> $t {
            whole(s, end, |s, e| $f(s, e, base))
        }
    )* };
}
// As above, the ones with one more argument (a locale, or a flag) are the same.
wcstol!(i64, super::string::strtol: wcstol wcstoll wcstoq wcstoimax wcstol_l wcstoll_l __wcstol_l __wcstoll_l __wcstol_internal __wcstoll_internal);
wcstol!(u64, super::string::strtoul: wcstoul wcstoull wcstouq wcstoumax wcstoul_l wcstoull_l __wcstoul_l __wcstoull_l __wcstoul_internal __wcstoull_internal);
wcstol!(i64, super::string::__isoc23_strtol: __isoc23_wcstol __isoc23_wcstoll __isoc23_wcstoimax __isoc23_wcstol_l __isoc23_wcstoll_l);
wcstol!(u64, super::string::__isoc23_strtoul: __isoc23_wcstoul __isoc23_wcstoull __isoc23_wcstoumax __isoc23_wcstoul_l __isoc23_wcstoull_l);

// --- more wcs functions ------------------------------------------------------------------------------------

#[no_mangle]
pub unsafe extern "C" fn wcpncpy(d: *mut wchar_t, s: *const wchar_t, n: size_t) -> *mut wchar_t {
    let len = locale::wcsnlen(s, n);
    ptr::copy_nonoverlapping(s, d, len);
    ptr::write_bytes(d.add(len), 0, n - len);
    d.add(len)
}
#[no_mangle]
pub unsafe extern "C" fn wcslcpy(d: *mut wchar_t, s: *const wchar_t, n: size_t) -> size_t {
    let len = locale::wcslen(s);
    if n > 0 {
        let k = len.min(n - 1);
        ptr::copy_nonoverlapping(s, d, k);
        *d.add(k) = 0;
    }
    len
}
#[no_mangle]
pub unsafe extern "C" fn wcslcat(d: *mut wchar_t, s: *const wchar_t, n: size_t) -> size_t {
    let len = locale::wcsnlen(d, n);
    len + if len == n { locale::wcslen(s) } else { wcslcpy(d.add(len), s, n - len) }
}
#[no_mangle]
pub unsafe extern "C" fn wcschrnul(s: *const wchar_t, c: wchar_t) -> *mut wchar_t {
    let mut p = s;
    while *p != 0 && *p != c {
        p = p.add(1);
    }
    p.cast_mut()
}
#[no_mangle]
pub unsafe extern "C" fn wcsncasecmp(a: *const wchar_t, b: *const wchar_t, n: size_t) -> c_int {
    for i in 0..n {
        let (x, y) = (*a.add(i), *b.add(i));
        let (l, m) = (locale::towlower(x as u32) as i32, locale::towlower(y as u32) as i32);
        if l != m {
            return l.wrapping_sub(m);
        }
        if x == 0 {
            break;
        }
    }
    0
}
#[no_mangle]
pub unsafe extern "C" fn wcsncasecmp_l(a: *const wchar_t, b: *const wchar_t, n: size_t, _l: P) -> c_int {
    wcsncasecmp(a, b, n)
}
#[no_mangle]
pub unsafe extern "C" fn wcscasecmp_l(a: *const wchar_t, b: *const wchar_t, _l: P) -> c_int {
    wcsncasecmp(a, b, usize::MAX)
}
#[no_mangle]
pub unsafe extern "C" fn wcstok(s: *mut wchar_t, set: *const wchar_t, save: *mut *mut wchar_t) -> *mut wchar_t {
    let mut p = if s.is_null() { *save } else { s };
    if p.is_null() {
        return p;
    }
    p = p.add(locale::wcsspn(p, set));
    if *p == 0 {
        *save = ptr::null_mut();
        return ptr::null_mut();
    }
    let end = p.add(locale::wcscspn(p, set));
    *save = if *end == 0 {
        ptr::null_mut()
    } else {
        *end = 0;
        end.add(1)
    };
    p
}
#[no_mangle]
pub extern "C" fn towctrans_l(c: u32, t: usize, _l: P) -> u32 {
    locale::towctrans(c, t)
}
#[no_mangle]
pub unsafe extern "C" fn wctrans_l(name: *const c_char, _l: P) -> usize {
    locale::wctrans(name)
}

// --- wide streams ---------------------------------------------------------------------------------------------

#[no_mangle]
pub unsafe extern "C" fn open_wmemstream(p: *mut *mut wchar_t, n: *mut size_t) -> *mut FILE {
    let c = alloc::boxed::Box::into_raw(alloc::boxed::Box::new(WideMem { text: Vec::new(), pos: 0, part: 0, left: 0, own: ptr::null_mut(), out: p, size: n }));
    let f = stdio::fopencookie(c.cast(), b"w\0".as_ptr(), stdio::CookieFns { read: None, write: Some(mem_write), seek: Some(mem_seek), close: Some(mem_close) });
    if !f.is_null() {
        // Nothing waits in a buffer, so positions are always in characters.
        stdio::setvbuf(f, ptr::null_mut(), 2, 0);
        stdio::fwide(f, 1);
    }
    f
}
/// The text behind open_wmemstream.
struct WideMem {
    text: Vec<wchar_t>,
    pos: usize,
    part: u32,
    left: u8,
    /// What `out` was last set to. The caller's pointer means nothing until then.
    own: *mut wchar_t,
    out: *mut *mut wchar_t,
    size: *mut size_t,
}
impl WideMem {
    unsafe fn publish(&mut self) {
        let p = super::umem::realloc(self.own.cast(), (self.text.len() + 1) * 4).cast::<wchar_t>();
        if !p.is_null() {
            ptr::copy_nonoverlapping(self.text.as_ptr(), p, self.text.len());
            // The text the caller sees ends at the position.
            *p.add(self.pos.min(self.text.len())) = 0;
            self.own = p;
            *self.out = p;
            *self.size = self.pos.min(self.text.len());
        }
    }
}
unsafe extern "C" fn mem_write(c: P, b: *const u8, n: size_t) -> isize {
    let m = &mut *c.cast::<WideMem>();
    let mut chars = alloc::vec![0; n];
    let mut w = WideBuf { buf: chars.as_mut_ptr(), cap: n, len: 0, part: m.part, left: m.left };
    w.put(core::slice::from_raw_parts(b, n));
    (m.part, m.left) = (w.part, w.left);
    let end = m.pos + w.len;
    if m.text.len() < end {
        m.text.resize(end, 0);
    }
    m.text[m.pos..end].copy_from_slice(&chars[..end - m.pos]);
    m.pos = end;
    m.publish();
    n as isize
}
unsafe extern "C" fn mem_seek(c: P, off: *mut i64, whence: c_int) -> c_int {
    let m = &mut *c.cast::<WideMem>();
    let base = match whence {
        0 => 0,
        1 => m.pos,
        _ => m.text.len(),
    };
    let Ok(to) = usize::try_from(base as i64 + *off) else {
        fl::errno::set(22);
        return -1;
    };
    if m.text.len() < to {
        m.text.resize(to, 0);
    }
    m.pos = to;
    m.publish();
    *off = to as i64;
    0
}
unsafe extern "C" fn mem_close(c: P) -> c_int {
    let mut m = alloc::boxed::Box::from_raw(c.cast::<WideMem>());
    m.publish();
    0
}
macro_rules! unlocked {
    ($($name:ident($($a:ident: $t:ty),*) -> $r:ty = $f:expr;)*) => { $(
        #[no_mangle]
        pub unsafe extern "C" fn $name($($a: $t),*) -> $r {
            $f
        }
    )* };
}
unlocked! {
    fgetwc_unlocked(f: *mut FILE) -> u32 = stdio::fgetwc(f);
    getwc_unlocked(f: *mut FILE) -> u32 = stdio::fgetwc(f);
    getwchar_unlocked() -> u32 = stdio::getwchar();
    fputwc_unlocked(c: u32, f: *mut FILE) -> u32 = stdio::fputwc(c, f);
    putwc_unlocked(c: u32, f: *mut FILE) -> u32 = stdio::fputwc(c, f);
    putwchar_unlocked(c: u32) -> u32 = stdio::putwchar(c);
    fputws_unlocked(s: *const wchar_t, f: *mut FILE) -> c_int = stdio::fputws(s, f);
    fgetws_unlocked(s: *mut wchar_t, n: c_int, f: *mut FILE) -> *mut wchar_t = stdio::fgetws(s, n, f);
}

// --- char8_t, char16_t, char32_t -------------------------------------------------------------------------------

static mut STATES: [MbState; 6] = [MbState { count: 0, value: 0 }; 6];
unsafe fn state<'a>(p: *mut MbState, own: usize) -> &'a mut MbState {
    if p.is_null() { &mut *ptr::addr_of_mut!(STATES[own]) } else { &mut *p }
}
const NONE: usize = usize::MAX; // (size_t) -1: not a character
const MORE: usize = usize::MAX - 2; // (size_t) -3: from the character before
/// Marks a state that holds output still to be given rather than input.
const PENDING: i32 = 0x100;

#[no_mangle]
pub unsafe extern "C" fn mbrtoc32(pc: *mut u32, s: *const c_char, n: size_t, ps: *mut MbState) -> size_t {
    if s.is_null() {
        return mbrtoc32(ptr::null_mut(), b"\0".as_ptr(), 1, ps);
    }
    locale::mbrtowc(pc.cast(), s, n, state(ps, 0))
}
#[no_mangle]
pub unsafe extern "C" fn c32rtomb(s: *mut c_char, c: u32, ps: *mut MbState) -> size_t {
    locale::wcrtomb(s, c as wchar_t, state(ps, 1))
}
#[no_mangle]
pub unsafe extern "C" fn mbrtoc16(pc: *mut u16, s: *const c_char, n: size_t, ps: *mut MbState) -> size_t {
    let st = state(ps, 2);
    if s.is_null() {
        return mbrtoc16(ptr::null_mut(), b"\0".as_ptr(), 1, ps);
    }
    if st.count == PENDING {
        if !pc.is_null() {
            *pc = st.value as u16;
        }
        *st = MbState { count: 0, value: 0 };
        return MORE;
    }
    let mut c = 0;
    let r = locale::mbrtowc(&mut c, s, n, st);
    if r >= usize::MAX - 1 {
        return r;
    }
    let c = c as u32;
    let first = if c < 0x10000 {
        c
    } else {
        *st = MbState { count: PENDING, value: 0xdc00 + (c & 0x3ff) };
        0xd7c0 + (c >> 10)
    };
    if !pc.is_null() {
        *pc = first as u16;
    }
    r
}
#[no_mangle]
pub unsafe extern "C" fn c16rtomb(s: *mut c_char, c: u16, ps: *mut MbState) -> size_t {
    let st = state(ps, 3);
    if s.is_null() {
        *st = MbState { count: 0, value: 0 };
        return 1;
    }
    let mut v = u32::from(c);
    if st.count == PENDING {
        let high = st.value;
        *st = MbState { count: 0, value: 0 };
        if !(0xdc00..0xe000).contains(&v) {
            fl::errno::set(84);
            return NONE;
        }
        v = 0x10000 + ((high & 0x3ff) << 10) + (v & 0x3ff);
    } else if (0xd800..0xdc00).contains(&v) {
        *st = MbState { count: PENDING, value: v };
        return 0;
    }
    locale::wcrtomb(s, v as wchar_t, ptr::null_mut())
}
#[no_mangle]
pub unsafe extern "C" fn mbrtoc8(pc: *mut u8, s: *const c_char, n: size_t, ps: *mut MbState) -> size_t {
    let st = state(ps, 4);
    if s.is_null() {
        return mbrtoc8(ptr::null_mut(), b"\0".as_ptr(), 1, ps);
    }
    if st.count >= PENDING {
        // The bytes left are in `value`, the next one lowest.
        if !pc.is_null() {
            *pc = st.value as u8;
        }
        st.value >>= 8;
        st.count -= 1;
        if st.count < PENDING {
            *st = MbState { count: 0, value: 0 };
        }
        return MORE;
    }
    let mut c = 0;
    let r = locale::mbrtowc(&mut c, s, n, st);
    if r >= usize::MAX - 1 {
        return r;
    }
    let mut b = [0; 4];
    let len = utf8_encode(c as u32, &mut b);
    if !pc.is_null() {
        *pc = b[0];
    }
    if len > 1 {
        *st = MbState { count: PENDING + len as i32 - 2, value: u32::from_le_bytes([b[1], b[2], b[3], 0]) };
    }
    r
}
#[no_mangle]
pub unsafe extern "C" fn c8rtomb(s: *mut c_char, c: u8, ps: *mut MbState) -> size_t {
    let st = state(ps, 5);
    if s.is_null() {
        *st = MbState { count: 0, value: 0 };
        return 1;
    }
    // Count of bytes still to come, and the character so far.
    let (left, value) = match (st.count, c) {
        (0, 0..=0x7f) => (0, u32::from(c)),
        (0, 0xc2..=0xdf) => (1, u32::from(c & 0x1f)),
        (0, 0xe0..=0xef) => (2, u32::from(c & 0xf)),
        (0, 0xf0..=0xf4) => (3, u32::from(c & 7)),
        (n @ 1.., 0x80..=0xbf) => (n - 1, st.value << 6 | u32::from(c & 0x3f)),
        _ => (-1, 0),
    };
    // Too long, too big, or half a surrogate pair: seen as soon as the second byte is there.
    let wrong = match (st.count, left) {
        (2, 1) => value < 0x20 || (0x360..0x380).contains(&value),
        (3, 2) => !(0x10..0x110).contains(&value),
        _ => left < 0,
    };
    if wrong {
        *st = MbState { count: 0, value: 0 };
        fl::errno::set(84);
        return NONE;
    }
    *st = MbState { count: left, value: if left == 0 { 0 } else { value } };
    if left > 0 { 0 } else { locale::wcrtomb(s, value as wchar_t, ptr::null_mut()) }
}

// --- with the size of the destination checked --------------------------------------------------------------------

fn check(need: usize, have: usize) {
    if need > have {
        // SAFETY: ends the program.
        unsafe { __chk_fail() }
    }
}
unlocked! {
    __wcscpy_chk(d: *mut wchar_t, s: *const wchar_t, have: size_t) -> *mut wchar_t = { check(locale::wcslen(s) + 1, have); locale::wcscpy(d, s) };
    __wcpcpy_chk(d: *mut wchar_t, s: *const wchar_t, have: size_t) -> *mut wchar_t = { check(locale::wcslen(s) + 1, have); locale::wcpcpy(d, s) };
    __wcsncpy_chk(d: *mut wchar_t, s: *const wchar_t, n: size_t, have: size_t) -> *mut wchar_t = { check(n, have); locale::wcsncpy(d, s, n) };
    __wcpncpy_chk(d: *mut wchar_t, s: *const wchar_t, n: size_t, have: size_t) -> *mut wchar_t = { check(n, have); wcpncpy(d, s, n) };
    __wcscat_chk(d: *mut wchar_t, s: *const wchar_t, have: size_t) -> *mut wchar_t = { check(locale::wcslen(d) + locale::wcslen(s) + 1, have); locale::wcscat(d, s) };
    __wcsncat_chk(d: *mut wchar_t, s: *const wchar_t, n: size_t, have: size_t) -> *mut wchar_t = { check(locale::wcslen(d) + locale::wcsnlen(s, n) + 1, have); locale::wcsncat(d, s, n) };
    __wcslcpy_chk(d: *mut wchar_t, s: *const wchar_t, n: size_t, have: size_t) -> size_t = { check(n, have); wcslcpy(d, s, n) };
    __wcslcat_chk(d: *mut wchar_t, s: *const wchar_t, n: size_t, have: size_t) -> size_t = { check(n, have); wcslcat(d, s, n) };
    __wmempcpy_chk(d: *mut wchar_t, s: *const wchar_t, n: size_t, have: size_t) -> *mut wchar_t = { check(n, have); locale::wmempcpy(d, s, n) };
    __wctomb_chk(d: *mut c_char, c: wchar_t, have: size_t) -> c_int = { check(locale::mb_cur_max(), have); locale::wctomb(d, c) };
    __wcstombs_chk(d: *mut c_char, s: *const wchar_t, n: size_t, have: size_t) -> size_t = { check(n, have); locale::wcstombs(d, s, n) };
    __wcsrtombs_chk(d: *mut c_char, s: *mut *const wchar_t, n: size_t, ps: *mut MbState, have: size_t) -> size_t = { check(n, have); locale::wcsrtombs(d, s, n, ps) };
    __wcsnrtombs_chk(d: *mut c_char, s: *mut *const wchar_t, w: size_t, n: size_t, ps: *mut MbState, have: size_t) -> size_t = { check(n, have); locale::wcsnrtombs(d, s, w, n, ps) };
    __fgetws_chk(s: *mut wchar_t, have: size_t, n: c_int, f: *mut FILE) -> *mut wchar_t = { check(n.max(0) as usize, have); stdio::fgetws(s, n, f) };
    __fgetws_unlocked_chk(s: *mut wchar_t, have: size_t, n: c_int, f: *mut FILE) -> *mut wchar_t = { check(n.max(0) as usize, have); stdio::fgetws(s, n, f) };
}
