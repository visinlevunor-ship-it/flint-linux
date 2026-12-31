//! printf conversions a program adds itself: register_printf_specifier and its relatives.

use super::mathx::X87;
use super::printf::{Len, Spec, Va};
use super::stdio::{self, FILE};
use crate::fl;
use alloc::vec::Vec;
use core::ffi::c_void;
use core::ptr;

type c_int = i32;

/// glibc's struct printf_info.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Info {
    prec: c_int,
    width: c_int,
    spec: i32,
    /// is_long_double, is_short, is_long, alt, space, left, showsign, group, extra, is_char,
    /// wide, i18n, is_binary128: one bit each
    bits: u16,
    user: u16,
    pad: i32,
}
type Print = unsafe extern "C" fn(*mut FILE, *const Info, *const *const c_void) -> c_int;
type ArgInfo = unsafe extern "C" fn(*const Info, usize, *mut c_int, *mut c_int) -> c_int;
type ReadArg = unsafe extern "C" fn(*mut c_void, *mut super::printf::RawVa);

#[derive(Clone, Copy)]
pub struct Hook {
    print: Print,
    arginfo: Option<ArgInfo>,
}
static mut HOOKS: [Option<Hook>; 128] = [None; 128];
/// Types from register_printf_type, from 8 on.
static mut TYPES: Vec<ReadArg> = Vec::new();
const PA_LAST: usize = 8;

impl Info {
    /// The same as a format for printf, NUL at the end, and whether it is for a long double
    pub fn format(&self) -> (Vec<u8>, bool) {
        let bit = |i: u16| self.bits >> i & 1 == 1;
        let mut v = b"%".to_vec();
        for (on, c) in [(bit(3), b'#'), (bit(4), b' '), (bit(5), b'-'), (bit(6), b'+'), (self.pad == 48, b'0')] {
            if on {
                v.push(c);
            }
        }
        if self.width > 0 {
            v.extend(alloc::format!("{}", self.width).bytes());
        }
        if self.prec >= 0 {
            v.extend(alloc::format!(".{}", self.prec).bytes());
        }
        if bit(0) {
            v.push(b'L');
        }
        // As __printf_fp takes it: e, f, or anything else for g
        let c = if (0..128).contains(&self.spec) { self.spec as u8 } else { b'g' };
        let g = if c.is_ascii_uppercase() { b'G' } else { b'g' };
        v.extend([if matches!(c, b'e' | b'E' | b'f' | b'F') { c } else { g }, 0]);
        (v, bit(0))
    }
    pub fn new(s: &Spec, wide: bool) -> Info {
        let flags = [s.len == Len::LD || s.len == Len::LL, s.len == Len::H, matches!(s.len, Len::L | Len::J | Len::Z | Len::T | Len::LL), s.alt, s.space, s.minus, s.plus, false, false, s.len == Len::HH, wide, false, false];
        let bits = flags.iter().enumerate().fold(0, |b, (i, f)| b | u16::from(*f) << i);
        Info { prec: s.prec.map_or(-1, |p| p as c_int), width: s.width as c_int, spec: s.conv.into(), bits, user: 0, pad: if s.zero { 48 } else { 32 } }
    }
}

pub fn registered(conv: u8) -> Option<Hook> {
    // SAFETY: programs register before they print; a table of plain values.
    unsafe { *HOOKS.get(usize::from(conv))? }
}

impl Hook {
    /// Print one conversion through the program's function.
    pub unsafe fn print(self, info: Info, va: &mut Va, put: &mut dyn FnMut(&[u8])) -> Option<()> {
        const MOST: usize = 16;
        let (mut types, mut sizes) = ([0; MOST], [0; MOST]);
        let n = self.arginfo.map_or(0, |f| f(&info, MOST, types.as_mut_ptr(), sizes.as_mut_ptr())).clamp(0, MOST as c_int) as usize;
        // Each argument in 16 bytes of its own, or more for a type of the program's.
        let mut slots: Vec<Vec<u128>> = Vec::new();
        for (t, size) in types[..n].iter().zip(sizes) {
            let mut slot = alloc::vec![0u128; (size.max(16) as usize).div_ceil(16)];
            let p: *mut c_void = slot.as_mut_ptr().cast();
            match (t & 0xff, t & 0x100 != 0) {
                (7, true) => *p.cast::<X87>() = va.ld(),
                (7, false) => *p.cast::<f64>() = va.dbl(),
                (6, _) => *p.cast::<f32>() = va.dbl() as f32,
                (t, _) if t as usize >= PA_LAST => {
                    let types = &*ptr::addr_of!(TYPES);
                    types.get(t as usize - PA_LAST)?(p, va.0);
                }
                _ => *p.cast::<u64>() = va.int(),
            }
            slots.push(slot);
        }
        // For a type of the program's, the function gets a pointer to a pointer to it.
        let own: Vec<*const c_void> = slots.iter().map(|s| s.as_ptr().cast()).collect();
        let args: Vec<*const c_void> = own.iter().zip(types).map(|(p, t)| if (t & 0xff) as usize >= PA_LAST { ptr::from_ref(p).cast() } else { *p }).collect();
        let (mut text, mut len) = (ptr::null_mut(), 0);
        let f = stdio::open_memstream(&mut text, &mut len);
        if f.is_null() {
            return None;
        }
        let r = (self.print)(f, &info, args.as_ptr());
        stdio::fclose(f);
        put(core::slice::from_raw_parts(text, len));
        super::umem::free(text.cast());
        (r >= 0).then_some(())
    }
}

#[no_mangle]
pub unsafe extern "C" fn register_printf_specifier(spec: c_int, print: Option<Print>, arginfo: Option<ArgInfo>) -> c_int {
    let Ok(i @ 0..=127) = usize::try_from(spec) else {
        fl::errno::set(22);
        return -1;
    };
    HOOKS[i] = print.map(|print| Hook { print, arginfo });
    0
}
#[no_mangle]
pub unsafe extern "C" fn register_printf_function(spec: c_int, print: Option<Print>, arginfo: Option<ArgInfo>) -> c_int {
    // The older interface; its arginfo takes no sizes and does not mind being given them.
    register_printf_specifier(spec, print, arginfo)
}
#[no_mangle]
pub unsafe extern "C" fn register_printf_type(read: ReadArg) -> c_int {
    let types = &mut *ptr::addr_of_mut!(TYPES);
    types.push(read);
    (PA_LAST + types.len() - 1) as c_int
}

/// Length modifiers of the program's own: their text, and the bit each sets in `user`.
static mut MODIFIERS: Vec<(Vec<u8>, u16)> = Vec::new();
#[no_mangle]
pub unsafe extern "C" fn register_printf_modifier(s: *const i32) -> c_int {
    let mut t = Vec::new();
    while *s.add(t.len()) != 0 {
        let c = *s.add(t.len());
        if !(33..127).contains(&c) {
            break;
        }
        t.push(c as u8);
    }
    let list = &mut *ptr::addr_of_mut!(MODIFIERS);
    if t.is_empty() || *s.add(t.len()) != 0 {
        fl::errno::set(22);
        return -1;
    }
    if list.len() >= 8 {
        fl::errno::set(28);
        return -1;
    }
    let bit = 1 << (8 + list.len());
    list.push((t, bit));
    bit.into()
}
/// The program's modifier at the start of `f`: its length and bit.
pub fn modifier(f: &[u8]) -> Option<(usize, u16)> {
    // SAFETY: as for HOOKS.
    let list = unsafe { &*ptr::addr_of!(MODIFIERS) };
    list.iter().filter(|(t, _)| f.starts_with(t)).map(|(t, b)| (t.len(), *b)).max()
}
impl Info {
    pub fn with(self, user: u16) -> Info {
        Info { user, ..self }
    }
}

/// A ready-made conversion for register_printf_specifier: a number with a unit, "1.500M".
#[no_mangle]
pub unsafe extern "C" fn printf_size(f: *mut FILE, info: *const Info, args: *const *const c_void) -> c_int {
    let i = &*info;
    let mut v = if i.bits & 1 != 0 { super::mathx::to_double(**args.cast::<*const X87>()) } else { **args.cast::<*const f64>() };
    // Capital letters count in thousands, small ones in 1024s.
    let big = i.spec < i32::from(b'a');
    let (step, units) = if big { (1000.0, b" KMGTPEZY") } else { (1024.0, b" kmgtpezy") };
    let mut u = 0;
    if v.is_finite() {
        while v >= step && u < units.len() - 1 {
            v /= step;
            u += 1;
        }
    }
    let prec = if i.prec < 0 { 3 } else { i.prec };
    let mut body = Vec::new();
    let mut spec = Spec { minus: false, plus: i.bits & 64 != 0, space: i.bits & 16 != 0, alt: i.bits & 8 != 0, zero: false, width: 0, prec: Some(prec as usize), len: Len::None, conv: b'f', user: 0 };
    let finite = v.is_finite();
    super::printf::print_double(&mut body, &spec, v);
    if finite {
        body.push(units[u]);
    }
    spec.minus = i.bits & 32 != 0;
    let pad = (i.width.max(0) as usize).saturating_sub(body.len());
    let fill = if finite { i.pad as u8 } else { b' ' };
    let _l = stdio::locked(f);
    let mut spaces = alloc::vec![fill; pad];
    if spec.minus {
        spaces.fill(b' ');
        body.extend(spaces);
    } else if fill == b'0' {
        let at = usize::from(matches!(body.first(), Some(b'-' | b'+' | b' ')));
        body.splice(at..at, spaces);
    } else {
        spaces.extend(body);
        body = spaces;
    }
    if stdio::put_bytes(f, &body) < body.len() { -1 } else { body.len() as c_int }
}
#[no_mangle]
pub unsafe extern "C" fn printf_size_info(info: *const Info, n: usize, types: *mut c_int) -> c_int {
    if n >= 1 {
        *types = 7 | if (*info).bits & 1 != 0 { 0x100 } else { 0 };
    }
    1
}
