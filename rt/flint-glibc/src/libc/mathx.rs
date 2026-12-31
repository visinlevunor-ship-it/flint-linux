//! The rest of glibc's libm, in every format: float, double, long double and _Float128. The work
//! is in `num` (special cases) and `big` (values); this file connects them to C. Names glibc has
//! for the same function (sinf64x is sinl) are in aliases.txt.
//!
//! A long double is passed on the stack and returned on the x87 stack, which Rust has no type
//! for: `x87!` writes the few instructions that hand Rust pointers instead.

use super::flt::{self, Text};
use super::num::{self, Class, Ctx, Fmt, Num, Pair};
use crate::fl;

type c_int = i32;

/// A long double as it lies in memory.
#[repr(C, align(16))]
#[derive(Clone, Copy)]
pub struct X87 {
    m: u64,
    se: u16,
    pad: [u16; 3],
}

pub trait Real: Copy {
    const F: &'static Fmt;
    fn split(self) -> Num;
    fn join(n: Num) -> Self;
}
/// From the bits of a format with an implicit top bit: `p` significant bits, `w` exponent bits.
fn split_bits(b: u128, p: u32, w: u32) -> Num {
    let neg = b >> (p - 1 + w) & 1 == 1;
    let m = b & ((1 << (p - 1)) - 1);
    let e = (b >> (p - 1)) as i32 & ((1 << w) - 1);
    let bias = (1 << (w - 1)) - 1 + p as i32 - 1;
    let class = match (e, m) {
        (0, 0) => Class::Zero,
        (e, _) if e < (1 << w) - 1 => Class::Finite,
        (_, 0) => Class::Inf,
        _ => Class::Nan,
    };
    if class != Class::Finite {
        return Num { neg, class, m, e: 0 };
    }
    Num { neg, class, m: m | u128::from(e != 0) << (p - 1), e: e.max(1) - bias }
}
fn join_bits(n: Num, p: u32, w: u32) -> u128 {
    let top = ((1u128 << w) - 1) << (p - 1);
    let bias = (1 << (w - 1)) - 1 + p as i32 - 1;
    u128::from(n.neg) << (p - 1 + w)
        | match n.class {
            Class::Zero => 0,
            Class::Inf => top,
            Class::Nan => top | n.m,
            Class::Finite if n.m >> (p - 1) == 0 => n.m,
            Class::Finite => ((n.e + bias) as u128) << (p - 1) | n.m & ((1 << (p - 1)) - 1),
        }
}
macro_rules! format {
    ($t:ty, $bits:ty, $f:ident, $p:expr, $w:expr) => {
        impl Real for $t {
            const F: &'static Fmt = &num::$f;
            fn split(self) -> Num {
                split_bits(self.to_bits() as u128, $p, $w)
            }
            fn join(n: Num) -> $t {
                <$t>::from_bits(join_bits(n, $p, $w) as $bits)
            }
        }
    };
}
format!(f32, u32, F32, 24, 8);
format!(f64, u64, F64, 53, 11);
format!(f128, u128, F128, 113, 15);
impl Real for X87 {
    const F: &'static Fmt = &num::X80;
    fn split(self) -> Num {
        let (neg, e) = (self.se >> 15 == 1, i32::from(self.se & 0x7fff));
        if e == 0x7fff {
            let m = u128::from(self.m << 1 >> 1);
            return Num { neg, class: if m == 0 { Class::Inf } else { Class::Nan }, m, e: 0 };
        }
        if self.m == 0 {
            return num::zero(neg);
        }
        Num { neg, class: Class::Finite, m: u128::from(self.m), e: e.max(1) - 16446 }
    }
    fn join(n: Num) -> X87 {
        let (m, e) = match n.class {
            Class::Zero => (0, 0),
            Class::Inf => (1 << 63, 0x7fff),
            Class::Nan => (1 << 63 | n.m as u64, 0x7fff),
            Class::Finite => (n.m as u64, if n.m >> 63 == 0 { 0 } else { (n.e + 16446) as u16 }),
        };
        X87 { m, se: e | u16::from(n.neg) << 15, pad: [0; 3] }
    }
}

/// Run a function with the current rounding mode, then report what went wrong as C does: in
/// errno and in the floating-point flags.
fn run<R>(f: &'static Fmt, work: impl FnOnce(&mut Ctx) -> R) -> R {
    let e = fl::errno::get();
    let (r, flags) = flagged(f, work);
    let new = if flags & num::INVALID != 0 { 33 } else { 34 };
    fl::errno::set(if flags & (num::INVALID | num::POLE | num::OVER | num::VANISHED | num::INNER) != 0 { new } else { e });
    r
}
fn mostly_quiet<R>(f: &'static Fmt, work: impl FnOnce(&mut Ctx) -> R) -> R {
    let (r, flags) = flagged(f, work);
    if flags & num::INNER != 0 {
        fl::errno::set(34);
    }
    r
}
/// The same without errno, which glibc's complex functions leave alone.
fn flagged<R>(f: &'static Fmt, work: impl FnOnce(&mut Ctx) -> R) -> (R, u16) {
    let mut c = Ctx { f, mode: (super::math::fegetround() >> 10) as u8, flags: 0 };
    let r = work(&mut c);
    let has = |b: u16| c.flags & b != 0;
    let mut e = 0;
    for (bits, flag) in [(num::INVALID | num::QUIET_INVALID, 1), (num::POLE | num::QUIET_POLE, 4), (num::OVER | num::QUIET_OVER, 8), (num::UNDER, 16), (num::INEXACT, 32)] {
        if has(bits) {
            e |= flag;
        }
    }
    if e != 0 {
        // SAFETY: only sets flags.
        unsafe { super::math::feraiseexcept(e) };
    }
    (r, c.flags)
}

fn one<T: Real>(f: fn(&mut Ctx, Num) -> Num, x: T) -> T {
    T::join(run(T::F, |c| f(c, x.split())))
}
fn two<T: Real>(f: fn(&mut Ctx, Num, Num) -> Num, x: T, y: T) -> T {
    T::join(run(T::F, |c| f(c, x.split(), y.split())))
}
/// fma, which leaves errno alone.
fn three<T: Real>(f: fn(&mut Ctx, Num, Num, Num) -> Num, x: T, y: T, z: T) -> T {
    T::join(flagged(T::F, |c| f(c, x.split(), y.split(), z.split())).0)
}
fn to_int<T: Real>(f: fn(&mut Ctx, Num) -> i64, x: T) -> i64 {
    run(T::F, |c| f(c, x.split()))
}
fn with_int<T: Real>(f: fn(&mut Ctx, Num, i64) -> Num, x: T, n: i64) -> T {
    T::join(run(T::F, |c| f(c, x.split(), n)))
}
fn and_int<T: Real>(f: fn(&mut Ctx, Num) -> (Num, i64), x: T) -> (T, c_int) {
    let (y, n) = run(T::F, |c| f(c, x.split()));
    (T::join(y), n as c_int)
}
fn both<T: Real>(f: fn(&mut Ctx, Num) -> (Num, Num), x: T) -> (T, T) {
    let (y, z) = run(T::F, |c| f(c, x.split()));
    (T::join(y), T::join(z))
}
fn complex_in<T: Real>(z: Complex<T>) -> Pair {
    [z.re.split(), z.im.split()]
}
fn complex<T: Real>(f: fn(&mut Ctx, Pair) -> Pair, z: Complex<T>) -> Complex<T> {
    let [a, b] = mostly_quiet(T::F, |c| f(c, complex_in(z)));
    Complex { re: T::join(a), im: T::join(b) }
}
fn complex_power<T: Real>(f: fn(&mut Ctx, Pair, Pair) -> Pair, z: Complex<T>, w: Complex<T>) -> Complex<T> {
    let [a, b] = mostly_quiet(T::F, |c| f(c, complex_in(z), complex_in(w)));
    Complex { re: T::join(a), im: T::join(b) }
}
fn part<T: Real>(f: fn(&mut Ctx, Pair) -> Num, z: Complex<T>) -> T {
    T::join(run(T::F, |c| f(c, complex_in(z))))
}
/// `double complex` and its like: C passes them as this struct.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Complex<T> {
    re: T,
    im: T,
}

/// Define a C function that takes long doubles. The Rust side gets a pointer to them (one after
/// another), a place for the result, and the first two integer or pointer arguments.
macro_rules! x87 {
    ($name:ident, $after:tt, |$a:ident, $r:ident, $i:ident, $j:ident| $body:expr) => {
        const _: () = {
            unsafe extern "C" fn body($a: *const $crate::libc::mathx::X87, $r: *mut $crate::libc::mathx::X87, $i: u64, $j: u64) -> $crate::libc::mathx::x87!(@type $after) {
                $body
            }
            #[unsafe(naked)]
            #[no_mangle]
            unsafe extern "C" fn $name() {
                core::arch::naked_asm!(
                "mov rdx, rdi",
                "mov rcx, rsi",
                "lea rdi, [rsp + 8]",
                "sub rsp, 40",
                "mov rsi, rsp",
                "call {f}",
                $crate::libc::mathx::x87!(@load $after),
                "add rsp, 40",
                "ret",
                f = sym body
                );
            }
        };
    };
    (@type real) => { () };
    (@type complex) => { () };
    (@type nothing) => { () };
    (@type int) => { i64 };
    (@type f) => { f32 };
    (@type d) => { f64 };
    (@load real) => { "fld tbyte ptr [rsp]" };
    (@load complex) => { "fld tbyte ptr [rsp + 16]\nfld tbyte ptr [rsp]" };
    (@load $other:tt) => { "" };
}
pub(crate) use x87;

/// Define a C function that returns a long double but takes none; the place for it goes in `$reg`,
/// the first register for integers that the arguments leave free.
macro_rules! to_x87 {
    ($name:ident, $reg:literal, |$($x:ident: $t:ty),+| $body:expr) => {
        const _: () = {
            unsafe extern "C" fn body($($x: $t),+, r: *mut X87) {
                *r = $body;
            }
            #[unsafe(naked)]
            #[no_mangle]
            unsafe extern "C" fn $name() {
                core::arch::naked_asm!(
                "sub rsp, 24",
                concat!("mov ", $reg, ", rsp"),
                "call {f}",
                "fld tbyte ptr [rsp]",
                "add rsp, 24",
                "ret",
                f = sym body
                );
            }
        };
    };
}

/// What kind of number: no rounding, nothing to report.
fn kind<T: Real>(f: fn(&mut Ctx, Num) -> i64, x: T) -> i64 {
    f(&mut Ctx { f: T::F, mode: 0, flags: 0 }, x.split())
}

/// The C types behind the letters in the lists below: float, double, _Float128, long double.
macro_rules! t {
    (f) => { f32 };
    (d) => { f64 };
    (q) => { f128 };
    (l) => { X87 };
}

// One macro for each way of passing arguments. Each takes a function of `num` and a list of
// "letter name" pairs.
macro_rules! one {
    ($f:path: $($k:tt $name:ident),*) => { $(one!(@$k $f, $name);)* };
    (@l $f:path, $name:ident) => { x87!($name, real, |a, r, _i, _j| { *r = one($f, *a) }); };
    (@$k:tt $f:path, $name:ident) => {
        const _: () = {
            type T = t!($k);
            #[no_mangle]
            pub unsafe extern "C" fn $name(x: T) -> T { one($f, x) }
        };
    };
}
macro_rules! two {
    ($f:path: $($k:tt $name:ident),*) => { $(two!(@$k $f, $name);)* };
    (@l $f:path, $name:ident) => { x87!($name, real, |a, r, _i, _j| { *r = two($f, *a, *a.add(1)) }); };
    (@$k:tt $f:path, $name:ident) => {
        const _: () = {
            type T = t!($k);
            #[no_mangle]
            pub unsafe extern "C" fn $name(x: T, y: T) -> T { two($f, x, y) }
        };
    };
}
macro_rules! three {
    ($f:path: $($k:tt $name:ident),*) => { $(three!(@$k $f, $name);)* };
    (@l $f:path, $name:ident) => { x87!($name, real, |a, r, _i, _j| { *r = three($f, *a, *a.add(1), *a.add(2)) }); };
    (@$k:tt $f:path, $name:ident) => {
        const _: () = {
            type T = t!($k);
            #[no_mangle]
            pub unsafe extern "C" fn $name(x: T, y: T, z: T) -> T { three($f, x, y, z) }
        };
    };
}
macro_rules! complex {
    ($f:path: $($k:tt $name:ident),*) => { $(complex!(@$k $f, $name);)* };
    (@l $f:path, $name:ident) => { x87!($name, complex, |a, r, _i, _j| { *r.cast::<Complex<X87>>() = complex($f, *a.cast::<Complex<X87>>()) }); };
    (@$k:tt $f:path, $name:ident) => {
        const _: () = {
            type T = t!($k);
            #[no_mangle]
            pub unsafe extern "C" fn $name(z: Complex<T>) -> Complex<T> { complex($f, z) }
        };
    };
}
macro_rules! cpow {
    ($f:path: $($k:tt $name:ident),*) => { $(cpow!(@$k $f, $name);)* };
    (@l $f:path, $name:ident) => { x87!($name, complex, |a, r, _i, _j| { *r.cast::<Complex<X87>>() = complex_power($f, *a.cast::<Complex<X87>>(), *a.add(2).cast::<Complex<X87>>()) }); };
    (@$k:tt $f:path, $name:ident) => {
        const _: () = {
            type T = t!($k);
            #[no_mangle]
            pub unsafe extern "C" fn $name(z: Complex<T>, w: Complex<T>) -> Complex<T> { complex_power($f, z, w) }
        };
    };
}
macro_rules! part {
    // cabs sets errno, being hypot.
    ($f:path: $($k:tt $name:ident),*) => { $(part!(@$k $f, $name);)* };
    (@l $f:path, $name:ident) => { x87!($name, real, |a, r, _i, _j| { *r = part($f, *a.cast::<Complex<X87>>()) }); };
    (@$k:tt $f:path, $name:ident) => {
        const _: () = {
            type T = t!($k);
            #[no_mangle]
            pub unsafe extern "C" fn $name(z: Complex<T>) -> T { part($f, z) }
        };
    };
}
macro_rules! int {
    ($f:path: $($k:tt $name:ident),*) => { $(int!(@$k $f, $name);)* };
    (@l $f:path, $name:ident) => { x87!($name, int, |a, _r, _i, _j| { to_int($f, *a) }); };
    (@$k:tt $f:path, $name:ident) => {
        const _: () = {
            type T = t!($k);
            #[no_mangle]
            pub unsafe extern "C" fn $name(x: T) -> c_int { to_int($f, x) as c_int }
        };
    };
}
macro_rules! long {
    ($f:path: $($k:tt $name:ident),*) => { $(long!(@$k $f, $name);)* };
    (@l $f:path, $name:ident) => { x87!($name, int, |a, _r, _i, _j| { to_int($f, *a) }); };
    (@$k:tt $f:path, $name:ident) => {
        const _: () = {
            type T = t!($k);
            #[no_mangle]
            pub unsafe extern "C" fn $name(x: T) -> i64 { to_int($f, x) }
        };
    };
}
macro_rules! kind {
    ($f:path: $($k:tt $name:ident),*) => { $(kind!(@$k $f, $name);)* };
    (@l $f:path, $name:ident) => { x87!($name, int, |a, _r, _i, _j| { kind($f, *a) }); };
    (@$k:tt $f:path, $name:ident) => {
        const _: () = {
            type T = t!($k);
            #[no_mangle]
            pub unsafe extern "C" fn $name(x: T) -> c_int { kind($f, x) as c_int }
        };
    };
}
macro_rules! int2 {
    ($f:path: $($k:tt $name:ident),*) => { $(int2!(@$k $f, $name);)* };
    (@l $f:path, $name:ident) => { x87!($name, int, |a, _r, _i, _j| { run(X87::F, |c| $f(c, (*a).split(), (*a.add(1)).split())) }); };
    (@$k:tt $f:path, $name:ident) => {
        const _: () = {
            type T = t!($k);
            #[no_mangle]
            pub unsafe extern "C" fn $name(x: T, y: T) -> c_int { run(T::F, |c| $f(c, x.split(), y.split())) as c_int }
        };
    };
}
macro_rules! fromfp {
    ($f:path: $($k:tt $name:ident),*) => { $(fromfp!(@$k $f, $name);)* };
    (@l $f:path, $name:ident) => { x87!($name, int, |a, _r, i, j| { run(X87::F, |c| $f(c, (*a).split(), i as i64, u64::from(j as u32))) }); };
    (@$k:tt $f:path, $name:ident) => {
        const _: () = {
            type T = t!($k);
            #[no_mangle]
            pub unsafe extern "C" fn $name(x: T, how: c_int, width: u32) -> i64 { run(T::F, |c| $f(c, x.split(), i64::from(how), u64::from(width))) }
        };
    };
}
macro_rules! scale_int {
    ($f:path: $($k:tt $name:ident),*) => { $(scale_int!(@$k $f, $name);)* };
    (@l $f:path, $name:ident) => { x87!($name, real, |a, r, i, _j| { *r = with_int($f, *a, i64::from(i as i32)) }); };
    (@$k:tt $f:path, $name:ident) => {
        const _: () = {
            type T = t!($k);
            #[no_mangle]
            pub unsafe extern "C" fn $name(x: T, n: c_int) -> T { with_int($f, x, i64::from(n)) }
        };
    };
}
macro_rules! scale_long {
    ($f:path: $($k:tt $name:ident),*) => { $(scale_long!(@$k $f, $name);)* };
    (@l $f:path, $name:ident) => { x87!($name, real, |a, r, i, _j| { *r = with_int($f, *a, i as i64) }); };
    (@$k:tt $f:path, $name:ident) => {
        const _: () = {
            type T = t!($k);
            #[no_mangle]
            pub unsafe extern "C" fn $name(x: T, n: i64) -> T { with_int($f, x, n) }
        };
    };
}
macro_rules! order {
    ($f:path: $($k:tt $name:ident),*) => { $(order!(@$k $f, $name);)* };
    (@l $f:path, $name:ident) => { x87!($name, real, |a, r, i, _j| { *r = with_int($f, *a, i64::from(i as i32)) }); };
    (@$k:tt $f:path, $name:ident) => {
        const _: () = {
            type T = t!($k);
            #[no_mangle]
            pub unsafe extern "C" fn $name(n: c_int, x: T) -> T { with_int($f, x, i64::from(n)) }
        };
    };
}
macro_rules! int_out {
    ($f:path: $($k:tt $name:ident),*) => { $(int_out!(@$k $f, $name);)* };
    (@l $f:path, $name:ident) => { x87!($name, real, |a, r, i, _j| { let (y, k) = and_int($f, *a); *(i as *mut c_int) = k; *r = y }); };
    (@$k:tt $f:path, $name:ident) => {
        const _: () = {
            type T = t!($k);
            #[no_mangle]
            pub unsafe extern "C" fn $name(x: T, n: *mut c_int) -> T { let (y, k) = and_int($f, x); *n = k; y }
        };
    };
}
macro_rules! lgamma {
    ($f:path: $($k:tt $name:ident),*) => { $(lgamma!(@$k $f, $name);)* };
    (@l $f:path, $name:ident) => { x87!($name, real, |a, r, _i, _j| { let (y, k) = and_int($f, *a); signgam = k; *r = y }); };
    (@$k:tt $f:path, $name:ident) => {
        const _: () = {
            type T = t!($k);
            #[no_mangle]
            pub unsafe extern "C" fn $name(x: T) -> T { let (y, k) = and_int($f, x); signgam = k; y }
        };
    };
}
macro_rules! remquo {
    ($f:path: $($k:tt $name:ident),*) => { $(remquo!(@$k $f, $name);)* };
    (@l $f:path, $name:ident) => { x87!($name, real, |a, r, i, _j| { let (z, k) = flagged(X87::F, |c| $f(c, (*a).split(), (*a.add(1)).split())).0; *(i as *mut c_int) = k as c_int; *r = X87::join(z) }); };
    (@$k:tt $f:path, $name:ident) => {
        const _: () = {
            type T = t!($k);
            #[no_mangle]
            pub unsafe extern "C" fn $name(x: T, y: T, n: *mut c_int) -> T { let (z, k) = flagged(T::F, |c| $f(c, x.split(), y.split())).0; *n = k as c_int; T::join(z) }
        };
    };
}
macro_rules! modf {
    ($f:path: $($k:tt $name:ident),*) => { $(modf!(@$k $f, $name);)* };
    (@l $f:path, $name:ident) => { x87!($name, real, |a, r, i, _j| { let (y, w) = both($f, *a); *(i as *mut X87) = w; *r = y }); };
    (@$k:tt $f:path, $name:ident) => {
        const _: () = {
            type T = t!($k);
            #[no_mangle]
            pub unsafe extern "C" fn $name(x: T, whole: *mut T) -> T { let (y, w) = both($f, x); *whole = w; y }
        };
    };
}
macro_rules! sincos {
    ($f:path: $($k:tt $name:ident),*) => { $(sincos!(@$k $f, $name);)* };
    (@l $f:path, $name:ident) => { x87!($name, nothing, |a, _r, i, j| { (*(i as *mut X87), *(j as *mut X87)) = both($f, *a) }); };
    (@$k:tt $f:path, $name:ident) => {
        const _: () = {
            type T = t!($k);
            #[no_mangle]
            pub unsafe extern "C" fn $name(x: T, s: *mut T, k: *mut T) { (*s, *k) = both($f, x) }
        };
    };
}
macro_rules! payload {
    ($f:path: $($k:tt $name:ident),*) => { $(payload!(@$k $f, $name);)* };
    (@l $f:path, $name:ident) => { x87!($name, real, |_a, r, i, _j| { *r = one($f, *(i as *const X87)) }); };
    (@$k:tt $f:path, $name:ident) => {
        const _: () = {
            type T = t!($k);
            #[no_mangle]
            pub unsafe extern "C" fn $name(x: *const T) -> T { one($f, *x) }
        };
    };
}
macro_rules! order_of {
    ($f:path: $($k:tt $name:ident),*) => { $(
        #[no_mangle]
        pub unsafe extern "C" fn $name(x: *const t!($k), y: *const t!($k)) -> c_int {
            run(<t!($k)>::F, |c| $f(c, (*x).split(), (*y).split())) as c_int
        }
    )* };
}
macro_rules! canonicalize {
    ($f:path: $($k:tt $name:ident),*) => { $(
        #[no_mangle]
        pub unsafe extern "C" fn $name(to: *mut t!($k), x: *const t!($k)) -> c_int {
            if !canonical(x.cast(), size_of::<t!($k)>() == size_of::<X87>() && <t!($k)>::F.p == 64) {
                return 1;
            }
            *to = one($f, *x);
            0
        }
    )* };
}
unsafe fn store<T: Real>(to: *mut T, x: T, signaling: bool) -> c_int {
    let n = num::setpayload(&mut Ctx { f: T::F, mode: 0, flags: 0 }, x.split(), signaling);
    *to = T::join(n.unwrap_or(num::zero(false)));
    c_int::from(n.is_none())
}
macro_rules! set_payload {
    ($signaling:expr; $($k:tt $name:ident),*) => { $(set_payload!(@$k $signaling, $name);)* };
    (@l $s:expr, $name:ident) => { x87!($name, int, |a, _r, i, _j| i64::from(store(i as *mut X87, *a, $s))); };
    (@$k:tt $s:expr, $name:ident) => {
        #[no_mangle]
        pub unsafe extern "C" fn $name(to: *mut t!($k), x: t!($k)) -> c_int {
            store(to, x, $s)
        }
    };
}

/// Sums, products and so on of one format, rounded once to a smaller one.
fn narrow<S: Real, T: Real>(errno: bool, f: impl FnOnce(&mut Ctx, &dyn Fn(S) -> Num) -> Num) -> T {
    // A NaN keeps the top of its payload.
    let to = |x: S| {
        let n = x.split();
        if n.class == Class::Nan { Num { m: if S::F.p >= T::F.p { n.m >> (S::F.p - T::F.p) } else { n.m << (T::F.p - S::F.p) }, ..n } } else { n }
    };
    let (r, flags) = flagged(T::F, |c| f(c, &to));
    // Rounded towards zero, too big a result is the largest number, and no error.
    let flags = if r.class == Class::Inf { flags } else { flags & !num::OVER };
    if errno && flags & (num::INVALID | num::POLE | num::OVER | num::VANISHED) != 0 {
        fl::errno::set(if flags & num::INVALID != 0 { 33 } else { 34 });
    }
    T::join(r)
}
macro_rules! narrowing {
    ($shape:ident, $errno:literal, $($x:ident $n:tt),+) => {
        macro_rules! $shape {
            ($$f:path: l from q $$name:ident) => {
                to_x87!($$name, "rdi", |$($x: f128),+| narrow($errno, |c, to| $$f(c, $(to($x)),+)));
            };
            ($$f:path: $$to:tt from l $$name:ident) => {
                x87!($$name, $$to, |a, _r, _i, _j| narrow($errno, |c, to| $$f(c, $(to(*a.add($n))),+)));
            };
            ($$f:path: $$to:tt from $$from:tt $$name:ident) => {
                #[no_mangle]
                pub extern "C" fn $$name($($x: t!($$from)),+) -> t!($$to) {
                    narrow($errno, |c, to| $$f(c, $(to($x)),+))
                }
            };
        }
    };
}
narrowing!(narrow1, true, x 0);
narrowing!(narrow2, true, x 0, y 1);
narrowing!(narrow3, false, x 0, y 1, z 2);

/// The sign of Γ(x) from the last lgamma.
#[no_mangle]
pub static mut signgam: c_int = 0;

/// Is a long double in one of the encodings the 387 makes? (Any other format always is.)
unsafe fn canonical(x: *const X87, long: bool) -> bool {
    if !long {
        return true;
    }
    let (m, e) = ((*x).m, (*x).se & 0x7fff);
    m >> 63 == u64::from(e != 0) || e == 0 && m >> 63 == 1
}
x87!(__iscanonicall, int, |a, _r, _i, _j| i64::from(canonical(a, true)));

unsafe fn quiet_nan<T: Real>(s: *const u8) -> T {
    let q = 1 << (T::F.p - 2);
    T::join(Num { neg: false, class: Class::Nan, m: q | flt::tag_value(fl::mem::cstr(s)) & (q - 1), e: 0 })
}
to_x87!(nanl, "rsi", |s: *const u8| quiet_nan(s));
#[no_mangle]
pub unsafe extern "C" fn nanf128(s: *const u8) -> f128 {
    quiet_nan(s)
}
#[no_mangle]
pub unsafe extern "C" fn nan(s: *const u8) -> f64 {
    quiet_nan(s)
}
#[no_mangle]
pub unsafe extern "C" fn nanf(s: *const u8) -> f32 {
    quiet_nan(s)
}

/// femode_t: the control word and MXCSR.
#[no_mangle]
pub unsafe extern "C" fn fegetmode(m: *mut [u32; 2]) -> c_int {
    *m = [u32::from(super::math::get_cw()), super::math::get_mxcsr()];
    0
}
#[no_mangle]
pub unsafe extern "C" fn fesetmode(m: *const [u32; 2]) -> c_int {
    // FE_DFL_MODE is (femode_t *) -1.
    let [cw, mx] = if m as usize == usize::MAX { [0x37f, 0x1f80] } else { *m };
    super::math::set_cw(cw as u16);
    super::math::set_mxcsr(super::math::get_mxcsr() & 0x3f | mx & !0x3f);
    0
}
#[no_mangle]
pub unsafe extern "C" fn fesetexcept(e: c_int) -> c_int {
    super::math::set_mxcsr(super::math::get_mxcsr() | (e & 0x3f) as u32);
    0
}
#[no_mangle]
pub unsafe extern "C" fn fetestexceptflag(f: *const u16, e: c_int) -> c_int {
    c_int::from(*f) & e & 0x3f
}

canonicalize!(num::canonicalize: d canonicalize, f canonicalizef, l canonicalizel, q canonicalizef128);
complex!(num::cacos: d cacos, f cacosf, l cacosl, q cacosf128);
complex!(num::cacosh: d cacosh, f cacoshf, l cacoshl, q cacoshf128);
complex!(num::casin: d casin, f casinf, l casinl, q casinf128);
complex!(num::casinh: d casinh, f casinhf, l casinhl, q casinhf128);
complex!(num::catan: d catan, f catanf, l catanl, q catanf128);
complex!(num::catanh: d catanh, f catanhf, l catanhl, q catanhf128);
complex!(num::ccos: d ccos, f ccosf, l ccosl, q ccosf128);
complex!(num::ccosh: d ccosh, f ccoshf, l ccoshl, q ccoshf128);
complex!(num::cexp: d cexp, f cexpf, l cexpl, q cexpf128);
complex!(num::clog: d clog, f clogf, l clogl, q clogf128);
complex!(num::clog10: d clog10, f clog10f, l clog10l, d __clog10, f __clog10f, l __clog10l, q clog10f128);
complex!(num::conj: d conj, f conjf, l conjl, q conjf128);
complex!(num::cproj: d cproj, f cprojf, l cprojl, q cprojf128);
complex!(num::csin: d csin, f csinf, l csinl, q csinf128);
complex!(num::csinh: d csinh, f csinhf, l csinhl, q csinhf128);
complex!(num::csqrt: d csqrt, f csqrtf, l csqrtl, q csqrtf128);
complex!(num::ctan: d ctan, f ctanf, l ctanl, q ctanf128);
complex!(num::ctanh: d ctanh, f ctanhf, l ctanhl, q ctanhf128);
cpow!(num::cpow: d cpow, f cpowf, l cpowl, q cpowf128);
fromfp!(num::fromfp: d fromfp, f fromfpf, l fromfpl, q fromfpf128);
fromfp!(num::fromfpx: d fromfpx, f fromfpxf, l fromfpxl, q fromfpxf128);
fromfp!(num::ufromfp: d ufromfp, f ufromfpf, l ufromfpl, q ufromfpf128);
fromfp!(num::ufromfpx: d ufromfpx, f ufromfpxf, l ufromfpxl, q ufromfpxf128);
kind!(num::finite: d finite, f finitef, l finitel, d __finite, f __finitef, l __finitel, q __finitef128);
kind!(num::fpclassify: d __fpclassify, f __fpclassifyf, l __fpclassifyl, q __fpclassifyf128);
int!(num::ilogb: d ilogb, f ilogbf, l ilogbl, q ilogbf128);
kind!(num::isinf: d isinf, f isinff, l isinfl, d __isinf, f __isinff, l __isinfl, q __isinff128);
kind!(num::isnan: d isnan, f isnanf, l isnanl, d __isnan, f __isnanf, l __isnanl, q __isnanf128);
kind!(num::issignaling: d __issignaling, f __issignalingf, l __issignalingl, q __issignalingf128);
kind!(num::signbit: d __signbit, f __signbitf, l __signbitl, q __signbitf128);
int2!(num::iseqsig: d __iseqsig, f __iseqsigf, l __iseqsigl, q __iseqsigf128);
int_out!(num::frexp: q frexpf128);
int_out!(num::lgamma: d lgamma_r, f lgammaf_r, l lgammal_r, q lgammaf128_r);
lgamma!(num::lgamma: d gamma, f gammaf, l gammal, d lgamma, f lgammaf, l lgammal, q lgammaf128);
long!(num::llogb: d llogb, f llogbf, l llogbl, q llogbf128);
long!(num::lrint: l lrintl, l llrintl, q lrintf128, q llrintf128);
long!(num::lround: l lroundl, l llroundl, q lroundf128, q llroundf128);
modf!(num::modf: l modfl, q modff128);
one!(num::acos: l acosl, q acosf128);
one!(num::acosh: l acoshl, q acoshf128);
one!(num::asin: l asinl, q asinf128);
one!(num::asinh: l asinhl, q asinhf128);
one!(num::atan: l atanl, q atanf128);
one!(num::atanh: l atanhl, q atanhf128);
one!(num::cbrt: l cbrtl, q cbrtf128);
one!(num::ceil: q ceilf128);
one!(num::cos: l cosl, q cosf128);
one!(num::cosh: l coshl, q coshf128);
one!(num::erf: d erf, f erff, l erfl, q erff128);
one!(num::erfc: d erfc, f erfcf, l erfcl, q erfcf128);
one!(num::exp: l expl, q expf128);
one!(num::exp10: l exp10l, q exp10f128);
one!(num::exp2: l exp2l, q exp2f128);
one!(num::expm1: l expm1l, q expm1f128);
one!(num::fabs: q fabsf128);
one!(num::floor: q floorf128);
one!(num::j0: d j0, f j0f, l j0l, q j0f128);
one!(num::j1: d j1, f j1f, l j1l, q j1f128);
one!(num::log: l logl, q logf128);
one!(num::log10: l log10l, q log10f128);
one!(num::log1p: l log1pl, q log1pf128);
one!(num::log2: l log2l, q log2f128);
one!(num::logb: f logbf, l logbl, q logbf128);
one!(num::nearbyint: l nearbyintl, q nearbyintf128);
one!(num::nextdown: d nextdown, f nextdownf, l nextdownl, q nextdownf128);
one!(num::nextup: d nextup, f nextupf, l nextupl, q nextupf128);
one!(num::rint: q rintf128);
one!(num::round: l roundl, q roundf128);
one!(num::roundeven: d roundeven, f roundevenf, l roundevenl, q roundevenf128);
one!(num::significand: d significand, f significandf, l significandl);
one!(num::sin: l sinl, q sinf128);
one!(num::sinh: l sinhl, q sinhf128);
one!(num::sqrt: q sqrtf128);
one!(num::tan: l tanl, q tanf128);
one!(num::tanh: l tanhl, q tanhf128);
one!(num::tgamma: d tgamma, f tgammaf, l tgammal, q tgammaf128);
one!(num::trunc: q truncf128);
one!(num::y0: d y0, f y0f, l y0l, q y0f128);
one!(num::y1: d y1, f y1f, l y1l, q y1f128);
order!(num::jn: d jn, f jnf, l jnl, q jnf128);
order!(num::yn: d yn, f ynf, l ynl, q ynf128);
order_of!(num::totalorder: d totalorder, f totalorderf, l totalorderl, q totalorderf128);
order_of!(num::totalordermag: d totalordermag, f totalordermagf, l totalordermagl, q totalordermagf128);
part!(num::cabs: d cabs, f cabsf, l cabsl, q cabsf128);
part!(num::carg: d carg, f cargf, l cargl, q cargf128);
part!(num::cimag: d cimag, f cimagf, l cimagl, q cimagf128);
part!(num::creal: d creal, f crealf, l creall, q crealf128);
payload!(num::getpayload: d getpayload, f getpayloadf, l getpayloadl, q getpayloadf128);
remquo!(num::remquo: d remquo, f remquof, l remquol, q remquof128);
scale_int!(num::scalbn: l ldexpl, l scalbnl, q ldexpf128, q scalbnf128);
scale_long!(num::scalbn: f scalblnf, l scalblnl, q scalblnf128);
set_payload!(false; d setpayload, f setpayloadf, l setpayloadl, q setpayloadf128);
set_payload!(true; d setpayloadsig, f setpayloadsigf, l setpayloadsigl, q setpayloadsigf128);
sincos!(num::sincos: l sincosl, q sincosf128);
three!(num::fma: l fmal, q fmaf128);
two!(num::atan2: l atan2l, q atan2f128);
two!(num::copysign: l copysignl, q copysignf128);
two!(num::fdim: f fdimf, l fdiml, q fdimf128);
two!(num::fmax: l fmaxl, q fmaxf128);
two!(num::fmaximum: d fmaximum, f fmaximumf, l fmaximuml, q fmaximumf128);
two!(num::fmaximum_mag: d fmaximum_mag, f fmaximum_magf, l fmaximum_magl, q fmaximum_magf128);
two!(num::fmaximum_mag_num: d fmaximum_mag_num, f fmaximum_mag_numf, l fmaximum_mag_numl, q fmaximum_mag_numf128);
two!(num::fmaximum_num: d fmaximum_num, f fmaximum_numf, l fmaximum_numl, q fmaximum_numf128);
two!(num::fmaxmag: d fmaxmag, f fmaxmagf, l fmaxmagl, q fmaxmagf128);
two!(num::fmin: l fminl, q fminf128);
two!(num::fminimum: d fminimum, f fminimumf, l fminimuml, q fminimumf128);
two!(num::fminimum_mag: d fminimum_mag, f fminimum_magf, l fminimum_magl, q fminimum_magf128);
two!(num::fminimum_mag_num: d fminimum_mag_num, f fminimum_mag_numf, l fminimum_mag_numl, q fminimum_mag_numf128);
two!(num::fminimum_num: d fminimum_num, f fminimum_numf, l fminimum_numl, q fminimum_numf128);
two!(num::fminmag: d fminmag, f fminmagf, l fminmagl, q fminmagf128);
two!(num::fmod: l fmodl, q fmodf128);
two!(num::hypot: l hypotl, q hypotf128);
two!(num::nextafter: l nextafterl, l nexttowardl, q nextafterf128);
two!(num::pow: l powl, q powf128);
two!(num::remainder: l dreml, l remainderl, q remainderf128);
two!(num::scalb: d scalb, f scalbf, l scalbl);
narrow2!(num::add: f from d fadd);
narrow2!(num::add: d from l daddl);
narrow2!(num::add: f from l faddl);
narrow2!(num::add: f from q f32addf128);
narrow2!(num::add: d from d f32xaddf64);
narrow2!(num::add: d from q f64addf128);
narrow2!(num::add: l from q f64xaddf128);
narrow2!(num::div: f from d fdiv);
narrow2!(num::div: d from l ddivl);
narrow2!(num::div: f from l fdivl);
narrow2!(num::div: f from q f32divf128);
narrow2!(num::div: d from d f32xdivf64);
narrow2!(num::div: d from q f64divf128);
narrow2!(num::div: l from q f64xdivf128);
narrow3!(num::fma: f from d ffma);
narrow3!(num::fma: d from l dfmal);
narrow3!(num::fma: f from l ffmal);
narrow3!(num::fma: f from q f32fmaf128);
narrow3!(num::fma: d from q f64fmaf128);
narrow3!(num::fma: l from q f64xfmaf128);
narrow2!(num::mul: f from d fmul);
narrow2!(num::mul: d from l dmull);
narrow2!(num::mul: f from l fmull);
narrow2!(num::mul: f from q f32mulf128);
narrow2!(num::mul: d from d f32xmulf64);
narrow2!(num::mul: d from q f64mulf128);
narrow2!(num::mul: l from q f64xmulf128);
narrow2!(num::sub: f from d fsub);
narrow2!(num::sub: d from l dsubl);
narrow2!(num::sub: f from l fsubl);
narrow2!(num::sub: f from q f32subf128);
narrow2!(num::sub: d from d f32xsubf64);
narrow2!(num::sub: d from q f64subf128);
narrow2!(num::sub: l from q f64xsubf128);
narrow1!(num::sqrt: f from d fsqrt);
narrow1!(num::sqrt: d from l dsqrtl);
narrow1!(num::sqrt: f from l fsqrtl);
narrow1!(num::sqrt: f from q f32sqrtf128);
narrow1!(num::sqrt: d from q f64sqrtf128);
narrow1!(num::sqrt: l from q f64xsqrtf128);

// --- float and double functions from `math`, with errno --------------------------------------------

use super::math;

/// Set errno as the result calls for: no value for numbers given, an infinity out of finite
/// numbers, or nothing left of a value that is not zero.
fn check(r: f64, nan: bool, finite: bool, nonzero: bool) -> f64 {
    if r.is_nan() {
        if !nan {
            fl::errno::set(33);
        }
    } else if finite && (r.is_infinite() || nonzero && r == 0.0) {
        fl::errno::set(34);
    }
    r
}
macro_rules! checked {
    ($($name:ident $namef:ident $f:path, $nonzero:literal;)*) => { $(
        #[no_mangle]
        pub extern "C" fn $name(x: f64) -> f64 {
            check($f(x), x.is_nan(), x.is_finite(), $nonzero)
        }
        #[no_mangle]
        pub extern "C" fn $namef(x: f32) -> f32 {
            check(($f(f64::from(x)) as f32).into(), x.is_nan(), x.is_finite(), $nonzero) as f32
        }
    )* };
}
checked! {
    sin sinf math::sin, false;
    cos cosf math::cos, false;
    tan tanf math::tan_, false;
    asin asinf math::asin_, false;
    acos acosf math::acos_, false;
    acosh acoshf math::acosh, false;
    atanh atanhf math::atanh, false;
    sinh sinhf math::sinh, false;
    cosh coshf math::cosh, false;
    exp expf math::exp, true;
    exp2 exp2f math::exp2_, true;
    exp10 exp10f math::exp10, true;
    expm1 expm1f math::expm1_, false;
    log logf math::log, false;
    log2 log2f math::log2_, false;
    log10 log10f math::log10_, false;
    log1p log1pf math::log1p_, false;
}
macro_rules! checked2 {
    ($($name:ident $t:ty, |$x:ident, $y:ident| $f:expr, $nonzero:expr;)*) => { $(
        #[no_mangle]
        pub extern "C" fn $name($x: $t, $y: $t) -> $t {
            check(f64::from($f), $x.is_nan() || $y.is_nan(), $x.is_finite() && $y.is_finite(), $nonzero) as $t
        }
    )* };
}
checked2! {
    pow f64, |x, y| math::pow(x, y), x != 0.0;
    powf f32, |x, y| math::powf(x, y), x != 0.0;
    atan2 f64, |y, x| math::atan2(y, x), y != 0.0;
    atan2f f32, |y, x| math::atan2f(y, x), y != 0.0;
    hypot f64, |x, y| math::hypot(x, y), false;
    hypotf f32, |x, y| math::hypotf(x, y), false;
    fmod f64, |x, y| math::fmod(x, y), false;
    fmodf f32, |x, y| math::fmodf(x, y), false;
    remainder f64, |x, y| math::remainder(x, y), false;
    remainderf f32, |x, y| math::remainderf(x, y), false;
    drem f64, |x, y| math::remainder(x, y), false;
}
macro_rules! checked_scale {
    ($($name:ident $t:ty, $n:ty, $f:path;)*) => { $(
        #[no_mangle]
        pub extern "C" fn $name(x: $t, n: $n) -> $t {
            check(f64::from($f(x, n)), x.is_nan(), x.is_finite(), x != 0.0) as $t
        }
    )* };
}
checked_scale! {
    ldexp f64, c_int, math::ldexp;
    ldexpf f32, c_int, math::ldexpf;
    scalbn f64, c_int, math::scalbn;
    scalbnf f32, c_int, math::scalbnf;
    scalbln f64, i64, math::scalbln;
}
#[no_mangle]
pub extern "C" fn sqrt(x: f64) -> f64 {
    let r = math::sqrt(x);
    if r.is_nan() && !x.is_nan() {
        fl::errno::set(33);
    }
    r
}
#[no_mangle]
pub extern "C" fn sqrtf(x: f32) -> f32 {
    let r = math::sqrtf(x);
    if r.is_nan() && !x.is_nan() {
        fl::errno::set(33);
    }
    r
}
x87!(sqrtl, real, |a, r, _i, _j| {
    // SAFETY: loads and stores one long double each.
    core::arch::asm!("fld tbyte ptr [{a}]", "fsqrt", "fstp tbyte ptr [{r}]", a = in(reg) a, r = in(reg) r, out("st(0)") _, out("st(1)") _, out("st(2)") _, out("st(3)") _, out("st(4)") _, out("st(5)") _, out("st(6)") _, out("st(7)") _, options(nostack));
    let nan = |x: X87| x.se & 0x7fff == 0x7fff && x.m << 1 != 0;
    if nan(*r) && !nan(*a) {
        fl::errno::set(33);
    }
});
#[no_mangle]
pub unsafe extern "C" fn sincos(x: f64, s: *mut f64, c: *mut f64) {
    (*s, *c) = (sin(x), cos(x));
}
#[no_mangle]
pub unsafe extern "C" fn sincosf(x: f32, s: *mut f32, c: *mut f32) {
    (*s, *c) = (sinf(x), cosf(x));
}
/// fmaf without the FMA instruction.
pub fn soft_fmaf(a: f32, b: f32, c: f32) -> f32 {
    three(num::fma, a, b, c)
}

// --- text ----------------------------------------------------------------------------------------------

/// The value of a number read by `flt::read`, with errno and flags.
pub fn parse<T: Real>(t: &Text, neg: bool) -> T {
    let (n, flags) = flagged(T::F, |c| flt::to_num(t, neg, c));
    // Inexact subnormal results count as underflow here.
    if flags & (num::OVER | num::UNDER) != 0 {
        fl::errno::set(34);
    }
    T::join(n)
}
/// strtod for any format, from bytes that end with a NUL.
pub unsafe fn strto<T: Real>(s: *const u8, end: *mut *mut u8) -> T {
    let (v, used) = strto_bytes(fl::mem::cstr(s));
    if !end.is_null() {
        *end = s.add(used).cast_mut();
    }
    v
}
/// The same from a slice; also says how many characters it took.
pub fn strto_bytes<T: Real>(s: &[u8]) -> (T, usize) {
    match flt::read(s) {
        Some((t, neg, used)) => (parse(&t, neg), used),
        None => (T::join(num::zero(false)), 0),
    }
}
macro_rules! strto {
    ($($name:ident $t:ty;)*) => { $(
        #[no_mangle]
        pub unsafe extern "C" fn $name(s: *const u8, end: *mut *mut u8) -> $t {
            strto(s, end)
        }
    )* };
}
// The locale (or "group digits" flag) some of these take as a third argument changes nothing.
strto! {
    strtof f32; strtof_l f32; __strtof_l f32; __strtof_internal f32;
    strtod f64; strtod_l f64; __strtod_l f64; __strtod_internal f64;
    strtof128 f128; strtof128_l f128; __strtof128_internal f128;
}
macro_rules! strto_long {
    ($($name:ident)*) => { $(x87!($name, real, |_a, r, i, j| *r = strto(i as *const u8, j as *mut *mut u8));)* };
}
strto_long!(strtold strtold_l __strtold_l __strtold_internal);
#[no_mangle]
pub unsafe extern "C" fn atof(s: *const u8) -> f64 {
    strto(s, core::ptr::null_mut())
}

/// strfromd and its like: printf with one conversion for one number.
unsafe fn strfrom<T: Real>(b: *mut u8, n: usize, fmt: *const u8, x: T) -> c_int {
    super::printf::strfrom(b, n, fmt, x.split(), T::F)
}
#[no_mangle]
pub unsafe extern "C" fn strfromf(b: *mut u8, n: usize, fmt: *const u8, x: f32) -> c_int {
    strfrom(b, n, fmt, x)
}
#[no_mangle]
pub unsafe extern "C" fn strfromd(b: *mut u8, n: usize, fmt: *const u8, x: f64) -> c_int {
    strfrom(b, n, fmt, x)
}
#[no_mangle]
pub unsafe extern "C" fn strfromf128(b: *mut u8, n: usize, fmt: *const u8, x: f128) -> c_int {
    strfrom(b, n, fmt, x)
}
// The long double is on the stack; the third argument is in rdx, which x87! overwrites.
#[unsafe(naked)]
#[no_mangle]
unsafe extern "C" fn strfroml() {
    unsafe extern "C" fn body(b: *mut u8, n: usize, fmt: *const u8, x: *const X87) -> c_int {
        strfrom(b, n, fmt, *x)
    }
    core::arch::naked_asm!("lea rcx, [rsp + 8]", "jmp {f}", f = sym body);
}

/// A long double rounded to a double.
pub fn to_double(x: X87) -> f64 {
    narrow(false, |c, to| num::add(c, to(x), num::zero(x.split().neg)))
}

/// A function without errno, for libmvec.
pub fn quietly<T: Real>(f: fn(&mut Ctx, Num) -> Num, x: T) -> T {
    T::join(flagged(T::F, |c| f(c, x.split())).0)
}
