//! The math functions on numbers taken apart, for any floating-point format: the special cases of
//! C's annexes F and G here, the values from `big`.

use super::big::{self, Big, ONE};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Class {
    Zero,
    Finite,
    Inf,
    Nan,
}
use Class::*;

/// Finite: m × 2^e, with all the bits the format has unless it is subnormal. NaN: m is the
/// fraction, whose top bit says "quiet".
#[derive(Clone, Copy, Debug)]
pub struct Num {
    pub neg: bool,
    pub class: Class,
    pub m: u128,
    pub e: i32,
}

/// Bits of the significand, the exponent of the smallest subnormal, and the first power of two
/// that is too big.
#[derive(Clone, Copy)]
pub struct Fmt {
    pub p: i32,
    pub low: i32,
    pub max: i32,
}
pub static F32: Fmt = Fmt { p: 24, low: -149, max: 128 };
pub static F64: Fmt = Fmt { p: 53, low: -1074, max: 1024 };
pub static X80: Fmt = Fmt { p: 64, low: -16445, max: 16384 };
pub static F128: Fmt = Fmt { p: 113, low: -16494, max: 16384 };

pub const INVALID: u16 = 1; // and errno EDOM
pub const POLE: u16 = 2; // and errno ERANGE
pub const OVER: u16 = 4; // and errno ERANGE
pub const UNDER: u16 = 8; // the flag; errno is only set when nothing is left:
pub const VANISHED: u16 = 16; // errno ERANGE
pub const QUIET_INVALID: u16 = 32; // the flag, not errno
pub const QUIET_POLE: u16 = 64;
pub const QUIET_OVER: u16 = 128;
pub const INEXACT: u16 = 256;
/// errno ERANGE even from a complex function.
pub const INNER: u16 = 512;

/// The format of the result, the rounding mode (0 nearest, 1 down, 2 up, 3 to zero) and what
/// went wrong.
pub struct Ctx {
    pub f: &'static Fmt,
    pub mode: u8,
    pub flags: u16,
}

pub fn zero(neg: bool) -> Num {
    Num { neg, class: Zero, m: 0, e: 0 }
}
pub fn inf(neg: bool) -> Num {
    Num { neg, class: Inf, m: 0, e: 0 }
}
fn big_of(x: Num) -> Big {
    Big::new(x.neg, x.m, i64::from(x.e))
}
impl Num {
    fn is_nan(self) -> bool {
        self.class == Nan
    }
    fn finite(self) -> bool {
        matches!(self.class, Zero | Finite)
    }
    fn is_zero(self) -> bool {
        self.class == Zero
    }
    fn is_inf(self) -> bool {
        self.class == Inf
    }
    fn neg(self) -> Num {
        Num { neg: !self.neg, ..self }
    }
    fn abs(self) -> Num {
        Num { neg: false, ..self }
    }
    fn with_sign(self, neg: bool) -> Num {
        Num { neg, ..self }
    }
    /// The exponent of the top bit.
    fn top(self) -> i32 {
        self.e + 127 - self.m.leading_zeros() as i32
    }
    fn whole(self) -> bool {
        self.finite() && (self.is_zero() || self.e >= 0 || self.m.trailing_zeros() as i32 >= -self.e)
    }
    fn odd(self) -> bool {
        self.class == Finite && self.whole() && self.e <= 0 && self.m >> -self.e & 1 == 1
    }
}
/// Compare as numbers (neither is a NaN).
fn cmp(a: Num, b: Num) -> core::cmp::Ordering {
    let key = |x: Num| match x.class {
        Zero => 0,
        Inf => i64::from(i32::MAX),
        _ => i64::from(x.top()) + (1 << 20),
    };
    let mag = |a: Num, b: Num| {
        key(a).cmp(&key(b)).then_with(|| if a.class == Finite && b.class == Finite { (a.m << a.m.leading_zeros()).cmp(&(b.m << b.m.leading_zeros())) } else { core::cmp::Ordering::Equal })
    };
    if a.is_zero() && b.is_zero() {
        return core::cmp::Ordering::Equal;
    }
    match (a.neg && !a.is_zero(), b.neg && !b.is_zero()) {
        (false, false) => mag(a, b),
        (true, true) => mag(b, a),
        (true, false) => core::cmp::Ordering::Less,
        (false, true) => core::cmp::Ordering::Greater,
    }
}
fn less(a: Num, b: Num) -> bool {
    cmp(a, b).is_lt()
}
fn same(a: Num, b: Num) -> bool {
    cmp(a, b).is_eq()
}
fn num_two(f: &Fmt) -> Num {
    Num { e: 2 - f.p, ..one(f) }
}
fn one(f: &Fmt) -> Num {
    Num { neg: false, class: Finite, m: 1 << (f.p - 1), e: 1 - f.p }
}

impl Ctx {
    pub fn nan(&self) -> Num {
        Num { neg: false, class: Nan, m: 1 << (self.f.p - 2), e: 0 }
    }
    fn invalid(&mut self) -> Num {
        self.flags |= INVALID;
        self.nan().neg()
    }
    fn pole(&mut self, neg: bool) -> Num {
        self.flags |= POLE;
        inf(neg)
    }
    /// The first NaN among the arguments, made quiet. A signaling one is an invalid operation.
    fn quiet(&mut self, xs: &[Num]) -> Option<Num> {
        let q = 1 << (self.f.p - 2);
        if xs.iter().any(|x| x.is_nan() && x.m & q == 0) {
            self.flags |= QUIET_INVALID;
        }
        xs.iter().find(|x| x.is_nan()).map(|x| Num { m: x.m | q, ..*x })
    }
    /// Round to the format.
    pub fn pack(&mut self, x: Big) -> Num {
        let f = self.f;
        let x = x.snap();
        if x.is_zero() {
            return zero(x.neg);
        }
        let last = (x.exp - i64::from(f.p)).max(i64::from(f.low));
        let up = match self.mode {
            0 => None,
            1 => Some(x.neg),
            2 => Some(!x.neg),
            _ => Some(false),
        };
        let (mut m, exact) = x.cut(last, up);
        let mut e = last;
        if m >> f.p != 0 {
            m >>= 1;
            e += 1;
        }
        if !exact {
            self.flags |= INEXACT;
            if x.exp <= i64::from(f.low + f.p - 1) {
                self.flags |= UNDER;
            }
        }
        if e + i64::from(f.p) > i64::from(f.max) && m >> (f.p - 1) != 0 {
            self.flags |= OVER | INEXACT;
            return if up == Some(false) { self.largest(x.neg) } else { inf(x.neg) };
        }
        if m == 0 {
            self.flags |= VANISHED;
            return zero(x.neg);
        }
        Num { neg: x.neg, class: Finite, m, e: e as i32 }
    }
    fn largest(&self, neg: bool) -> Num {
        Num { neg, class: Finite, m: (1 << self.f.p) - 1, e: self.f.max - self.f.p }
    }
    fn int(&mut self, n: i64) -> Num {
        self.pack(Big::int(n))
    }
    fn pi(&mut self, over: i64, neg: bool) -> Num {
        let p = big::pi().div(Big::int(over));
        self.pack(Big { neg, ..p })
    }
    /// A function that keeps zeros and infinities as they are.
    fn plain(&mut self, x: Num, f: fn(Big) -> Big) -> Num {
        if let Some(n) = self.quiet(&[x]) {
            return n;
        }
        if x.class == Finite { self.pack(f(big_of(x))) } else { x }
    }
}

// --- one argument ------------------------------------------------------------------------------

macro_rules! after_nan {
    ($c:ident, $($x:ident),+) => {
        if let Some(n) = $c.quiet(&[$($x),+]) {
            return n;
        }
    };
}

pub fn sin(c: &mut Ctx, x: Num) -> Num {
    if x.is_inf() { c.invalid() } else { c.plain(x, big::sin) }
}
pub fn cos(c: &mut Ctx, x: Num) -> Num {
    after_nan!(c, x);
    if x.is_inf() { c.invalid() } else { c.pack(big::cos(big_of(x))) }
}
pub fn tan(c: &mut Ctx, x: Num) -> Num {
    if x.is_inf() { c.invalid() } else { c.plain(x, big::tan) }
}
pub fn asin(c: &mut Ctx, x: Num) -> Num {
    after_nan!(c, x);
    if less(one(c.f), x.abs()) { c.invalid() } else { c.plain(x, big::asin) }
}
pub fn acos(c: &mut Ctx, x: Num) -> Num {
    after_nan!(c, x);
    if less(one(c.f), x.abs()) { c.invalid() } else { c.pack(big::acos(big_of(x))) }
}
pub fn atan(c: &mut Ctx, x: Num) -> Num {
    if x.is_inf() { c.pi(2, x.neg) } else { c.plain(x, big::atan) }
}
pub fn sinh(c: &mut Ctx, x: Num) -> Num {
    c.plain(x, big::sinh)
}
pub fn cosh(c: &mut Ctx, x: Num) -> Num {
    after_nan!(c, x);
    if x.is_inf() { inf(false) } else { c.pack(big::cosh(big_of(x))) }
}
pub fn tanh(c: &mut Ctx, x: Num) -> Num {
    if x.is_inf() { one(c.f).with_sign(x.neg) } else { c.plain(x, big::tanh) }
}
pub fn asinh(c: &mut Ctx, x: Num) -> Num {
    c.plain(x, big::asinh)
}
pub fn acosh(c: &mut Ctx, x: Num) -> Num {
    after_nan!(c, x);
    if less(x, one(c.f)) {
        return c.invalid();
    }
    if same(x, one(c.f)) { zero(false) } else { c.plain(x, big::acosh) }
}
pub fn atanh(c: &mut Ctx, x: Num) -> Num {
    after_nan!(c, x);
    match cmp(x.abs(), one(c.f)) {
        core::cmp::Ordering::Greater => c.invalid(),
        core::cmp::Ordering::Equal => c.pole(x.neg),
        _ => c.plain(x, big::atanh),
    }
}
fn power(c: &mut Ctx, x: Num, f: fn(Big) -> Big) -> Num {
    after_nan!(c, x);
    match x.class {
        Inf => if x.neg { zero(false) } else { x },
        Zero => one(c.f),
        _ => {
            // Beyond any format, and more than the engine's own exponent takes.
            let r = f(if x.top() > 30 { Big::int(1 << 31).scale(0).mul(Big::int(if x.neg { -1 } else { 1 })) } else { big_of(x) });
            let r = if r.is_zero() { ONE.scale(-100_000) } else { r };
            c.pack(r)
        }
    }
}
pub fn exp(c: &mut Ctx, x: Num) -> Num {
    power(c, x, big::exp)
}
pub fn exp2(c: &mut Ctx, x: Num) -> Num {
    power(c, x, big::exp2)
}
pub fn exp10(c: &mut Ctx, x: Num) -> Num {
    power(c, x, big::exp10)
}
pub fn expm1(c: &mut Ctx, x: Num) -> Num {
    if x.is_inf() && x.neg {
        return one(c.f).neg();
    }
    if x.class == Finite && x.neg && x.top() > 8 {
        return c.pack(ONE.scale(-500).sub(ONE));
    }
    if x.class == Finite && x.top() > 30 { c.pack(ONE.scale(1 << 40)) } else { c.plain(x, big::expm1) }
}
fn logarithm(c: &mut Ctx, x: Num, f: fn(Big) -> Big) -> Num {
    after_nan!(c, x);
    if x.is_zero() {
        return c.pole(true);
    }
    if x.neg { c.invalid() } else { c.plain(x, f) }
}
pub fn log(c: &mut Ctx, x: Num) -> Num {
    logarithm(c, x, big::log)
}
pub fn log2(c: &mut Ctx, x: Num) -> Num {
    logarithm(c, x, big::log2)
}
pub fn log10(c: &mut Ctx, x: Num) -> Num {
    logarithm(c, x, big::log10)
}
pub fn log1p(c: &mut Ctx, x: Num) -> Num {
    after_nan!(c, x);
    match cmp(x, one(c.f).neg()) {
        core::cmp::Ordering::Less => c.invalid(),
        core::cmp::Ordering::Equal => c.pole(true),
        _ => c.plain(x, big::log1p),
    }
}
pub fn cbrt(c: &mut Ctx, x: Num) -> Num {
    c.plain(x, big::cbrt)
}
pub fn sqrt(c: &mut Ctx, x: Num) -> Num {
    after_nan!(c, x);
    if x.neg && !x.is_zero() { c.invalid() } else { c.plain(x, |x| x.sqrt()) }
}
pub fn erf(c: &mut Ctx, x: Num) -> Num {
    if x.is_inf() || x.class == Finite && x.top() > 8 {
        let near = if x.is_inf() { ONE } else { ONE.sub(ONE.scale(-300)) };
        return c.pack(Big { neg: x.neg, ..near });
    }
    c.plain(x, big::erf)
}
pub fn erfc(c: &mut Ctx, x: Num) -> Num {
    after_nan!(c, x);
    if x.is_inf() {
        return if x.neg { c.int(2) } else { zero(false) };
    }
    if x.class == Finite && x.top() > 8 {
        return c.pack(if x.neg { Big::int(2) } else { ONE.scale(-100_000) });
    }
    c.pack(big::erfc(big_of(x)))
}
pub fn tgamma(c: &mut Ctx, x: Num) -> Num {
    after_nan!(c, x);
    if x.is_zero() {
        return c.pole(x.neg);
    }
    if x.is_inf() && !x.neg {
        return x;
    }
    if x.neg && (x.is_inf() || x.whole()) {
        return c.invalid();
    }
    if x.top() > 14 {
        // Far too big, or far too small: only the sign is left to find.
        let odd = x.neg && x.e < 0 && x.m >> -x.e & 1 == 0;
        let r = ONE.scale(if x.neg { -100_000 } else { 100_000 });
        return c.pack(Big { neg: odd, ..r });
    }
    c.pack(big::gamma(big_of(x)))
}
/// log |Γ(x)| and the sign of Γ(x).
pub fn lgamma(c: &mut Ctx, x: Num) -> (Num, i64) {
    if let Some(n) = c.quiet(&[x]) {
        return (n, 1);
    }
    if x.is_inf() {
        return (inf(false), 1);
    }
    if same(x, one(c.f)) || same(x, num_two(c.f)) {
        return (zero(false), 1);
    }
    if x.is_zero() || x.neg && x.whole() {
        return (c.pole(false), if x.is_zero() && x.neg { -1 } else { 1 });
    }
    let b = big_of(x);
    if x.top() < -200 {
        return (c.pack(big::log(b.abs()).neg()), if x.neg { -1 } else { 1 });
    }
    let (y, neg) = big::log_abs_gamma(b);
    (c.pack(y), if neg { -1 } else { 1 })
}
fn bessel(c: &mut Ctx, n: i64, x: Num, second: bool) -> Num {
    after_nan!(c, x);
    // J(-n) = (-1)^n J(n), and the same for Y.
    let flip = n < 0 && n & 1 == 1;
    let odd_below = flip;
    let n = n.abs();
    if second {
        if x.is_zero() {
            return c.pole(!flip);
        }
        if x.neg {
            return c.invalid();
        }
    }
    let flip = flip != (!second && x.neg && n & 1 == 1);
    if x.is_inf() {
        return zero(!second && if c.f.p == 113 { odd_below && !x.neg } else { flip });
    }
    if x.is_zero() {
        return if n == 0 { one(c.f) } else { zero(flip) };
    }
    let b = big_of(x).abs();
    let r = if second { big::bessel_y(n, b) } else { big::bessel_j(n, b) };
    c.pack(if flip { r.neg() } else { r })
}
pub fn j0(c: &mut Ctx, x: Num) -> Num {
    bessel(c, 0, x, false)
}
pub fn j1(c: &mut Ctx, x: Num) -> Num {
    bessel(c, 1, x, false)
}
pub fn y0(c: &mut Ctx, x: Num) -> Num {
    bessel(c, 0, x, true)
}
pub fn y1(c: &mut Ctx, x: Num) -> Num {
    bessel(c, 1, x, true)
}
pub fn jn(c: &mut Ctx, x: Num, n: i64) -> Num {
    bessel(c, n, x, false)
}
pub fn yn(c: &mut Ctx, x: Num, n: i64) -> Num {
    bessel(c, n, x, true)
}

/// How to round to a whole number.
#[derive(Clone, Copy, PartialEq)]
pub enum To {
    Zero,
    Down,
    Up,
    /// Halves away from zero.
    Near,
    Even,
}
/// The whole number as a magnitude, and whether it is x itself. x is below 2^127.
fn whole_of(x: Num, to: To) -> (u128, bool) {
    if x.is_zero() || x.e >= 0 {
        return (if x.is_zero() { 0 } else { x.m << x.e }, true);
    }
    let s = -x.e as u32;
    let (q, rest, half) = if s > 127 { (0, x.m, u128::MAX) } else { (x.m >> s, x.m & ((1 << s) - 1), 1 << (s - 1)) };
    let up = match to {
        To::Zero => false,
        To::Down => x.neg && rest != 0,
        To::Up => !x.neg && rest != 0,
        To::Near => rest >= half,
        To::Even => rest > half || rest == half && q & 1 == 1,
    };
    (q + u128::from(up), rest == 0)
}
fn current(c: &Ctx) -> To {
    [To::Even, To::Down, To::Up, To::Zero][usize::from(c.mode & 3)]
}
fn round_to(c: &mut Ctx, x: Num, to: To, tell: bool) -> Num {
    after_nan!(c, x);
    if x.class != Finite || x.e >= 0 {
        return x;
    }
    let (v, exact) = whole_of(x, to);
    if !exact && tell {
        c.flags |= INEXACT;
    }
    if v == 0 { zero(x.neg) } else { c.pack(Big::new(x.neg, v, 0)) }
}
pub fn round(c: &mut Ctx, x: Num) -> Num {
    round_to(c, x, To::Near, false)
}
pub fn roundeven(c: &mut Ctx, x: Num) -> Num {
    round_to(c, x, To::Even, false)
}
pub fn trunc(c: &mut Ctx, x: Num) -> Num {
    round_to(c, x, To::Zero, false)
}
pub fn floor(c: &mut Ctx, x: Num) -> Num {
    round_to(c, x, To::Down, false)
}
pub fn ceil(c: &mut Ctx, x: Num) -> Num {
    round_to(c, x, To::Up, false)
}
pub fn rint(c: &mut Ctx, x: Num) -> Num {
    let to = current(c);
    round_to(c, x, to, true)
}
pub fn nearbyint(c: &mut Ctx, x: Num) -> Num {
    let to = current(c);
    round_to(c, x, to, false)
}
fn to_long(c: &mut Ctx, x: Num, to: To, tell: bool) -> i64 {
    if x.finite() && (x.is_zero() || x.top() < 66) {
        let (v, exact) = whole_of(x, to);
        if v <= i64::MAX as u128 || x.neg && v == 1 << 63 {
            if !exact && tell {
                c.flags |= INEXACT;
            }
            return if x.neg { (v as i64).wrapping_neg() } else { v as i64 };
        }
    }
    c.flags |= QUIET_INVALID;
    // The CPU gives the lowest number for whatever does not fit; for _Float128, which it does not
    // know, the compiler's own conversion goes to the nearer end.
    if c.f.p == 113 && !x.neg { i64::MAX } else { i64::MIN }
}
pub fn lrint(c: &mut Ctx, x: Num) -> i64 {
    let to = current(c);
    to_long(c, x, to, true)
}
pub fn lround(c: &mut Ctx, x: Num) -> i64 {
    to_long(c, x, To::Near, false)
}
/// fromfp and its family: to a whole number of `width` bits, or its limit.
fn from_fp(c: &mut Ctx, x: Num, how: i64, width: u64, signed: bool, tell: bool) -> i64 {
    let to = match how as i32 {
        0 => To::Up,
        1 => To::Down,
        2 => To::Zero,
        3 => To::Near,
        _ => To::Even,
    };
    let width = (width as u32).min(64);
    if width == 0 {
        c.flags |= INVALID;
        return 0;
    }
    let (most, least) = if signed { ((1u128 << (width - 1)) - 1, 1u128 << (width - 1)) } else { ((1u128 << width) - 1, 0) };
    if x.finite() && (x.is_zero() || x.top() < 66) {
        let (v, exact) = whole_of(x, to);
        if v <= if x.neg { least } else { most } {
            if !exact && tell {
                c.flags |= INEXACT;
            }
            return if x.neg { (v as i64).wrapping_neg() } else { v as i64 };
        }
    }
    c.flags |= INVALID;
    if x.neg { (least as i64).wrapping_neg() } else { most as i64 }
}
pub fn fromfp(c: &mut Ctx, x: Num, how: i64, width: u64) -> i64 {
    from_fp(c, x, how, width, true, false)
}
pub fn fromfpx(c: &mut Ctx, x: Num, how: i64, width: u64) -> i64 {
    from_fp(c, x, how, width, true, true)
}
pub fn ufromfp(c: &mut Ctx, x: Num, how: i64, width: u64) -> i64 {
    from_fp(c, x, how, width, false, false)
}
pub fn ufromfpx(c: &mut Ctx, x: Num, how: i64, width: u64) -> i64 {
    from_fp(c, x, how, width, false, true)
}
pub fn fabs(_: &mut Ctx, x: Num) -> Num {
    x.abs()
}
pub fn logb(c: &mut Ctx, x: Num) -> Num {
    after_nan!(c, x);
    match x.class {
        Zero => {
            c.flags |= QUIET_POLE;
            inf(true)
        }
        Finite => c.int(i64::from(x.top())),
        _ => inf(false),
    }
}
fn exponent(c: &mut Ctx, x: Num, bad: i64, most: i64) -> i64 {
    if x.class == Finite {
        return i64::from(x.top());
    }
    c.flags |= INVALID;
    if x.is_inf() { most } else { bad }
}
pub fn ilogb(c: &mut Ctx, x: Num) -> i64 {
    exponent(c, x, i64::from(i32::MIN), i64::from(i32::MAX))
}
pub fn llogb(c: &mut Ctx, x: Num) -> i64 {
    exponent(c, x, i64::MIN, i64::MAX)
}
pub fn significand(c: &mut Ctx, x: Num) -> Num {
    after_nan!(c, x);
    if x.class == Finite { c.pack(big_of(x).scale(-i64::from(x.top()))) } else { x }
}
/// One step up (or down) from x.
fn step(c: &Ctx, x: Num, up: bool) -> Num {
    let f = c.f;
    if x.is_zero() {
        return Num { neg: !up, class: Finite, m: 1, e: f.low };
    }
    let away = x.neg != up;
    if x.is_inf() {
        return if away { x } else { c.largest(x.neg) };
    }
    let (mut m, mut e) = (x.m, x.e);
    if away {
        m += 1;
        if m >> f.p != 0 {
            m >>= 1;
            e += 1;
        }
        if e + f.p > f.max {
            return inf(x.neg);
        }
    } else if m == 1 << (f.p - 1) && e > f.low {
        m = (1 << f.p) - 1;
        e -= 1;
    } else {
        m -= 1;
        if m == 0 {
            return zero(x.neg);
        }
    }
    Num { m, e, ..x }
}
pub fn nextup(c: &mut Ctx, x: Num) -> Num {
    after_nan!(c, x);
    step(c, x, true)
}
pub fn nextdown(c: &mut Ctx, x: Num) -> Num {
    after_nan!(c, x);
    step(c, x, false)
}
pub fn nextafter(c: &mut Ctx, x: Num, y: Num) -> Num {
    after_nan!(c, x, y);
    if same(x, y) {
        return y;
    }
    let r = step(c, x, less(x, y));
    // For the wider formats glibc raises the flags only.
    if r.is_inf() && !x.is_inf() {
        c.flags |= if c.f.p < 64 { OVER } else { QUIET_OVER };
    } else if r.is_zero() || r.m >> (c.f.p - 1) == 0 {
        c.flags |= UNDER;
    }
    r
}

// --- two and three arguments -----------------------------------------------------------------------

pub fn atan2(c: &mut Ctx, y: Num, x: Num) -> Num {
    after_nan!(c, y, x);
    if y.is_inf() {
        return if x.is_inf() {
            let p = big::pi().scale(-2).times(if x.neg { 3 } else { 1 });
            c.pack(Big { neg: y.neg, ..p })
        } else {
            c.pi(2, y.neg)
        };
    }
    if x.is_inf() || y.is_zero() {
        return if x.neg { c.pi(1, y.neg) } else { zero(y.neg) };
    }
    c.pack(big::atan2(big_of(y), big_of(x)))
}
pub fn hypot(c: &mut Ctx, x: Num, y: Num) -> Num {
    if x.is_inf() || y.is_inf() {
        c.quiet(&[x, y]);
        return inf(false);
    }
    after_nan!(c, x, y);
    c.pack(big::hypot(big_of(x), big_of(y)))
}
pub fn pow(c: &mut Ctx, x: Num, y: Num) -> Num {
    let one = one(c.f);
    let signaling = |n: Num| n.is_nan() && n.m >> (c.f.p - 2) & 1 == 0;
    if y.is_zero() && !signaling(x) || !x.is_nan() && same(x, one) && !signaling(y) {
        return one;
    }
    after_nan!(c, x, y);
    let odd = y.odd();
    if y.is_inf() {
        return match cmp(x.abs(), one) {
            core::cmp::Ordering::Equal => one,
            o => if o.is_gt() != y.neg { inf(false) } else { zero(false) },
        };
    }
    if x.is_zero() {
        return if y.neg { c.pole(x.neg && odd) } else { zero(x.neg && odd) };
    }
    if x.is_inf() {
        return if y.neg { zero(x.neg && odd) } else { inf(x.neg && odd) };
    }
    if x.neg && !y.whole() {
        return c.invalid();
    }
    if same(x.abs(), one) {
        return one.with_sign(odd);
    }
    let l = big_of(y).mul(big::log(big_of(x).abs()));
    let r = if l.exp > 30 { ONE.scale(if l.neg { -100_000 } else { 100_000 }) } else { big::exp(l) };
    c.pack(Big { neg: x.neg && odd, ..r })
}
/// x mod y, the lowest three bits of the quotient, and whether to go one step further to be
/// nearest to zero.
fn divide(c: &mut Ctx, x: Num, y: Num, nearest: bool) -> (Num, i64) {
    if let Some(n) = c.quiet(&[x, y]) {
        return (n, 0);
    }
    if x.is_inf() || y.is_zero() {
        return (c.invalid(), 0);
    }
    if y.is_inf() || x.is_zero() {
        return (x, 0);
    }
    // In units of the smaller last bit; y's trailing zeros let x's exponent come down.
    let (mut ym, mut ye) = (y.m, y.e);
    ye += ym.trailing_zeros() as i32;
    ym >>= ym.trailing_zeros();
    let (mut r, mut q) = (x.m, 0u64);
    let e = if x.e >= ye {
        q = (r / ym) as u64;
        r %= ym;
        for _ in 0..x.e - ye {
            r <<= 1;
            q <<= 1;
            if r >= ym {
                r -= ym;
                q |= 1;
            }
        }
        ye
    } else {
        let s = (ye - x.e) as u32;
        if s >= ym.leading_zeros() {
            // y is more than twice x.
            ym = 0;
        } else {
            ym <<= s;
            q = (r / ym) as u64;
            r %= ym;
        }
        x.e
    };
    let mut neg = x.neg;
    if nearest && ym != 0 && (r > ym - r || r == ym - r && q & 1 == 1) {
        r = ym - r;
        q += 1;
        neg = !neg;
    }
    let q = (q & 7) as i64;
    (if r == 0 { zero(x.neg) } else { c.pack(Big::new(neg, r, i64::from(e))) }, if x.neg != y.neg { -q } else { q })
}
pub fn fmod(c: &mut Ctx, x: Num, y: Num) -> Num {
    divide(c, x, y, false).0
}
pub fn remainder(c: &mut Ctx, x: Num, y: Num) -> Num {
    divide(c, x, y, true).0
}
pub fn remquo(c: &mut Ctx, x: Num, y: Num) -> (Num, i64) {
    divide(c, x, y, true)
}
pub fn copysign(_: &mut Ctx, x: Num, y: Num) -> Num {
    x.with_sign(y.neg)
}
pub fn fdim(c: &mut Ctx, x: Num, y: Num) -> Num {
    after_nan!(c, x, y);
    if less(y, x) { sub(c, x, y) } else { zero(false) }
}
/// The larger: +0 counts as larger than -0.
fn larger(x: Num, y: Num) -> Num {
    if less(x, y) || same(x, y) && x.neg { y } else { x }
}
fn smaller(x: Num, y: Num) -> Num {
    larger(x.neg(), y.neg()).neg()
}
fn by_size(x: Num, y: Num, big: bool, tie: fn(Num, Num) -> Num) -> Num {
    match cmp(x.abs(), y.abs()) {
        core::cmp::Ordering::Equal => tie(x, y),
        o => if o.is_gt() == big { x } else { y },
    }
}
/// The number, when only one of them is one.
fn number(c: &mut Ctx, x: Num, y: Num) -> Option<Num> {
    let n = c.quiet(&[x, y])?;
    Some(if !y.is_nan() { y } else if !x.is_nan() { x } else { n })
}
pub fn fmax(c: &mut Ctx, x: Num, y: Num) -> Num {
    // As the older functions do, a signaling NaN gives a NaN.
    if let Some(n) = c.quiet(&[x, y]) {
        return if c.flags & QUIET_INVALID != 0 { n } else { number(c, x, y).unwrap_or(n) };
    }
    if less(x, y) || same(x, y) && c.f.p == 64 { y } else { x }
}
pub fn fmin(c: &mut Ctx, x: Num, y: Num) -> Num {
    if let Some(n) = c.quiet(&[x, y]) {
        return if c.flags & QUIET_INVALID != 0 { n } else { number(c, x, y).unwrap_or(n) };
    }
    if less(y, x) { y } else { x }
}
pub fn fmaxmag(c: &mut Ctx, x: Num, y: Num) -> Num {
    if x.is_nan() || y.is_nan() { fmax(c, x, y) } else { by_size(x, y, true, |x, y| if less(y, x) { x } else { y }) }
}
pub fn fminmag(c: &mut Ctx, x: Num, y: Num) -> Num {
    if x.is_nan() || y.is_nan() { fmin(c, x, y) } else { by_size(x, y, false, |x, y| if less(x, y) { x } else { y }) }
}
pub fn fmaximum(c: &mut Ctx, x: Num, y: Num) -> Num {
    after_nan!(c, x, y);
    larger(x, y)
}
pub fn fminimum(c: &mut Ctx, x: Num, y: Num) -> Num {
    after_nan!(c, x, y);
    smaller(x, y)
}
pub fn fmaximum_mag(c: &mut Ctx, x: Num, y: Num) -> Num {
    after_nan!(c, x, y);
    by_size(x, y, true, larger)
}
pub fn fminimum_mag(c: &mut Ctx, x: Num, y: Num) -> Num {
    after_nan!(c, x, y);
    by_size(x, y, false, smaller)
}
pub fn fmaximum_num(c: &mut Ctx, x: Num, y: Num) -> Num {
    number(c, x, y).unwrap_or_else(|| larger(x, y))
}
pub fn fminimum_num(c: &mut Ctx, x: Num, y: Num) -> Num {
    number(c, x, y).unwrap_or_else(|| smaller(x, y))
}
pub fn fmaximum_mag_num(c: &mut Ctx, x: Num, y: Num) -> Num {
    number(c, x, y).unwrap_or_else(|| by_size(x, y, true, larger))
}
pub fn fminimum_mag_num(c: &mut Ctx, x: Num, y: Num) -> Num {
    number(c, x, y).unwrap_or_else(|| by_size(x, y, false, smaller))
}

/// A sum that is exactly zero: +0, or -0 when rounding down; zeros of one sign keep it.
fn total(c: &mut Ctx, s: Big, x: Num, y: Num) -> Num {
    if s.is_zero() { zero(if x.is_zero() && y.is_zero() && x.neg == y.neg { x.neg } else { c.mode == 1 }) } else { c.pack(s) }
}
pub fn add(c: &mut Ctx, x: Num, y: Num) -> Num {
    after_nan!(c, x, y);
    if x.is_inf() || y.is_inf() {
        return if x.is_inf() && y.is_inf() && x.neg != y.neg { c.invalid() } else if x.is_inf() { x } else { y };
    }
    total(c, big_of(x).add(big_of(y)), x, y)
}
pub fn sub(c: &mut Ctx, x: Num, y: Num) -> Num {
    after_nan!(c, x, y);
    add(c, x, y.neg())
}
pub fn mul(c: &mut Ctx, x: Num, y: Num) -> Num {
    after_nan!(c, x, y);
    let neg = x.neg != y.neg;
    if x.is_inf() || y.is_inf() {
        return if x.is_zero() || y.is_zero() { c.invalid() } else { inf(neg) };
    }
    c.pack(big_of(x).mul(big_of(y)))
}
pub fn div(c: &mut Ctx, x: Num, y: Num) -> Num {
    after_nan!(c, x, y);
    let neg = x.neg != y.neg;
    if x.is_inf() || y.is_zero() {
        if x.is_inf() && y.is_inf() || x.is_zero() {
            return c.invalid();
        }
        return if x.is_inf() { inf(neg) } else { c.pole(neg) };
    }
    if y.is_inf() || x.is_zero() { zero(neg) } else { c.pack(big_of(x).div(big_of(y))) }
}
pub fn fma(c: &mut Ctx, x: Num, y: Num, z: Num) -> Num {
    if (x.is_inf() && y.is_zero() || x.is_zero() && y.is_inf()) && !z.is_nan() {
        return c.invalid();
    }
    after_nan!(c, x, y, z);
    let neg = x.neg != y.neg;
    if x.is_inf() || y.is_inf() {
        return if z.is_inf() && z.neg != neg { c.invalid() } else { inf(neg) };
    }
    if z.is_inf() {
        return z;
    }
    let p = big_of(x).mul(big_of(y));
    let product = if p.is_zero() { zero(neg) } else { one(c.f).with_sign(neg) };
    total(c, p.add(big_of(z)), product, z)
}
pub fn scalbn(c: &mut Ctx, x: Num, n: i64) -> Num {
    after_nan!(c, x);
    if x.class == Finite { c.pack(big_of(x).scale(n.clamp(-100_000, 100_000))) } else { x }
}
pub fn scalb(c: &mut Ctx, x: Num, y: Num) -> Num {
    after_nan!(c, x, y);
    if y.is_inf() {
        return if y.neg { if x.is_inf() { c.invalid() } else { zero(x.neg) } } else if x.is_zero() { c.invalid() } else { inf(x.neg) };
    }
    if !x.finite() || x.is_zero() {
        return x;
    }
    if !y.whole() {
        return c.invalid();
    }
    let n = if y.is_zero() { 0 } else if y.top() > 20 { 100_000 } else { whole_of(y, To::Zero).0 as i64 };
    scalbn(c, x, if y.neg { -n } else { n })
}
pub fn frexp(c: &mut Ctx, x: Num) -> (Num, i64) {
    if let Some(n) = c.quiet(&[x]) {
        return (n, 0);
    }
    if x.class != Finite {
        return (x, 0);
    }
    let e = i64::from(x.top()) + 1;
    (c.pack(big_of(x).scale(-e)), e)
}
/// The fraction, and the whole part.
pub fn modf(c: &mut Ctx, x: Num) -> (Num, Num) {
    if let Some(n) = c.quiet(&[x]) {
        return (n, n);
    }
    if x.is_inf() {
        return (zero(x.neg), x);
    }
    let w = trunc(c, x);
    let f = big_of(x).sub(big_of(w));
    (if f.is_zero() { zero(x.neg) } else { c.pack(f) }, w)
}
pub fn sincos(c: &mut Ctx, x: Num) -> (Num, Num) {
    (sin(c, x), cos(c, x))
}

// --- what kind of number ---------------------------------------------------------------------------------

pub fn fpclassify(c: &mut Ctx, x: Num) -> i64 {
    match x.class {
        Nan => 0,
        Inf => 1,
        Zero => 2,
        Finite => if x.m >> (c.f.p - 1) == 0 { 3 } else { 4 },
    }
}
pub fn signbit(_: &mut Ctx, x: Num) -> i64 {
    i64::from(x.neg)
}
pub fn isinf(_: &mut Ctx, x: Num) -> i64 {
    if x.is_inf() { if x.neg { -1 } else { 1 } } else { 0 }
}
pub fn isnan(_: &mut Ctx, x: Num) -> i64 {
    i64::from(x.is_nan())
}
pub fn finite(_: &mut Ctx, x: Num) -> i64 {
    i64::from(x.finite())
}
pub fn issignaling(c: &mut Ctx, x: Num) -> i64 {
    i64::from(x.is_nan() && x.m >> (c.f.p - 2) & 1 == 0)
}
pub fn iseqsig(c: &mut Ctx, x: Num, y: Num) -> i64 {
    if x.is_nan() || y.is_nan() {
        c.flags |= INVALID;
        return 0;
    }
    i64::from(same(x, y))
}
/// Is x at or before y in the total order of all numbers, zeros and NaNs?
pub fn totalorder(c: &mut Ctx, x: Num, y: Num) -> i64 {
    let key = |x: Num| match x.class {
        Zero => (0, 0),
        Finite => (x.e - c.f.low + 1, x.m),
        Inf => (i32::MAX - 1, 0),
        Nan => (i32::MAX, x.m),
    };
    i64::from(match (x.neg, y.neg) {
        (true, true) => key(x) >= key(y),
        (false, false) => key(x) <= key(y),
        (n, _) => n,
    })
}
pub fn totalordermag(c: &mut Ctx, x: Num, y: Num) -> i64 {
    totalorder(c, x.abs(), y.abs())
}
pub fn canonicalize(c: &mut Ctx, x: Num) -> Num {
    c.quiet(&[x]).unwrap_or(x)
}
pub fn getpayload(c: &mut Ctx, x: Num) -> Num {
    if !x.is_nan() {
        return one(c.f).neg();
    }
    c.pack(Big::new(false, x.m & ((1 << (c.f.p - 2)) - 1), 0))
}
/// A NaN with this payload, or None if it does not fit one.
pub fn setpayload(c: &mut Ctx, x: Num, signaling: bool) -> Option<Num> {
    if !x.whole() || x.neg || x.is_zero() && signaling || !x.is_zero() && x.top() >= c.f.p - 2 {
        return None;
    }
    let v = whole_of(x, To::Zero).0;
    Some(Num { neg: false, class: Nan, m: v | u128::from(!signaling) << (c.f.p - 2), e: 0 })
}

// --- complex numbers -------------------------------------------------------------------------------------------

pub type Pair = [Num; 2];

/// -i f(i z), which turns the hyperbolic functions into the circular ones.
fn turned(c: &mut Ctx, z: Pair, f: fn(&mut Ctx, Pair) -> Pair) -> Pair {
    let [a, b] = f(c, [z[1].neg(), z[0]]);
    [b, a.neg()]
}
pub fn cabs(c: &mut Ctx, z: Pair) -> Num {
    hypot(c, z[0], z[1])
}
pub fn carg(c: &mut Ctx, z: Pair) -> Num {
    atan2(c, z[1], z[0])
}
pub fn creal(_: &mut Ctx, z: Pair) -> Num {
    z[0]
}
pub fn cimag(_: &mut Ctx, z: Pair) -> Num {
    z[1]
}
pub fn conj(_: &mut Ctx, z: Pair) -> Pair {
    [z[0], z[1].neg()]
}
pub fn cproj(_: &mut Ctx, z: Pair) -> Pair {
    if z[0].is_inf() || z[1].is_inf() { [inf(false), zero(z[1].neg)] } else { z }
}
fn lost(c: &mut Ctx, z: Pair) -> Pair {
    if !z[0].is_nan() && !z[1].is_nan() {
        c.flags |= QUIET_INVALID;
    }
    [c.nan(), c.nan()]
}
/// size × (cos y, sin y), where the size is infinite or zero.
fn around(size: Num, y: Num) -> Pair {
    let b = big_of(y);
    [size.with_sign(big::cos(b).neg != size.neg), size.with_sign(if y.is_zero() { y.neg } else { big::sin(b).neg } != size.neg)]
}
pub fn cexp(c: &mut Ctx, z: Pair) -> Pair {
    let [x, y] = z;
    if x.is_nan() {
        return if y.is_zero() { [c.nan(), y] } else { lost(c, z) };
    }
    if x.is_inf() {
        if y.is_zero() {
            return if x.neg { [zero(false), y] } else { [x, y] };
        }
        if y.finite() {
            return around(if x.neg { zero(false) } else { inf(false) }, y);
        }
        if x.neg {
            return [zero(false), zero(y.neg)];
        }
        if y.is_inf() {
            c.flags |= QUIET_INVALID;
        }
        return [inf(false), c.nan()];
    }
    if !y.finite() {
        return lost(c, z);
    }
    let e = grow(big::exp, x);
    note_vanished(c, e);
    [c.pack(e.mul(big::cos(big_of(y)))), c.pack(e.mul(big::sin(big_of(y))))]
}
/// In float and double, glibc's cexp calls exp, whose errno shows when e^x is too small.
fn note_vanished(c: &mut Ctx, e: Big) {
    if c.f.p < 64 && e.exp <= i64::from(c.f.low) - 1 {
        c.flags |= INNER;
    }
}
/// exp, sinh or cosh, tamed for arguments beyond the engine's exponents.
fn grow(f: fn(Big) -> Big, x: Num) -> Big {
    if x.class == Finite && x.top() > 30 {
        let r = f(Big::int(if x.neg { -(1 << 31) } else { 1 << 31 }));
        return if r.is_zero() { ONE.scale(-200_000) } else { r };
    }
    f(big_of(x))
}
/// log |z| without loss near |z| = 1.
fn log_size(z: Pair) -> Big {
    let (x, y) = (big_of(z[0]).sqr(), big_of(z[1]).sqr());
    let s = x.add(y);
    let (hi, lo) = if x.sub(y).neg { (y, x) } else { (x, y) };
    if (0..=1).contains(&s.exp) { big::log1p(hi.sub(ONE).add(lo)) } else { big::log(s) }.scale(-1)
}
pub fn clog(c: &mut Ctx, z: Pair) -> Pair {
    let [x, y] = z;
    if x.is_inf() || y.is_inf() {
        return [inf(false), if x.is_nan() || y.is_nan() { c.nan() } else { carg(c, z) }];
    }
    if x.is_nan() || y.is_nan() {
        return lost(c, z);
    }
    if x.is_zero() && y.is_zero() {
        c.flags |= QUIET_POLE;
        return [inf(true), carg(c, z)];
    }
    [c.pack(log_size(z)), carg(c, z)]
}
pub fn clog10(c: &mut Ctx, z: Pair) -> Pair {
    let r = clog(c, z);
    let t = big::log(Big::int(10));
    let angle = |c: &mut Ctx| {
        if r[1].is_nan() || r[1].is_zero() {
            return r[1];
        }
        // From the exact angle, not the rounded one.
        let a = match (z[0].is_inf(), z[1].is_inf()) {
            (true, true) => Big { neg: z[1].neg, ..big::pi().scale(-2).times(if z[0].neg { 3 } else { 1 }) },
            (false, true) => Big { neg: z[1].neg, ..big::pi().scale(-1) },
            (true, false) => Big { neg: z[1].neg, ..big::pi() },
            _ if z[1].is_zero() => Big { neg: z[1].neg, ..big::pi() },
            _ => big::atan2(big_of(z[1]), big_of(z[0])),
        };
        c.pack(a.div(t))
    };
    let re = if r[0].finite() { c.pack(log_size(z).div(t)) } else { r[0] };
    [re, angle(c)]
}
pub fn csqrt(c: &mut Ctx, z: Pair) -> Pair {
    let [x, y] = z;
    if y.is_inf() {
        return [inf(false), y];
    }
    if x.is_inf() {
        let nan = c.nan();
        return match (x.neg, y.is_nan()) {
            (true, true) => [nan, inf(false)],
            (true, false) => [zero(false), inf(y.neg)],
            (false, true) => [inf(false), nan],
            _ => [inf(false), zero(y.neg)],
        };
    }
    if x.is_nan() || y.is_nan() {
        return lost(c, z);
    }
    if y.is_zero() {
        let r = c.pack(big_of(x).abs().sqrt());
        return if x.is_zero() { [zero(false), y] } else if x.neg { [zero(false), r.with_sign(y.neg)] } else { [r, y] };
    }
    let (a, b) = (big_of(x), big_of(y));
    let big = big::hypot(a, b).add(a.abs()).scale(-1).sqrt();
    let small = b.abs().scale(-1).div(big);
    let (re, im) = if x.neg { (small, big) } else { (big, small) };
    [c.pack(re), c.pack(Big { neg: y.neg, ..im })]
}
pub fn csinh(c: &mut Ctx, z: Pair) -> Pair {
    let [x, y] = z;
    if x.is_nan() {
        return if y.is_zero() { [c.nan(), y] } else { lost(c, z) };
    }
    if !y.finite() {
        if y.is_inf() {
            c.flags |= QUIET_INVALID;
        }
        return if x.is_zero() { [x, c.nan()] } else if x.is_inf() { [inf(false), c.nan()] } else { [c.nan(), c.nan()] };
    }
    if x.is_inf() {
        if y.is_zero() {
            return [x, y];
        }
        let [a, b] = around(inf(false), y);
        return [a.with_sign(a.neg != x.neg), b];
    }
    let b = big_of(y);
    [c.pack(grow(big::sinh, x).mul(big::cos(b))), c.pack(grow(big::cosh, x).mul(big::sin(b)))]
}
pub fn ccosh(c: &mut Ctx, z: Pair) -> Pair {
    let [x, y] = z;
    if x.is_nan() {
        return if y.is_zero() { [c.nan(), y] } else { lost(c, z) };
    }
    if !y.finite() {
        if y.is_inf() {
            c.flags |= QUIET_INVALID;
        }
        let nan = c.nan();
        return if x.is_zero() { [nan, zero(false)] } else if x.is_inf() { [inf(false), nan] } else { [nan, nan] };
    }
    if x.is_inf() {
        if y.is_zero() {
            return [inf(false), zero(y.neg != x.neg)];
        }
        let [a, b] = around(inf(false), y);
        return [a, b.with_sign(b.neg != x.neg)];
    }
    let b = big_of(y);
    [c.pack(grow(big::cosh, x).mul(big::cos(b))), c.pack(grow(big::sinh, x).mul(big::sin(b)))]
}
pub fn ctanh(c: &mut Ctx, z: Pair) -> Pair {
    let [x, y] = z;
    if x.is_nan() {
        return if y.is_zero() { [c.nan(), y] } else { lost(c, z) };
    }
    if x.is_inf() {
        let neg = if y.finite() && !y.is_zero() { big::sin(big_of(y).scale(1)).neg } else { y.neg };
        return [one(c.f).with_sign(x.neg), zero(neg)];
    }
    if !y.finite() {
        if y.is_inf() {
            c.flags |= QUIET_INVALID;
        }
        return [if x.is_zero() { x } else { c.nan() }, c.nan()];
    }
    let b = big_of(y);
    let (sh, ch, s, k) = (grow(big::sinh, x), grow(big::cosh, x), big::sin(b), big::cos(b));
    let d = sh.sqr().add(k.sqr());
    [c.pack(sh.mul(ch).div(d)), c.pack(s.mul(k).div(d))]
}
pub fn csin(c: &mut Ctx, z: Pair) -> Pair {
    if z[1].is_inf() && !z[0].finite() {
        let [im, re] = csinh(c, [z[1], z[0]]);
        return [re, im];
    }
    turned(c, z, csinh)
}
pub fn ccos(c: &mut Ctx, z: Pair) -> Pair {
    ccosh(c, [z[1].neg(), z[0]])
}
pub fn ctan(c: &mut Ctx, z: Pair) -> Pair {
    turned(c, z, ctanh)
}
/// For finite x and y, not negative: asin's real part, acos's real part for +x and for -x, and
/// the acosh both share (Hull, Fairgrieve and Tang's method, arranged so that nothing cancels).
fn arc(x: Big, y: Big) -> (Big, Big, Big, Big) {
    let (xp, xm) = (x.add(ONE), x.sub(ONE));
    let (r, s) = (big::hypot(xp, y), big::hypot(xm, y));
    let y2 = y.sqr();
    let a = r.add(s).scale(-1);
    let over = |d: Big| if d.is_zero() { d } else { y2.div(d) };
    let first = over(r.add(xp));
    // a - 1 and a - x
    let (am, ax) = if xm.neg {
        (first.add(over(s.sub(xm))).scale(-1), first.add(s.sub(xm)).scale(-1))
    } else {
        (first.add(s.add(xm)).scale(-1), first.add(over(s.add(xm))).scale(-1))
    };
    let root = a.add(x).mul(ax).sqrt();
    let (sine, cosine, other) = if root.is_zero() {
        let h = big::pi().scale(-1);
        (if x.is_zero() { x } else { h }, if x.is_zero() { h } else { Big::int(0) }, if x.is_zero() { h } else { big::pi() })
    } else if x.is_zero() {
        (x, big::pi().scale(-1), big::pi().scale(-1))
    } else {
        (big::atan(x.div(root)), big::atan2(root, x), big::atan2(root, x.neg()))
    };
    (sine, cosine, other, big::log1p(am.add(am.mul(a.add(ONE)).sqrt())))
}
pub fn casinh(c: &mut Ctx, z: Pair) -> Pair {
    let [x, y] = z;
    let nan = c.nan();
    if x.is_inf() {
        return [x, if y.is_nan() { nan } else if y.is_inf() { c.pi(4, y.neg) } else { zero(y.neg) }];
    }
    if y.is_inf() {
        return [inf(x.neg), if x.is_nan() { nan } else { c.pi(2, y.neg) }];
    }
    if x.is_nan() || y.is_nan() {
        return if y.is_zero() { [nan, y] } else { lost(c, z) };
    }
    let (s, _, _, h) = arc(big_of(y).abs(), big_of(x).abs());
    [c.pack(h).with_sign(x.neg), c.pack(s).with_sign(y.neg)]
}
pub fn casin(c: &mut Ctx, z: Pair) -> Pair {
    let [x, y] = z;
    if x.is_zero() && y.is_nan() {
        return [x, y];
    }
    turned(c, z, casinh)
}
pub fn cacos(c: &mut Ctx, z: Pair) -> Pair {
    let [x, y] = z;
    let nan = c.nan();
    if y.is_inf() {
        return [if x.is_nan() { nan } else if x.is_inf() { let p = big::pi().scale(-2).times(if x.neg { 3 } else { 1 }); c.pack(p) } else { c.pi(2, false) }, inf(!y.neg)];
    }
    if x.is_inf() {
        return [if y.is_nan() { nan } else if x.neg { c.pi(1, false) } else { zero(false) }, inf(!y.neg)];
    }
    if x.is_nan() || y.is_nan() {
        return if x.is_zero() { [c.pi(2, false), nan] } else { lost(c, z) };
    }
    let (_, k, other, h) = arc(big_of(x).abs(), big_of(y).abs());
    [c.pack(if x.neg { other } else { k }), c.pack(h).with_sign(!y.neg)]
}
pub fn cacosh(c: &mut Ctx, z: Pair) -> Pair {
    let [a, b] = cacos(c, z);
    [b.abs(), if a.is_nan() { a } else { a.with_sign(z[1].neg) }]
}
pub fn catanh(c: &mut Ctx, z: Pair) -> Pair {
    let [x, y] = z;
    if y.is_inf() {
        return [zero(x.neg), c.pi(2, y.neg)];
    }
    if x.is_inf() || x.is_zero() && !y.is_nan() && y.is_zero() {
        return [zero(x.neg), if y.is_nan() { c.nan() } else if x.is_inf() { c.pi(2, y.neg) } else { y }];
    }
    if x.is_nan() || y.is_nan() {
        return if x.is_zero() { [x, c.nan()] } else { lost(c, z) };
    }
    if y.is_zero() && same(x.abs(), one(c.f)) {
        if c.f.p < 64 {
            c.flags |= INNER;
        }
        return [c.pole(x.neg), y];
    }
    let (a, b) = (big_of(x).abs(), big_of(y).abs());
    let re = big::log1p(a.scale(2).div(ONE.sub(a).sqr().add(b.sqr()))).scale(-2);
    let d = ONE.sub(a).mul(ONE.add(a)).sub(b.sqr());
    let im = if b.is_zero() { if d.neg { big::pi() } else { b } } else { big::atan2(b.scale(1), d) }.scale(-1);
    [c.pack(re).with_sign(x.neg), c.pack(im).with_sign(y.neg)]
}
pub fn catan(c: &mut Ctx, z: Pair) -> Pair {
    turned(c, z, catanh)
}
/// e^(w log z)
pub fn cpow(c: &mut Ctx, z: Pair, w: Pair) -> Pair {
    let usual = z.iter().chain(&w).all(|n| n.finite()) && !(z[0].is_zero() && z[1].is_zero());
    if usual {
        let (l, t) = (log_size(z), if z[1].is_zero() { if z[0].neg { Big { neg: z[1].neg, ..big::pi() } } else { Big { neg: z[1].neg, ..Big::int(0) } } } else { big::atan2(big_of(z[1]), big_of(z[0])) });
        let (a, b) = (big_of(w[0]), big_of(w[1]));
        let (re, im) = (a.mul(l).sub(b.mul(t)), a.mul(t).add(b.mul(l)));
        if re.exp < 30 && im.exp < 200 {
            let e = big::exp(re);
            note_vanished(c, e);
            return [c.pack(e.mul(big::cos(im))), c.pack(e.mul(big::sin(im)))];
        }
    }
    let l = clog(c, z);
    let p = [mul(c, w[0], l[0]), mul(c, w[1], l[1]), mul(c, w[0], l[1]), mul(c, w[1], l[0])];
    let e = [sub(c, p[0], p[1]), add(c, p[2], p[3])];
    cexp(c, e)
}
