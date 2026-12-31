//! The engine behind scanf and wscanf. Input and format are characters: bytes for scanf, whole
//! characters for wscanf.

use super::flt::{self, Text};
use super::locale::{ctype_utf8, utf8_encode};
use super::mathx::{parse, Real, X87};
use super::printf::Va;
use super::umem;
use crate::fl;
use alloc::vec::Vec;
use core::ffi::c_void;
use core::ptr;

type c_int = i32;

pub trait Input {
    /// Whole characters (wscanf), not bytes.
    const WIDE: bool;
    fn get(&mut self) -> Option<u32>;
    fn unget(&mut self, c: u32);
}

/// How the caller was compiled: before C99 `%as` meant what `%ms` does now; C23 added 0b.
#[derive(Clone, Copy, PartialEq)]
pub enum Era {
    Gnu,
    C99,
    C23,
}

#[derive(PartialEq, Clone, Copy)]
enum Size {
    Int,
    Char,
    Short,
    Long,
    LongLong,
    LongDouble,
}

fn space(c: u32) -> bool {
    matches!(c, 32 | 9..=13) || c > 0x7f && super::locale::iswspace(c) != 0
}
fn ascii(c: u32) -> u8 {
    if c < 0x80 { c as u8 } else { 0 }
}

struct Reader<'a, I: Input> {
    inp: &'a mut I,
    count: usize,
}
impl<I: Input> Reader<'_, I> {
    fn get(&mut self) -> Option<u32> {
        let c = self.inp.get();
        self.count += usize::from(c.is_some());
        c
    }
    fn unget(&mut self, c: u32) {
        self.inp.unget(c);
        self.count -= 1;
    }
    /// The next character if it passes, or else it stays.
    fn accept(&mut self, ok: impl Fn(u32) -> bool) -> Option<u32> {
        let c = self.get()?;
        if ok(c) {
            return Some(c);
        }
        self.unget(c);
        None
    }
    fn skip_space(&mut self) -> bool {
        loop {
            match self.get() {
                Some(c) if space(c) => {}
                Some(c) => {
                    self.unget(c);
                    return true;
                }
                None => return false,
            }
        }
    }
    /// A floating-point number of at most `max` characters, taken the way glibc does: at most one
    /// character goes back.
    fn float(&mut self, max: usize) -> Option<Vec<u8>> {
        let mut b: Vec<u8> = Vec::new();
        let mut take = |r: &mut Self, b: &mut Vec<u8>, ok: &dyn Fn(u8) -> bool| -> bool {
            if b.len() >= max {
                return false;
            }
            let c = r.accept(|c| ok(ascii(c)));
            b.extend(c.map(ascii));
            c.is_some()
        };
        take(self, &mut b, &|c| matches!(c, b'+' | b'-'));
        let sign = b.len();
        for word in [&b"nan"[..], b"inf"] {
            if take(self, &mut b, &|c| c | 32 == word[0]) {
                for w in &word[1..] {
                    if !take(self, &mut b, &|c| c | 32 == *w) {
                        return None;
                    }
                }
                if word == b"inf" && take(self, &mut b, &|c| c | 32 == b'i') {
                    for w in b"nity" {
                        if !take(self, &mut b, &|c| c | 32 == *w) {
                            return None;
                        }
                    }
                }
                return Some(b);
            }
        }
        let hex = take(self, &mut b, &|c| c == b'0') && take(self, &mut b, &|c| c | 32 == b'x');
        let (mut point, mut digits) = (false, b.len() > sign && !hex);
        loop {
            if take(self, &mut b, &|c| if hex { c.is_ascii_hexdigit() } else { c.is_ascii_digit() }) {
                digits = true;
            } else if !point && take(self, &mut b, &|c| c == b'.') {
                point = true;
            } else {
                break;
            }
        }
        if !digits {
            return None;
        }
        if take(self, &mut b, &|c| c | 32 == if hex { b'p' } else { b'e' }) {
            take(self, &mut b, &|c| matches!(c, b'+' | b'-'));
            while take(self, &mut b, &|c| c.is_ascii_digit()) {}
        }
        Some(b)
    }
}

unsafe fn store(p: *mut c_void, size: Size, v: u64) {
    match size {
        Size::Char => *p.cast::<u8>() = v as u8,
        Size::Short => *p.cast::<u16>() = v as u16,
        Size::Int => *p.cast::<u32>() = v as u32,
        _ => *p.cast::<u64>() = v,
    }
}

/// The characters between [ and ].
struct Set {
    not: bool,
    ranges: Vec<(u32, u32)>,
}
impl Set {
    fn has(&self, c: u32) -> bool {
        self.ranges.iter().any(|r| (r.0..=r.1).contains(&c)) != self.not
    }
}

/// Store text for %s, %c and %[: as bytes, or as wide characters. False if out of memory.
unsafe fn store_text(out: &[u32], from_wide: bool, wide: bool, end: bool, alloc: bool, dest: *mut c_void) -> bool {
    let (mut bytes, mut chars) = (Vec::new(), Vec::new());
    if wide == from_wide && !wide {
        bytes.extend(out.iter().map(|c| *c as u8));
    } else if wide {
        chars.extend_from_slice(out);
    } else {
        for c in out {
            let mut b = [0; 4];
            let n = utf8_encode(*c, &mut b);
            bytes.extend_from_slice(&b[..n]);
        }
    }
    if end {
        if wide { chars.push(0) } else { bytes.push(0) }
    }
    let (from, len) = if wide { (chars.as_ptr().cast::<u8>(), chars.len() * 4) } else { (bytes.as_ptr(), bytes.len()) };
    let to = if alloc {
        let p = umem::malloc(len.max(1)).cast::<u8>();
        *dest.cast::<*mut u8>() = p;
        if p.is_null() {
            return false;
        }
        p
    } else {
        dest.cast()
    };
    ptr::copy_nonoverlapping(from, to, len);
    true
}

/// The input for one %ls-like conversion from a byte stream: whole characters, `max` at most.
/// None: a byte sequence that is none.
fn wide_text<I: Input>(r: &mut Reader<I>, max: usize, ok: impl Fn(u32) -> bool) -> Option<Vec<u32>> {
    let mut out = Vec::new();
    while out.len() < max {
        let Some(c) = r.get() else { break };
        let mut v = c;
        if !I::WIDE && c >= 0x80 {
            let need = match c {
                0xc2..=0xdf => 1,
                0xe0..=0xef => 2,
                0xf0..=0xf4 => 3,
                _ => return None,
            };
            if !ctype_utf8() {
                return None;
            }
            v = c & (0x3f >> need);
            for _ in 0..need {
                let d = r.get()?;
                if d & 0xc0 != 0x80 {
                    return None;
                }
                v = v << 6 | d & 0x3f;
            }
        }
        if !ok(v) {
            if v == c {
                r.unget(c);
            } else {
                // Only the last byte can go back with certainty; ours takes them all.
                let mut b = [0; 4];
                let n = utf8_encode(v, &mut b);
                for x in b[..n].iter().rev() {
                    r.unget(u32::from(*x));
                }
            }
            break;
        }
        out.push(v);
    }
    Some(out)
}

/// Where the arguments come from: in order, or by number (%2$d).
struct Args<'a> {
    va: &'a mut Va,
    seen: Vec<*mut c_void>,
}
impl Args<'_> {
    unsafe fn next(&mut self, number: usize) -> *mut c_void {
        if number == 0 {
            return self.va.int() as *mut c_void;
        }
        while self.seen.len() < number {
            let p = self.va.int() as *mut c_void;
            self.seen.push(p);
        }
        self.seen[number - 1]
    }
}

/// Returns what scanf returns.
pub unsafe fn scan<I: Input>(inp: &mut I, f: &[u32], va: &mut Va, era: Era) -> c_int {
    let mut r = Reader { inp, count: 0 };
    let mut args = Args { va, seen: Vec::new() };
    let mut done = 0;
    let at = |i: usize| ascii(f.get(i).copied().unwrap_or(0));
    let mut i = 0;
    // Whatever stops the scan: the end of the input, or input that does not match.
    let ended = 'scan: {
        while i < f.len() {
            if space(f[i]) {
                i += 1;
                r.skip_space();
                continue;
            }
            if f[i] != u32::from(b'%') || at(i + 1) == b'%' {
                if at(i) == b'%' {
                    i += 1;
                    if !r.skip_space() {
                        break 'scan true;
                    }
                }
                match r.get() {
                    None => break 'scan true,
                    Some(c) if c == f[i] => i += 1,
                    Some(c) => {
                        r.unget(c);
                        break 'scan false;
                    }
                }
                continue;
            }
            i += 1;
            let number = |i: &mut usize| {
                let mut v = 0usize;
                while at(*i).is_ascii_digit() {
                    v = v.saturating_mul(10).saturating_add(usize::from(at(*i) - b'0'));
                    *i += 1;
                }
                v
            };
            let mut place = 0;
            let mut j = i;
            let n = number(&mut j);
            if n > 0 && at(j) == b'$' {
                place = n;
                i = j + 1;
            }
            let mut quiet = false;
            while matches!(at(i), b'*' | b'\'' | b'I') {
                quiet |= at(i) == b'*';
                i += 1;
            }
            let width = number(&mut i);
            let mut alloc = false;
            if at(i) == b'm' || era == Era::Gnu && at(i) == b'a' && matches!(at(i + 1), b's' | b'S' | b'[') {
                alloc = true;
                i += 1;
            }
            let mut size = Size::Int;
            loop {
                size = match at(i) {
                    b'h' => if size == Size::Short { Size::Char } else { Size::Short },
                    b'l' => if size == Size::Long { Size::LongLong } else { Size::Long },
                    b'L' => Size::LongDouble,
                    b'q' | b'j' => Size::LongLong,
                    b'z' | b'Z' | b't' => Size::Long,
                    b'w' => {
                        // C23: %w32d, and %wf32d for the fast types
                        let fast = at(i + 1) == b'f';
                        i += 1 + usize::from(fast);
                        let n = number(&mut i);
                        i -= 1;
                        match n {
                            8 => Size::Char,
                            16 if !fast => Size::Short,
                            32 if !fast => Size::Int,
                            _ => Size::Long,
                        }
                    }
                    _ => break,
                };
                i += 1;
            }
            let conv = at(i);
            i += 1;
            if !matches!(conv, b'[' | b'c' | b'C' | b'n') && !r.skip_space() {
                break 'scan true;
            }
            let max = if width == 0 { usize::MAX } else { width };
            match conv {
                b'n' => {
                    if !quiet {
                        store(args.next(place), size, r.count as u64);
                    }
                }
                b'd' | b'i' | b'u' | b'o' | b'x' | b'X' | b'p' | b'b' => {
                    let mut base = match conv {
                        b'd' | b'u' => 10,
                        b'o' => 8,
                        b'x' | b'X' | b'p' => 16,
                        b'b' => 2,
                        _ => 0,
                    };
                    let mut b: Vec<u8> = Vec::new();
                    let mut take = |r: &mut Reader<I>, b: &mut Vec<u8>, ok: &dyn Fn(u8) -> bool| -> bool {
                        let c = if b.len() < max { r.accept(|c| ok(ascii(c))) } else { None };
                        b.extend(c.map(ascii));
                        c.is_some()
                    };
                    take(&mut r, &mut b, &|c| matches!(c, b'+' | b'-'));
                    let mut nil = false;
                    let mut any = take(&mut r, &mut b, &|c| c == b'0');
                    if any {
                        if matches!(base, 0 | 16) && take(&mut r, &mut b, &|c| c | 32 == b'x') {
                            base = 16;
                        } else if era == Era::C23 && matches!(base, 0 | 2) && take(&mut r, &mut b, &|c| c | 32 == b'b') {
                            base = 2;
                        } else if base == 0 {
                            base = 8;
                        }
                        any = !matches!(b.last(), Some(b'x' | b'X' | b'b' | b'B'));
                    } else if base == 0 {
                        base = 10;
                    }
                    while take(&mut r, &mut b, &|c| (c as char).is_digit(base)) {
                        any = true;
                    }
                    if !any && conv == b'p' && b.is_empty() && take(&mut r, &mut b, &|c| c == b'(') {
                        nil = b"nil)".iter().all(|w| take(&mut r, &mut b, &|c| c == *w));
                        b.clear();
                    }
                    if !any && !nil {
                        break 'scan false;
                    }
                    if quiet {
                        continue;
                    }
                    b.push(0);
                    let signed = matches!(conv, b'd' | b'i');
                    let size = if conv == b'p' { Size::Long } else { size };
                    let v = if nil {
                        0
                    } else if signed {
                        super::string::strtol_base(b.as_ptr(), base as c_int, era == Era::C23) as u64
                    } else {
                        super::string::strtoul_base(b.as_ptr(), base as c_int, era == Era::C23)
                    };
                    store(args.next(place), size, v);
                    done += 1;
                }
                b'e' | b'E' | b'f' | b'F' | b'g' | b'G' | b'a' | b'A' => {
                    let Some(b) = r.float(max) else { break 'scan false };
                    if quiet {
                        continue;
                    }
                    let (text, neg, _) = flt::read(&b).unwrap_or((Text::Nan(Vec::new()), false, 0));
                    let p = args.next(place);
                    match size {
                        Size::Long => *p.cast::<f64>() = parse(&text, neg),
                        Size::LongDouble | Size::LongLong => *p.cast::<X87>() = parse(&text, neg),
                        _ => *p.cast::<f32>() = parse(&text, neg),
                    }
                    done += 1;
                }
                b's' | b'S' | b'c' | b'C' | b'[' => {
                    let wide = matches!(size, Size::Long | Size::LongLong) || matches!(conv, b'S' | b'C');
                    let mut set = Set { not: false, ranges: Vec::new() };
                    if conv == b'[' {
                        set.not = at(i) == b'^';
                        i += usize::from(set.not);
                        let start = i;
                        while i < f.len() && (at(i) != b']' || i == start) {
                            if at(i) == b'-' && i > start && i + 1 < f.len() && at(i + 1) != b']' {
                                set.ranges.push((f[i - 1], f[i + 1]));
                                i += 1;
                            } else {
                                set.ranges.push((f[i], f[i]));
                            }
                            i += 1;
                        }
                        if i >= f.len() {
                            break 'scan false;
                        }
                        i += 1;
                    }
                    let single = matches!(conv, b'c' | b'C');
                    let max = if single && width == 0 { 1 } else { max };
                    let ok = |c: u32| if single { true } else if conv == b'[' { set.has(c) } else { !space(c) };
                    let out = if wide || I::WIDE {
                        let Some(t) = wide_text(&mut r, max, ok) else {
                            fl::errno::set(84);
                            return -1;
                        };
                        t
                    } else {
                        let mut t = Vec::new();
                        while t.len() < max {
                            let Some(c) = r.accept(ok) else { break };
                            t.push(c);
                        }
                        t
                    };
                    if out.is_empty() {
                        // Nothing there, or nothing that fits?
                        let c = r.get();
                        if let Some(c) = c {
                            r.unget(c);
                        }
                        break 'scan c.is_none();
                    }
                    if !quiet {
                        if !store_text(&out, I::WIDE || wide, wide, !single, alloc, args.next(place)) {
                            fl::errno::set(12);
                            return -1;
                        }
                        done += 1;
                    }
                }
                _ => break 'scan false,
            }
        }
        false
    };
    if ended && done == 0 { -1 } else { done }
}
