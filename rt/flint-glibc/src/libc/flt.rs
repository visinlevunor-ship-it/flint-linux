//! Numbers to text and text to numbers, exactly, for every floating-point format: all the digits
//! a value has, and the value nearest to any digits.

use super::big::{Big, ONE};
use super::num::{self, Class, Ctx, Fmt, Num};
use alloc::vec::Vec;

const TEN18: u64 = 1_000_000_000_000_000_000;

/// n = n × f + c
fn times(n: &mut Vec<u64>, f: u64, c: u64) {
    let mut c = u128::from(c);
    for x in n.iter_mut() {
        c += u128::from(*x) * u128::from(f);
        *x = c as u64;
        c >>= 64;
    }
    if c != 0 {
        n.push(c as u64);
    }
}
/// n × 2^s
fn shifted(n: &[u64], s: usize) -> Vec<u64> {
    let mut r = alloc::vec![0; s / 64];
    let mut c = 0;
    for x in n {
        r.push(if s % 64 == 0 { *x } else { x << (s % 64) | c });
        c = if s % 64 == 0 { 0 } else { x >> (64 - s % 64) };
    }
    r.push(c);
    r
}
fn trimmed(n: &[u64]) -> &[u64] {
    &n[..n.iter().rposition(|x| *x != 0).map_or(0, |i| i + 1)]
}
fn compare(a: &[u64], b: &[u64]) -> core::cmp::Ordering {
    let (a, b) = (trimmed(a), trimmed(b));
    a.len().cmp(&b.len()).then_with(|| a.iter().rev().cmp(b.iter().rev()))
}

/// The digits of a finite number, from the left.
struct Digits {
    whole: Vec<u8>,
    /// What is left behind the point, as a fraction of 2^(64 × len).
    rest: Vec<u64>,
    ready: Vec<u8>,
}
impl Digits {
    fn new(x: Num) -> Digits {
        let m = [x.m as u64, (x.m >> 64) as u64];
        let (mut n, mut rest) = (Vec::new(), Vec::new());
        if x.e >= 0 {
            n = shifted(&m, x.e as usize);
        } else {
            let s = -x.e as usize;
            // Line the point up with a limb.
            let limbs = s.div_ceil(64);
            let all = shifted(&m, 64 * limbs - s);
            rest = all.iter().copied().chain(core::iter::repeat(0)).take(limbs).collect();
            n.extend(all.iter().skip(limbs));
        }
        let mut whole = Vec::new();
        while !trimmed(&n).is_empty() {
            n.truncate(trimmed(&n).len());
            let mut r = 0u128;
            for y in n.iter_mut().rev() {
                let v = r << 64 | u128::from(*y);
                *y = (v / u128::from(TEN18)) as u64;
                r = v % u128::from(TEN18);
            }
            let mut r = r as u64;
            for _ in 0..18 {
                whole.push(b'0' + (r % 10) as u8);
                r /= 10;
            }
        }
        while whole.last() == Some(&b'0') {
            whole.pop();
        }
        whole.reverse();
        Digits { whole, rest, ready: Vec::new() }
    }
    /// The next digit behind the point.
    fn next(&mut self) -> u8 {
        if self.ready.is_empty() {
            // Zero limbs at the bottom stay zero.
            let zeros = self.rest.iter().position(|x| *x != 0).unwrap_or(self.rest.len());
            self.rest.drain(..zeros);
            let len = self.rest.len();
            times(&mut self.rest, TEN18, 0);
            let mut v = if self.rest.len() > len { self.rest.pop().unwrap_or(0) } else { 0 };
            for _ in 0..18 {
                self.ready.push(b'0' + (v % 10) as u8);
                v /= 10;
            }
        }
        self.ready.pop().unwrap_or(b'0')
    }
    /// How what is left compares with half a digit, and whether it is anything at all.
    fn half(&self) -> (core::cmp::Ordering, bool) {
        let more = self.rest.iter().any(|x| *x != 0);
        let Some((first, others)) = self.ready.split_last() else {
            let top = self.rest.last().copied().unwrap_or(0);
            let below = top << 1 != 0 || self.rest.iter().rev().skip(1).any(|x| *x != 0);
            return (if top >> 63 == 0 { core::cmp::Ordering::Less } else if below { core::cmp::Ordering::Greater } else { core::cmp::Ordering::Equal }, more);
        };
        let more = more || others.iter().any(|d| *d != b'0');
        (first.cmp(&b'5').then(if more { core::cmp::Ordering::Greater } else { core::cmp::Ordering::Equal }), more || *first != b'0')
    }
}
/// Whether to round a magnitude up. `mode` as in `num`.
fn round_up(mode: u8, neg: bool, last: u8, rest: (core::cmp::Ordering, bool)) -> bool {
    match mode {
        0 => rest.0.is_gt() || rest.0.is_eq() && last & 1 == 1,
        1 => neg && rest.1,
        2 => !neg && rest.1,
        _ => false,
    }
}
/// Add one to a string of digits; true if it got longer.
fn bump(d: &mut Vec<u8>) -> bool {
    for x in d.iter_mut().rev() {
        if *x == b'9' {
            *x = b'0';
        } else {
            *x += 1;
            return false;
        }
    }
    d.insert(0, b'1');
    true
}
/// |x| with `prec` digits behind the point: "12.50".
pub fn fixed(x: Num, prec: usize, mode: u8) -> Vec<u8> {
    let mut d = Digits::new(x);
    let mut out = core::mem::take(&mut d.whole);
    if out.is_empty() {
        out.push(b'0');
    }
    // Beyond the last digit there are only zeros.
    let mut zeros = 0;
    for i in 0..prec {
        if d.ready.is_empty() && d.rest.iter().all(|x| *x == 0) {
            zeros = prec - i;
            break;
        }
        out.push(d.next());
    }
    let last = out.last().copied().unwrap_or(b'0');
    if zeros == 0 && round_up(mode, x.neg, last, d.half()) {
        bump(&mut out);
    }
    out.resize(out.len() + zeros, b'0');
    if prec > 0 {
        let at = out.len() - prec;
        out.insert(at, b'.');
    }
    out
}
/// |x| as `prec` + 1 digits, "1.250", and the power of ten.
pub fn scientific(x: Num, prec: usize, mode: u8) -> (Vec<u8>, i32) {
    let mut d = Digits::new(x);
    let mut out = core::mem::take(&mut d.whole);
    let mut e = out.len() as i32 - 1;
    if x.class == Class::Zero {
        out = alloc::vec![b'0'];
        e = 0;
    } else if out.is_empty() {
        while out.is_empty() {
            let c = d.next();
            if c != b'0' {
                out.push(c);
            } else {
                e -= 1;
            }
        }
    }
    let up = if out.len() > prec + 1 {
        let cut = out.split_off(prec + 1);
        let more = d.half().1 || cut[1..].iter().any(|c| *c != b'0');
        let half = cut[0].cmp(&b'5').then(if more { core::cmp::Ordering::Greater } else { core::cmp::Ordering::Equal });
        round_up(mode, x.neg, out[prec], (half, more || cut[0] != b'0'))
    } else {
        while out.len() < prec + 1 {
            if d.ready.is_empty() && d.rest.iter().all(|x| *x == 0) {
                out.resize(prec + 1, b'0');
                break;
            }
            out.push(d.next());
        }
        round_up(mode, x.neg, out[prec], d.half())
    };
    if up && bump(&mut out) {
        out.pop();
        e += 1;
    }
    if prec > 0 {
        out.insert(1, b'.');
    }
    (out, e)
}
/// |x| in hexadecimal, "1.8", and the power of two: `prec` digits behind the point, or as many as
/// it takes. The digit in front holds the top 4 bits of a long double, but 1 bit of the others.
pub fn hexadecimal(x: Num, f: &Fmt, prec: Option<usize>, mode: u8) -> (Vec<u8>, i32) {
    let front = if f.p == 64 { 4 } else { 1 };
    // Fraction bits, filled up to whole digits.
    let bits = f.p - front;
    let pad = (4 - bits % 4) % 4;
    let mut m = x.m << pad;
    let mut digits = ((bits + pad) / 4) as usize;
    let mut e = if x.class == Class::Zero { 0 } else { x.e + bits };
    let mut zeros = 0;
    match prec {
        None => {
            while digits > 0 && m & 15 == 0 {
                m >>= 4;
                digits -= 1;
            }
        }
        Some(p) if p < digits => {
            let s = 4 * (digits - p) as u32;
            let (rest, half) = (m & ((1 << s) - 1), 1u128 << (s - 1));
            m >>= s;
            digits = p;
            m += u128::from(round_up(mode, x.neg, m as u8, (rest.cmp(&half), rest != 0)));
            if f.p == 64 && m >> (4 * digits) > 15 {
                m >>= 4;
                e += 4;
            }
        }
        Some(p) => zeros = p - digits,
    }
    let mut out: Vec<u8> = (0..=digits).rev().map(|i| b"0123456789abcdef"[(m >> (4 * i) & 15) as usize]).collect();
    out.resize(out.len() + zeros, b'0');
    if out.len() > 1 {
        out.insert(1, b'.');
    }
    (out, e)
}

// --- from text ------------------------------------------------------------------------------------

/// What a number looks like before it is rounded to a format.
#[derive(Debug, PartialEq)]
pub enum Text {
    Inf,
    /// With the characters between the parentheses, if there are any.
    Nan(Vec<u8>),
    /// Digits (without zeros in front) × 10^e
    Decimal(Vec<u8>, i64),
    /// m × 2^e, and a bit more if the flag is set
    Hex(u128, bool, i64),
}
/// The number at the start of `s` (after white space): what it is, its sign, and how many
/// characters it takes. None if there is none.
pub fn read(s: &[u8]) -> Option<(Text, bool, usize)> {
    let at = |i: usize| s.get(i).copied().unwrap_or(0);
    let mut i = 0;
    while matches!(at(i), b' ' | 9..=13) {
        i += 1;
    }
    let neg = at(i) == b'-';
    if matches!(at(i), b'+' | b'-') {
        i += 1;
    }
    let word = |i: usize, w: &[u8]| s.len() >= i + w.len() && s[i..i + w.len()].eq_ignore_ascii_case(w);
    if word(i, b"inf") {
        return Some((Text::Inf, neg, i + if word(i, b"infinity") { 8 } else { 3 }));
    }
    if word(i, b"nan") {
        i += 3;
        if at(i) == b'(' {
            let len = s[i + 1..].iter().take_while(|c| c.is_ascii_alphanumeric() || **c == b'_').count();
            if at(i + 1 + len) == b')' {
                return Some((Text::Nan(s[i + 1..i + 1 + len].to_vec()), neg, i + len + 2));
            }
        }
        return Some((Text::Nan(Vec::new()), neg, i));
    }
    let hex = at(i) == b'0' && at(i + 1) | 32 == b'x' && (at(i + 2).is_ascii_hexdigit() || at(i + 2) == b'.' && at(i + 3).is_ascii_hexdigit());
    if hex {
        i += 2;
    }
    let is_digit = |c: u8| if hex { c.is_ascii_hexdigit() } else { c.is_ascii_digit() };
    let (mut digits, mut behind, mut point, mut any) = (Vec::new(), 0i64, false, false);
    loop {
        let c = at(i);
        if is_digit(c) {
            any = true;
            if !digits.is_empty() || c != b'0' {
                digits.push(c);
            }
            behind += i64::from(point);
        } else if c == b'.' && !point {
            point = true;
        } else {
            break;
        }
        i += 1;
    }
    if !any {
        return None;
    }
    let mut e = 0i64;
    if at(i) | 32 == if hex { b'p' } else { b'e' } {
        let sign = usize::from(matches!(at(i + 1), b'+' | b'-'));
        if at(i + 1 + sign).is_ascii_digit() {
            let down = at(i + 1) == b'-';
            i += 1 + sign;
            while at(i).is_ascii_digit() {
                e = (e * 10 + i64::from(at(i) - b'0')).min(1 << 50);
                i += 1;
            }
            if down {
                e = -e;
            }
        }
    }
    if !hex {
        return Some((Text::Decimal(digits, e - behind), neg, i));
    }
    let (mut m, mut more, mut e) = (0u128, false, e - 4 * behind);
    for c in digits {
        let v = (c as char).to_digit(16).unwrap_or(0) as u128;
        if m >> 120 == 0 {
            m = m << 4 | v;
        } else {
            more |= v != 0;
            e += 4;
        }
    }
    Some((Text::Hex(m, more, e), neg, i))
}
fn ten_to(mut n: u64) -> Big {
    let (mut r, mut b) = (ONE, Big::int(10));
    while n > 0 {
        if n & 1 == 1 {
            r = r.mul(b);
        }
        b = b.sqr();
        n >>= 1;
    }
    r
}
/// Is digits × 10^e less than, equal to or more than m × 2^k?
fn against(digits: &[u8], e: i64, m: u128, k: i64) -> core::cmp::Ordering {
    let (mut a, mut b) = (Vec::new(), alloc::vec![m as u64, (m >> 64) as u64]);
    for c in digits.chunks(18) {
        let v = c.iter().fold(0, |v, d| v * 10 + u64::from(d - b'0'));
        times(&mut a, 10u64.pow(c.len() as u32), v);
    }
    let n = if e >= 0 { &mut a } else { &mut b };
    let mut left = e.unsigned_abs();
    while left > 0 {
        let step = left.min(18);
        times(n, 10u64.pow(step as u32), 0);
        left -= step;
    }
    let s = k.unsigned_abs() as usize;
    if k >= 0 { compare(&a, &shifted(&b, s)) } else { compare(&shifted(&a, s), &b) }
}
/// Round to a format. Overflow and underflow are left in `c.flags`.
pub fn to_num(t: &Text, neg: bool, c: &mut Ctx) -> Num {
    let f = c.f;
    match t {
        Text::Inf => num::inf(neg),
        Text::Nan(tag) => {
            let q = 1u128 << (f.p - 2);
            Num { neg, class: Class::Nan, m: q | tag_value(tag) & (q - 1), e: 0 }
        }
        Text::Hex(m, more, e) => {
            if *m == 0 {
                return num::zero(neg);
            }
            let b = Big::new(neg, *m, (*e).clamp(-(1 << 40), 1 << 40));
            // A stand-in for the digits left out, far below the last bit kept.
            let tiny = Big { neg, ..ONE.scale(b.exp - 200) };
            c.pack(if *more { b.add(tiny) } else { b })
        }
        Text::Decimal(d, e) => {
            if d.is_empty() {
                return num::zero(neg);
            }
            let top = e.saturating_add(d.len() as i64);
            if top > 5000 || top < -5100 {
                return c.pack(Big { neg, ..ONE.scale(if top > 0 { 100_000 } else { -100_000 }) });
            }
            // Good to about 300 bits, which settles nearly every number.
            let (head, tail) = d.split_at(d.len().min(94));
            let mut b = Big::int(0);
            for x in head.chunks(18) {
                b = b.mul(Big::int(10i64.pow(x.len() as u32))).add(Big::int(x.iter().fold(0, |v, d| v * 10 + i64::from(d - b'0'))));
            }
            let e10 = e + tail.len() as i64;
            let p = ten_to(e10.unsigned_abs());
            let b = if e10 >= 0 { b.mul(p) } else { b.div(p) };
            // If it is that close to a number of one bit more than the format's, or to one of the
            // format's own, compare exactly and put it on the right side.
            let last = (b.exp - i64::from(f.p)).max(i64::from(f.low)) - 1;
            let (m, _) = b.cut(last, None);
            let at = Big::new(false, m, last);
            let off = b.sub(at);
            let b = if !at.is_zero() && (off.is_zero() || off.exp < b.exp - 270) {
                match against(d, *e, m, last) {
                    core::cmp::Ordering::Equal => at,
                    o => at.add(Big { neg: o.is_lt(), ..ONE.scale(b.exp - 250) }),
                }
            } else {
                b
            };
            c.pack(Big { neg, ..b })
        }
    }
}
/// nan("...")'s payload: a whole number in C's notation, or else 0.
pub fn tag_value(s: &[u8]) -> u128 {
    let (base, d) = match s {
        [b'0', b'x' | b'X', d @ ..] => (16, d),
        [b'0', d @ ..] => (8, d),
        d => (10, d),
    };
    let mut v = 0u64;
    for c in d {
        let Some(x) = (*c as char).to_digit(base) else { return 0 };
        v = v.saturating_mul(u64::from(base)).saturating_add(u64::from(x));
    }
    u128::from(v)
}
