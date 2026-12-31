//! Text for people and shells: wordexp, strfmon, fmtmsg, message catalogs (catgets) and getdate.

use super::flt;
use super::mathx::Real;
use super::num::{Class, Num};
use super::printf::{RawVa, Va};
use super::stdio;
use super::time::{self, Tm};
use super::umem;
use crate::fl;
use crate::fl::sys::{sc1, sc3};
use alloc::format;
use alloc::vec::Vec;
use core::ffi::c_void;
use core::ptr;

type c_char = u8;
type c_int = i32;
type size_t = usize;

extern "C" {
    fn getenv(n: *const c_char) -> *mut c_char;
    fn setenv(n: *const c_char, v: *const c_char, o: c_int) -> c_int;
}
unsafe fn env(n: &[u8]) -> Option<&'static [u8]> {
    let mut k = n.to_vec();
    k.push(0);
    let v = getenv(k.as_ptr());
    (!v.is_null()).then(|| fl::mem::cstr(v))
}
fn read(path: &[u8], most: usize) -> Vec<u8> {
    let mut p = path.to_vec();
    p.push(0);
    let mut size = 1 << 14;
    loop {
        let mut v = alloc::vec![0u8; size];
        // SAFETY: the path ends with a NUL.
        let n = unsafe { fl::resolve::read_file(&p, &mut v) };
        if n < size || size >= most {
            v.truncate(n);
            return v;
        }
        size *= 4;
    }
}

// --- wordexp -------------------------------------------------------------------------------------------

#[repr(C)]
pub struct Words {
    count: size_t,
    list: *mut *mut c_char,
    offs: size_t,
}
const DOOFFS: c_int = 1;
const APPEND: c_int = 2;
const NOCMD: c_int = 4;
const REUSE: c_int = 8;
const SHOWERR: c_int = 16;
const UNDEF: c_int = 32;

const NOSPACE: c_int = 1;
const BADCHAR: c_int = 2;
const BADVAL: c_int = 3;
const CMDSUB: c_int = 4;
const SYNTAX: c_int = 5;

/// Words being made. Each byte remembers whether it was quoted.
struct Expand {
    flags: c_int,
    words: Vec<Vec<u8>>,
    word: Vec<(u8, bool)>,
    /// Something was there, if only a pair of quotes.
    begun: bool,
    ifs: Vec<u8>,
}
type Res<T> = Result<T, c_int>;

fn is_name(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}
impl Expand {
    /// The word is complete: file names for it, if it has wildcards.
    unsafe fn finish(&mut self) -> Res<()> {
        if !self.begun {
            return Ok(());
        }
        self.begun = false;
        let w = core::mem::take(&mut self.word);
        let plain: Vec<u8> = w.iter().map(|c| c.0).collect();
        if !w.iter().any(|(c, q)| !q && matches!(c, b'*' | b'?' | b'[')) {
            self.words.push(plain);
            return Ok(());
        }
        let mut pattern = Vec::new();
        for (c, q) in w {
            if q && matches!(c, b'*' | b'?' | b'[' | b']' | b'\\') {
                pattern.push(b'\\');
            }
            pattern.push(c);
        }
        pattern.push(0);
        match super::pattern::names(pattern.as_ptr()) {
            Some(v) if !v.is_empty() => self.words.extend(v),
            Some(_) => self.words.push(plain),
            None => return Err(NOSPACE),
        }
        Ok(())
    }
    /// A result that is not quoted splits into words at IFS.
    unsafe fn add_split(&mut self, s: &[u8]) -> Res<()> {
        let ifs = self.ifs.clone();
        // Wildcards in a result mean nothing, unless the word has one of its own already.
        let plain = !self.word.iter().any(|(c, q)| !q && matches!(c, b'*' | b'?' | b'['));
        let blank = |c: u8| ifs.contains(&c) && matches!(c, b' ' | b'\t' | b'\n');
        let mut i = 0;
        while i < s.len() {
            if !ifs.contains(&s[i]) {
                self.word.push((s[i], plain));
                self.begun = true;
                i += 1;
                continue;
            }
            // Blanks around at most one other separator.
            let had = self.begun;
            while i < s.len() && blank(s[i]) {
                i += 1;
            }
            let other = i < s.len() && ifs.contains(&s[i]);
            if other {
                i += 1;
                while i < s.len() && blank(s[i]) {
                    i += 1;
                }
            }
            if other && !had {
                self.words.push(Vec::new());
            }
            self.finish()?;
        }
        Ok(())
    }
    unsafe fn add(&mut self, s: &[u8], quoted: bool) -> Res<()> {
        if !quoted {
            return self.add_split(s);
        }
        self.word.extend(s.iter().map(|c| (*c, true)));
        self.begun = true;
        Ok(())
    }
    unsafe fn all(&mut self, s: &[u8]) -> Res<()> {
        let mut i = 0;
        while i < s.len() {
            match s[i] {
                b'\\' => {
                    let c = *s.get(i + 1).ok_or(SYNTAX)?;
                    i += 2;
                    if c != b'\n' {
                        self.add(&[c], true)?;
                    }
                }
                b'$' => self.dollar(s, &mut i, false)?,
                b'`' => self.backtick(s, &mut i, false)?,
                b'"' => {
                    self.begun = true;
                    i += 1;
                    self.quotes(s, &mut i)?;
                }
                b'\'' => {
                    let n = s[i + 1..].iter().position(|c| *c == b'\'').ok_or(SYNTAX)?;
                    self.add(&s[i + 1..i + 1 + n], true)?;
                    i += n + 2;
                }
                b'~' if !self.begun => self.tilde(s, &mut i)?,
                b' ' | b'\t' => {
                    self.finish()?;
                    i += 1;
                }
                b'\n' | b'|' | b'&' | b';' | b'<' | b'>' | b'(' | b')' | b'{' | b'}' => return Err(BADCHAR),
                c => {
                    self.word.push((c, false));
                    self.begun = true;
                    i += 1;
                }
            }
        }
        self.finish()
    }
    unsafe fn quotes(&mut self, s: &[u8], i: &mut usize) -> Res<()> {
        loop {
            match *s.get(*i).ok_or(SYNTAX)? {
                b'"' => {
                    *i += 1;
                    return Ok(());
                }
                b'$' => self.dollar(s, i, true)?,
                b'`' => self.backtick(s, i, true)?,
                b'\\' => {
                    let c = *s.get(*i + 1).ok_or(SYNTAX)?;
                    *i += 2;
                    match c {
                        b'\n' => {}
                        b'$' | b'`' | b'"' | b'\\' => self.add(&[c], true)?,
                        c => self.add(&[b'\\', c], true)?,
                    }
                }
                c => {
                    self.add(&[c], true)?;
                    *i += 1;
                }
            }
        }
    }
    unsafe fn tilde(&mut self, s: &[u8], i: &mut usize) -> Res<()> {
        let rest = &s[*i + 1..];
        let n = rest.iter().position(|c| matches!(c, b'/' | b':' | b' ' | b'\t' | b'\n')).unwrap_or(rest.len());
        let user = &rest[..n];
        if user.iter().any(|c| matches!(c, b'\\' | b'$' | b'"' | b'\'' | b'`')) {
            self.word.push((b'~', false));
            self.begun = true;
            *i += 1;
            return Ok(());
        }
        let home = if user.is_empty() { env(b"HOME").map(<[u8]>::to_vec).or_else(|| super::users::home(None)) } else { super::users::home(Some(user)) };
        match home {
            Some(h) => self.add(&h, true)?,
            None => {
                self.word.push((b'~', false));
                self.word.extend(user.iter().map(|c| (*c, false)));
                self.begun = true;
            }
        }
        *i += n + 1;
        Ok(())
    }
    unsafe fn backtick(&mut self, s: &[u8], i: &mut usize, quoted: bool) -> Res<()> {
        let mut cmd = Vec::new();
        *i += 1;
        loop {
            let c = *s.get(*i).ok_or(SYNTAX)?;
            *i += 1;
            match c {
                b'`' => break,
                b'\\' if matches!(s.get(*i), Some(b'`' | b'\\' | b'$')) || quoted && s.get(*i) == Some(&b'"') => {
                    cmd.push(s[*i]);
                    *i += 1;
                }
                c => cmd.push(c),
            }
        }
        let out = self.command(&cmd)?;
        self.add(&out, quoted)
    }
    /// The output of a command, without the new lines at its end.
    unsafe fn command(&mut self, cmd: &[u8]) -> Res<Vec<u8>> {
        if self.flags & NOCMD != 0 {
            return Err(CMDSUB);
        }
        if cmd.is_empty() {
            return Ok(Vec::new());
        }
        let (mut out, status) = shell(cmd, false, self.flags & SHOWERR != 0).ok_or(NOSPACE)?;
        if status != 0 && out.is_empty() && shell(cmd, true, false).is_some_and(|r| r.1 != 0) {
            return Err(SYNTAX);
        }
        while out.last() == Some(&b'\n') {
            out.pop();
        }
        Ok(out)
    }
    /// `$` and what follows it.
    unsafe fn dollar(&mut self, s: &[u8], i: &mut usize, quoted: bool) -> Res<()> {
        let at = *i + 1;
        match s.get(at) {
            Some(b'(') if s.get(at + 1) == Some(&b'(') => {
                // Arithmetic, if it ends with two parentheses.
                if let Some(end) = closing(s, at + 1).filter(|e| s.get(e + 1) == Some(&b')')) {
                    let e = self.inside(&s[at + 2..end])?;
                    *i = end + 2;
                    let v = arithmetic(&e)?;
                    return self.add(format!("{v}").as_bytes(), quoted);
                }
                self.parens(s, i, quoted)
            }
            Some(b'(') => self.parens(s, i, quoted),
            Some(b'[') => {
                let n = s[at..].iter().position(|c| *c == b']').ok_or(SYNTAX)?;
                let e = self.inside(&s[at + 1..at + n])?;
                *i = at + n + 1;
                let v = arithmetic(&e)?;
                self.add(format!("{v}").as_bytes(), quoted)
            }
            Some(b'{') => self.braces(s, i, quoted),
            Some(c) if c.is_ascii_alphabetic() || *c == b'_' => {
                let n = s[at..].iter().take_while(|c| is_name(**c)).count();
                *i = at + n;
                self.variable(&s[at..at + n], quoted)
            }
            Some(b'0'..=b'9' | b'$' | b'#' | b'*' | b'@' | b'?' | b'-' | b'!') => {
                *i = at + 1;
                self.variable(&s[at..=at], quoted)
            }
            _ => {
                *i = at;
                self.add(b"$", true)
            }
        }
    }
    unsafe fn parens(&mut self, s: &[u8], i: &mut usize, quoted: bool) -> Res<()> {
        let end = closing(s, *i + 1).ok_or(SYNTAX)?;
        let out = self.command(&s[*i + 2..end])?;
        *i = end + 1;
        self.add(&out, quoted)
    }
    /// Expand something that is not a word of its own.
    unsafe fn inside(&self, s: &[u8]) -> Res<Vec<u8>> {
        let mut e = Expand { flags: self.flags, words: Vec::new(), word: Vec::new(), begun: false, ifs: Vec::new() };
        let mut i = 0;
        while i < s.len() {
            match s[i] {
                b'$' => e.dollar(s, &mut i, true)?,
                b'`' => e.backtick(s, &mut i, true)?,
                b'"' => {
                    i += 1;
                    e.quotes(s, &mut i)?;
                }
                b'\'' => {
                    let n = s[i + 1..].iter().position(|c| *c == b'\'').ok_or(SYNTAX)?;
                    e.add(&s[i + 1..i + 1 + n], true)?;
                    i += n + 2;
                }
                b'\\' if i + 1 < s.len() => {
                    e.add(&[s[i + 1]], true)?;
                    i += 2;
                }
                b'~' if i == 0 => e.tilde(s, &mut i)?,
                c => {
                    e.add(&[c], true)?;
                    i += 1;
                }
            }
        }
        Ok(e.word.iter().map(|c| c.0).collect())
    }
    unsafe fn value(&self, name: &[u8]) -> Option<Vec<u8>> {
        let (n, v) = super::start::args();
        let args = core::slice::from_raw_parts(v, n.max(0) as usize);
        match name {
            b"$" => Some(format!("{}", fl::sys::sc0(39)).into_bytes()),
            b"#" => Some(format!("{}", args.len().saturating_sub(1)).into_bytes()),
            b"*" | b"@" => Some(args.iter().skip(1).map(|a| fl::mem::cstr(*a)).collect::<Vec<_>>().join(&b' ')),
            [b'0'..=b'9', ..] => {
                let n: usize = core::str::from_utf8(name).ok()?.parse().ok()?;
                args.get(n).map(|a| fl::mem::cstr(*a).to_vec())
            }
            n => env(n).map(<[u8]>::to_vec),
        }
    }
    unsafe fn variable(&mut self, name: &[u8], quoted: bool) -> Res<()> {
        match self.value(name) {
            Some(v) => self.add(&v, quoted),
            None if self.flags & UNDEF != 0 => Err(BADVAL),
            None => Ok(()),
        }
    }
    unsafe fn braces(&mut self, s: &[u8], i: &mut usize, quoted: bool) -> Res<()> {
        // The closing brace, past quotes and nested expansions.
        let start = *i + 2;
        let (mut at, mut depth) = (start, 1);
        while depth > 0 {
            match *s.get(at).ok_or(SYNTAX)? {
                b'\\' => at += 1,
                b'\'' if !quoted => at += 1 + s[at + 1..].iter().position(|c| *c == b'\'').ok_or(SYNTAX)?,
                b'{' if s[at - 1] == b'$' => depth += 1,
                b'}' => depth -= 1,
                _ => {}
            }
            at += 1;
        }
        let b = &s[start..at - 1];
        *i = at;
        if b.len() > 1 && b[0] == b'#' {
            let n = self.value(&b[1..]).map_or(0, |v| v.len());
            return self.add(format!("{n}").as_bytes(), quoted);
        }
        let n = if b.first().is_some_and(|c| c.is_ascii_alphabetic() || *c == b'_') { b.iter().take_while(|c| is_name(**c)).count() } else { b.iter().take_while(|c| c.is_ascii_digit()).count().max(usize::from(matches!(b.first(), Some(b'$' | b'*' | b'@' | b'#')))) };
        if n == 0 {
            return Err(SYNTAX);
        }
        let (name, rest) = b.split_at(n);
        let v = self.value(name);
        if rest.is_empty() {
            return self.variable(name, quoted);
        }
        let colon = rest[0] == b':';
        let op = *rest.get(usize::from(colon)).ok_or(SYNTAX)?;
        let mut word = &rest[usize::from(colon) + 1..];
        let set = v.as_ref().is_some_and(|v| !colon || !v.is_empty());
        match op {
            b'-' | b'=' | b'?' | b'+' => {
                if op == b'+' {
                    if set {
                        let w = self.inside(word)?;
                        return self.add(&w, quoted);
                    }
                    return Ok(());
                }
                if set {
                    return self.add(&v.unwrap_or_default(), quoted);
                }
                let mut w = self.inside(word)?;
                if op == b'?' {
                    let m = [name, b": ", if w.is_empty() { b"parameter null or not set" } else { &w[..] }, b"\n"].concat();
                    sc3(1, 2, m.as_ptr() as usize, m.len());
                    return Ok(());
                }
                if op == b'=' {
                    let mut k = name.to_vec();
                    k.push(0);
                    w.push(0);
                    setenv(k.as_ptr(), w.as_ptr(), 1);
                    w.pop();
                }
                self.add(&w, quoted)
            }
            b'#' | b'%' if !colon => {
                let long = word.first() == Some(&op);
                word = &word[usize::from(long)..];
                let mut pat = self.inside(word)?;
                pat.push(0);
                let v = match v {
                    Some(v) => v,
                    None if self.flags & UNDEF != 0 => return Err(BADVAL),
                    None => return Ok(()),
                };
                let cut = |k: usize| if op == b'#' { (&v[..k], &v[k..]) } else { (&v[v.len() - k..], &v[..v.len() - k]) };
                let hit = |k: &usize| {
                    let mut t = cut(*k).0.to_vec();
                    t.push(0);
                    super::pattern::fnmatch(pat.as_ptr(), t.as_ptr(), 0) == 0
                };
                let k = if long { (0..=v.len()).rev().find(hit) } else { (0..=v.len()).find(hit) };
                let left = k.map_or(&v[..], |k| cut(k).1);
                self.add(left, quoted)
            }
            _ => Err(SYNTAX),
        }
    }
}
/// The parenthesis that closes the one at `i`.
fn closing(s: &[u8], i: usize) -> Option<usize> {
    let (mut depth, mut at) = (0, i);
    while at < s.len() {
        match s[at] {
            b'\\' => at += 1,
            q @ (b'\'' | b'"') => at += 1 + s[at + 1..].iter().position(|c| *c == q)?,
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(at);
                }
            }
            _ => {}
        }
        at += 1;
    }
    None
}
/// + - * / and parentheses on whole numbers.
fn arithmetic(s: &[u8]) -> Res<i64> {
    fn skip(s: &[u8], i: &mut usize) {
        while s.get(*i).is_some_and(u8::is_ascii_whitespace) {
            *i += 1;
        }
    }
    fn unit(s: &[u8], i: &mut usize) -> Res<i64> {
        skip(s, i);
        match s.get(*i) {
            Some(b'(') => {
                *i += 1;
                let v = sum(s, i)?;
                skip(s, i);
                if s.get(*i) != Some(&b')') {
                    return Err(SYNTAX);
                }
                *i += 1;
                Ok(v)
            }
            Some(b'-') => {
                *i += 1;
                Ok(unit(s, i)?.wrapping_neg())
            }
            Some(b'+') => {
                *i += 1;
                unit(s, i)
            }
            Some(c) if c.is_ascii_digit() => {
                let (base, from) = match s[*i..] {
                    [b'0', b'x' | b'X', ..] => (16, 2),
                    [b'0', b'0'..=b'7', ..] => (8, 1),
                    _ => (10, 0),
                };
                let n = s[*i + from..].iter().take_while(|c| (**c as char).is_digit(base)).count();
                let t = core::str::from_utf8(&s[*i + from..*i + from + n]).map_err(|_| SYNTAX)?;
                *i += from + n;
                i64::from_str_radix(t, base).map_err(|_| SYNTAX)
            }
            _ => Err(SYNTAX),
        }
    }
    fn product(s: &[u8], i: &mut usize) -> Res<i64> {
        let mut v = unit(s, i)?;
        loop {
            skip(s, i);
            match s.get(*i) {
                Some(b'*') => {
                    *i += 1;
                    v = v.wrapping_mul(unit(s, i)?);
                }
                Some(b'/') => {
                    *i += 1;
                    v = v.checked_div(unit(s, i)?).ok_or(SYNTAX)?;
                }
                _ => return Ok(v),
            }
        }
    }
    fn sum(s: &[u8], i: &mut usize) -> Res<i64> {
        let mut v = product(s, i)?;
        loop {
            skip(s, i);
            match s.get(*i) {
                Some(b'+') => {
                    *i += 1;
                    v = v.wrapping_add(product(s, i)?);
                }
                Some(b'-') => {
                    *i += 1;
                    v = v.wrapping_sub(product(s, i)?);
                }
                _ => return Ok(v),
            }
        }
    }
    let mut i = 0;
    skip(s, &mut i);
    if i == s.len() {
        return Ok(0);
    }
    let v = sum(s, &mut i)?;
    skip(s, &mut i);
    if i == s.len() { Ok(v) } else { Err(SYNTAX) }
}
/// Run a command with sh: its output and status. `check` only looks at the syntax.
unsafe fn shell(cmd: &[u8], check: bool, show: bool) -> Option<(Vec<u8>, c_int)> {
    let mut c = cmd.to_vec();
    c.push(0);
    let mut p = [0i32; 2];
    if fl::sys::sc2(293, p.as_mut_ptr() as usize, 0o2000000) < 0 {
        return None;
    }
    let argv = [b"sh\0".as_ptr(), if check { b"-nc\0".as_ptr() } else { b"-c\0".as_ptr() }, c.as_ptr(), ptr::null()];
    let pid = fl::process::fork();
    if pid == 0 {
        fl::sys::sc2(33, p[1] as usize, 1);
        if !show {
            let null = sc3(2, b"/dev/null\0".as_ptr() as usize, 1, 0);
            fl::sys::sc2(33, null as usize, 2);
        }
        fl::process::execve(b"/bin/sh\0".as_ptr().cast(), argv.as_ptr().cast(), (*fl::env::CELL).cast());
        fl::start::_exit(127);
    }
    sc1(3, p[1] as usize);
    let mut out = Vec::new();
    let mut b = [0u8; 4096];
    loop {
        let n = sc3(0, p[0] as usize, b.as_mut_ptr() as usize, 4096);
        if n == -4 {
            continue;
        }
        if n <= 0 {
            break;
        }
        out.extend_from_slice(&b[..n as usize]);
    }
    sc1(3, p[0] as usize);
    if pid < 0 {
        return None;
    }
    let mut st = 0;
    while fl::sys::sc4(61, pid as usize, ptr::addr_of_mut!(st) as usize, 0, 0) == -4 {}
    Some((out, st))
}
#[no_mangle]
pub unsafe extern "C" fn wordexp(s: *const c_char, w: *mut Words, flags: c_int) -> c_int {
    if flags & REUSE != 0 {
        wordfree(w);
    }
    let offs = if flags & DOOFFS != 0 { (*w).offs } else { 0 };
    let append = flags & APPEND != 0;
    if !append {
        (*w).count = 0;
        (*w).list = ptr::null_mut();
        (*w).offs = offs;
    }
    let ifs = env(b"IFS").map_or_else(|| b" \t\n".to_vec(), <[u8]>::to_vec);
    let mut e = Expand { flags, words: Vec::new(), word: Vec::new(), begun: false, ifs };
    let r = e.all(fl::mem::cstr(s));
    if let Err(code) = r {
        // Out of memory keeps what there is; anything else leaves the structure as it was.
        if code != NOSPACE {
            return code;
        }
    }
    let old = (*w).count;
    let list = umem::realloc((*w).list.cast(), 8 * (offs + old + e.words.len() + 1)).cast::<*mut c_char>();
    if list.is_null() {
        return NOSPACE;
    }
    if !append || (*w).list.is_null() {
        for i in 0..offs {
            *list.add(i) = ptr::null_mut();
        }
    }
    for (i, x) in e.words.iter().enumerate() {
        let c = umem::malloc(x.len() + 1).cast::<u8>();
        if c.is_null() {
            return NOSPACE;
        }
        ptr::copy_nonoverlapping(x.as_ptr(), c, x.len());
        *c.add(x.len()) = 0;
        *list.add(offs + old + i) = c;
    }
    *list.add(offs + old + e.words.len()) = ptr::null_mut();
    (*w).list = list;
    (*w).count = old + e.words.len();
    r.err().unwrap_or(0)
}
#[no_mangle]
pub unsafe extern "C" fn wordfree(w: *mut Words) {
    if w.is_null() || (*w).list.is_null() {
        return;
    }
    let mut p = (*w).list.add((*w).offs);
    while !(*p).is_null() {
        umem::free((*p).cast());
        p = p.add(1);
    }
    umem::free((*w).list.cast());
    (*w).list = ptr::null_mut();
}

// --- strfmon ----------------------------------------------------------------------------------------------

/// Money, by the C locale: no currency sign, no grouping, two digits behind the point.
unsafe fn money(b: *mut c_char, n: size_t, f: &[u8], va: &mut Va) -> isize {
    let mut o: Vec<u8> = Vec::new();
    let mut i = 0;
    let bad = |e: c_int| {
        fl::errno::set(e);
        -1
    };
    while i < f.len() {
        if f[i] != b'%' {
            o.push(f[i]);
            i += 1;
            continue;
        }
        i += 1;
        if f.get(i) == Some(&b'%') {
            o.push(b'%');
            i += 1;
            continue;
        }
        let (mut fill, mut paren, mut plus, mut left) = (b' ', false, false, false);
        loop {
            match f.get(i) {
                Some(b'=') => {
                    i += 1;
                    fill = f.get(i).copied().unwrap_or(0);
                    if fill == 0 {
                        return bad(22);
                    }
                }
                Some(b'^' | b'!') => {}
                Some(b'+') if !paren && !plus => plus = true,
                Some(b'(') if !paren && !plus => paren = true,
                Some(b'+' | b'(') => return bad(22),
                Some(b'-') => left = true,
                _ => break,
            }
            i += 1;
        }
        let mut number = || {
            let mut v = None;
            while let Some(c) = f.get(i).filter(|c| c.is_ascii_digit()) {
                v = Some(v.unwrap_or(0usize).saturating_mul(10).saturating_add((c - b'0').into()));
                i += 1;
            }
            v
        };
        let width = number().unwrap_or(0);
        let whole = if f.get(i) == Some(&b'#') {
            i += 1;
            let mut v = 0usize;
            while let Some(c) = f.get(i).filter(|c| c.is_ascii_digit()) {
                v = v * 10 + usize::from(c - b'0');
                i += 1;
            }
            Some(v)
        } else {
            None
        };
        let prec = if f.get(i) == Some(&b'.') {
            i += 1;
            if !f.get(i).is_some_and(u8::is_ascii_digit) {
                return bad(22);
            }
            let mut v = 0usize;
            while let Some(c) = f.get(i).filter(|c| c.is_ascii_digit()) {
                v = v * 10 + usize::from(c - b'0');
                i += 1;
            }
            v
        } else {
            2
        };
        let long = f.get(i) == Some(&b'L');
        i += usize::from(long);
        if !matches!(f.get(i), Some(b'i' | b'n')) {
            return bad(22);
        }
        i += 1;
        let x: Num = if long { va.ld().split() } else { va.dbl().split() };
        let digits = match x.class {
            Class::Nan => b"nan".to_vec(),
            Class::Inf => b"inf".to_vec(),
            _ => flt::fixed(x, prec, (super::math::fegetround() >> 10) as u8),
        };
        let mut t = Vec::new();
        let (open, close): (&[u8], &[u8]) = match (x.neg, paren) {
            (true, true) => (b"(", b")"),
            (true, false) => (b"-", b""),
            // With a fixed width in front, positive numbers line up with negative ones.
            (false, _) if whole.is_some() => (b" ", b""),
            _ => (b"", b""),
        };
        t.extend_from_slice(open);
        let int = digits.iter().position(|c| *c == b'.').unwrap_or(digits.len());
        for _ in int..whole.unwrap_or(0) {
            t.push(fill);
        }
        t.extend_from_slice(&digits);
        t.extend_from_slice(close);
        let pad = width.saturating_sub(t.len());
        if left {
            t.resize(t.len() + pad, b' ');
        } else {
            t.splice(0..0, core::iter::repeat_n(b' ', pad));
        }
        o.extend(t);
    }
    if o.len() >= n {
        return bad(7);
    }
    ptr::copy_nonoverlapping(o.as_ptr(), b, o.len());
    *b.add(o.len()) = 0;
    o.len() as isize
}
#[no_mangle]
pub unsafe extern "C" fn strfmon(b: *mut c_char, n: size_t, f: *const c_char, mut args: ...) -> isize {
    money(b, n, fl::mem::cstr(f), &mut Va(ptr::addr_of_mut!(args).cast::<RawVa>()))
}
#[no_mangle]
pub unsafe extern "C" fn strfmon_l(b: *mut c_char, n: size_t, _l: *mut c_void, f: *const c_char, mut args: ...) -> isize {
    money(b, n, fl::mem::cstr(f), &mut Va(ptr::addr_of_mut!(args).cast::<RawVa>()))
}
// --- fmtmsg ---------------------------------------------------------------------------------------------------

static mut SEVERITIES: Vec<(c_int, Vec<u8>)> = Vec::new();
#[no_mangle]
pub unsafe extern "C" fn addseverity(level: c_int, name: *const c_char) -> c_int {
    if level <= 4 {
        return -1;
    }
    let l = &mut *ptr::addr_of_mut!(SEVERITIES);
    let at = l.iter().position(|x| x.0 == level);
    match (at, name.is_null()) {
        (None, true) => return -1,
        (Some(i), true) => {
            l.remove(i);
        }
        (Some(i), false) => l[i].1 = fl::mem::cstr(name).to_vec(),
        (None, false) => l.push((level, fl::mem::cstr(name).to_vec())),
    }
    0
}
#[no_mangle]
pub unsafe extern "C" fn fmtmsg(class: i64, label: *const c_char, severity: c_int, text: *const c_char, action: *const c_char, tag: *const c_char) -> c_int {
    let part = |p: *const c_char| (!p.is_null()).then(|| fl::mem::cstr(p));
    if let Some(l) = part(label) {
        let colon = l.iter().position(|c| *c == b':');
        if !colon.is_some_and(|i| i <= 10 && l.len() - i - 1 <= 14) {
            return -1;
        }
    }
    let own;
    let level: &[u8] = match severity {
        0 => b"",
        1 => b"HALT",
        2 => b"ERROR",
        3 => b"WARNING",
        4 => b"INFO",
        s => {
            own = (*ptr::addr_of!(SEVERITIES)).iter().find(|x| x.0 == s).map(|x| x.1.clone());
            match &own {
                Some(n) => n,
                None => return -1,
            }
        }
    };
    // MSGVERB says which parts go to standard error.
    let names: [&[u8]; 5] = [b"label", b"severity", b"text", b"action", b"tag"];
    let mut shown = [true; 5];
    if let Some(v) = env(b"MSGVERB").filter(|v| !v.is_empty()) {
        let list: Vec<&[u8]> = v.split(|c| *c == b':').collect();
        if list.iter().all(|x| names.contains(x)) {
            shown = names.map(|n| list.contains(&n));
        }
    }
    let make = |on: [bool; 5]| {
        let l = part(label).filter(|_| on[0]);
        let s = (severity != 0 && on[1]).then_some(level);
        let t = part(text).filter(|_| on[2]);
        let a = part(action).filter(|_| on[3]);
        let g = part(tag).filter(|_| on[4]);
        let mut o = Vec::new();
        o.extend_from_slice(l.unwrap_or(b""));
        if l.is_some() && (s.is_some() || t.is_some() || a.is_some() || g.is_some()) {
            o.extend_from_slice(b": ");
        }
        o.extend_from_slice(s.unwrap_or(b""));
        if s.is_some() && (t.is_some() || a.is_some() || g.is_some()) {
            o.extend_from_slice(b": ");
        }
        o.extend_from_slice(t.unwrap_or(b""));
        if t.is_some() && (a.is_some() || g.is_some()) {
            o.push(b'\n');
        }
        if let Some(a) = a {
            o.extend_from_slice(b"TO FIX: ");
            o.extend_from_slice(a);
        }
        if a.is_some() && g.is_some() {
            o.extend_from_slice(b"  ");
        }
        o.extend_from_slice(g.unwrap_or(b""));
        o.push(b'\n');
        o
    };
    let mut r = 0;
    if class & 0x100 != 0 {
        let m = make(shown);
        let f = stdio::stderr_file();
        let _l = stdio::locked(f);
        if stdio::put_bytes(f, &m) < m.len() {
            r |= 1;
        }
    }
    if class & 0x200 != 0 {
        let m = make([true; 5]);
        let fd = sc3(2, b"/dev/console\0".as_ptr() as usize, 0o2000401, 0);
        if fd < 0 || sc3(1, fd as usize, m.as_ptr() as usize, m.len()) < 0 {
            r |= 4;
        }
        if fd >= 0 {
            sc1(3, fd as usize);
        }
    }
    if r == 5 { -1 } else { r }
}

// --- message catalogs -------------------------------------------------------------------------------------------

/// A catalog as gencat writes it.
struct Catalog {
    data: Vec<u8>,
    size: usize,
    depth: usize,
}
impl Catalog {
    fn new(data: Vec<u8>) -> Option<Catalog> {
        let n = |i: usize| Some(u32::from_le_bytes(data.get(4 * i..4 * i + 4)?.try_into().ok()?) as usize);
        let (magic, size, depth) = (n(0)?, n(1)?, n(2)?);
        (magic == 0x9604_08de && size > 0 && data.len() >= 12 + size.checked_mul(depth)?.checked_mul(24)?).then_some(Catalog { data, size, depth })
    }
    fn get(&self, set: u32, msg: u32) -> Option<&[u8]> {
        let n = |i: usize| u32::from_le_bytes(self.data[12 + 4 * i..16 + 4 * i].try_into().unwrap_or([0; 4]));
        let mut i = (set.wrapping_mul(msg) as usize % self.size) * 3;
        for _ in 0..self.depth {
            if n(i) == set && n(i + 1) == msg {
                // The tables are there twice, once for each byte order.
                let at = 12 + self.size * self.depth * 24 + n(i + 2) as usize;
                return self.data.get(at..).filter(|t| t.contains(&0));
            }
            i += self.size * 3;
        }
        None
    }
}
const NO_CATALOG: *mut Catalog = usize::MAX as *mut Catalog;
#[no_mangle]
pub unsafe extern "C" fn catopen(name: *const c_char, flag: c_int) -> *mut c_void {
    let name = fl::mem::cstr(name);
    let open = |p: &[u8]| Catalog::new(read(p, 1 << 26));
    let c = if name.contains(&b'/') {
        open(name)
    } else {
        let lang = if flag == 1 {
            fl::mem::cstr(super::locale::setlocale(5, ptr::null())).to_vec()
        } else {
            env(b"LANG").unwrap_or(b"C").to_vec()
        };
        let lang = if lang.is_empty() || lang.contains(&b'/') { b"C".to_vec() } else { lang };
        let default = b"/usr/share/locale/%L/%N:/usr/share/locale/%L/LC_MESSAGES/%N:/usr/share/locale/%l/%N:/usr/share/locale/%l/LC_MESSAGES/%N";
        let path = env(b"NLSPATH").map_or_else(|| default.to_vec(), |p| [p, b":", default].concat());
        let cut = |s: &[u8], at: &[u8]| s.iter().position(|c| at.contains(c)).unwrap_or(s.len());
        path.split(|c| *c == b':').find_map(|p| {
            let mut o = Vec::new();
            let mut i = 0;
            while i < p.len() {
                if p[i] == b'%' && i + 1 < p.len() {
                    i += 1;
                    let l = &lang[..cut(&lang, b"_.@")];
                    match p[i] {
                        b'N' => o.extend_from_slice(name),
                        b'L' => o.extend_from_slice(&lang),
                        b'l' => o.extend_from_slice(l),
                        b't' if lang.get(l.len()) == Some(&b'_') => {
                            let t = &lang[l.len() + 1..];
                            o.extend_from_slice(&t[..cut(t, b".@")]);
                        }
                        b'c' => {
                            let d = cut(&lang, b".");
                            if d < lang.len() {
                                let t = &lang[d + 1..];
                                o.extend_from_slice(&t[..cut(t, b"@")]);
                            }
                        }
                        b'%' => o.push(b'%'),
                        _ => {}
                    }
                } else {
                    o.push(p[i]);
                }
                i += 1;
            }
            if p.is_empty() {
                o = name.to_vec();
            }
            open(&o)
        })
    };
    match c {
        Some(c) => alloc::boxed::Box::into_raw(alloc::boxed::Box::new(c)).cast(),
        None => {
            fl::errno::set(2);
            NO_CATALOG.cast()
        }
    }
}
#[no_mangle]
pub unsafe extern "C" fn catgets(c: *const c_void, set: c_int, msg: c_int, other: *const c_char) -> *const c_char {
    if c.is_null() || c.cast_mut().cast() == NO_CATALOG || set < 0 {
        return other;
    }
    match (*c.cast::<Catalog>()).get(set as u32 + 1, msg as u32) {
        Some(t) => t.as_ptr(),
        None => {
            fl::errno::set(42); // ENOMSG
            other
        }
    }
}
#[no_mangle]
pub unsafe extern "C" fn catclose(c: *mut c_void) -> c_int {
    if c.is_null() || c.cast() == NO_CATALOG {
        fl::errno::set(9);
        return -1;
    }
    drop(alloc::boxed::Box::from_raw(c.cast::<Catalog>()));
    0
}

// --- getdate ----------------------------------------------------------------------------------------------------------

#[no_mangle]
pub static mut getdate_err: c_int = 0;
/// A date written in one of the ways the file $DATEMSK lists; what it leaves out is taken from now.
#[no_mangle]
pub unsafe extern "C" fn getdate_r(s: *const c_char, out: *mut Tm) -> c_int {
    let Some(path) = env(b"DATEMSK").filter(|p| !p.is_empty()) else { return 1 };
    let mut p = path.to_vec();
    p.push(0);
    let mut st = [0u64; 18];
    if fl::sys::sc2(4, p.as_ptr() as usize, st.as_mut_ptr() as usize) < 0 {
        return 3;
    }
    if st[3] as u32 & 0o170000 != 0o100000 {
        return 4;
    }
    let fd = sc3(2, p.as_ptr() as usize, 0o2000000, 0);
    if fd < 0 {
        return 2;
    }
    sc1(3, fd as usize);
    let mut date = fl::mem::cstr(s).trim_ascii().to_vec();
    date.push(0);
    const UNSET: c_int = c_int::MIN;
    let blank = || {
        let mut t: Tm = core::mem::zeroed();
        t.tm_isdst = -1;
        (t.tm_sec, t.tm_min, t.tm_hour, t.tm_mday, t.tm_mon, t.tm_year, t.tm_wday) = (UNSET, UNSET, UNSET, UNSET, UNSET, UNSET, UNSET);
        t
    };
    let mut hit = None;
    for l in read(path, 1 << 20).split(|c| *c == b'\n') {
        if l.is_empty() {
            continue;
        }
        let mut l = l.to_vec();
        l.push(0);
        let mut t = blank();
        let e = time::strptime(date.as_ptr(), l.as_ptr(), &mut t);
        if !e.is_null() && *e == 0 {
            hit = Some(t);
            break;
        }
    }
    let Some(mut t) = hit else { return 7 };
    let mut clock = [0i64; 2];
    fl::sys::sc2(228, 0, clock.as_mut_ptr() as usize);
    let mut now: Tm = core::mem::zeroed();
    time::localtime_r(&clock[0], &mut now);
    let has = |v: c_int| v != UNSET;
    // Only a week day: the next such day, today included.
    if has(t.tm_wday) && !has(t.tm_year) && !has(t.tm_mon) && !has(t.tm_mday) {
        t.tm_year = now.tm_year;
        t.tm_mon = now.tm_mon;
        t.tm_mday = now.tm_mday + (t.tm_wday - now.tm_wday + 7) % 7;
    }
    // Only a month: its first day, this year or the next.
    if has(t.tm_mon) && !has(t.tm_mday) {
        if !has(t.tm_year) {
            t.tm_year = now.tm_year + c_int::from(t.tm_mon < now.tm_mon);
        }
        t.tm_mday = 1;
        if has(t.tm_wday) {
            let mut first = Tm { tm_mday: 1, tm_hour: 12, tm_mon: t.tm_mon, tm_year: t.tm_year, tm_isdst: -1, ..core::mem::zeroed() };
            time::mktime(&mut first);
            t.tm_mday = 1 + (t.tm_wday - first.tm_wday + 7) % 7;
        }
    }
    if !has(t.tm_hour) && !has(t.tm_min) && !has(t.tm_sec) {
        (t.tm_hour, t.tm_min, t.tm_sec) = (now.tm_hour, now.tm_min, now.tm_sec);
    }
    for v in [&mut t.tm_hour, &mut t.tm_min, &mut t.tm_sec] {
        if *v == UNSET {
            *v = 0;
        }
    }
    // A time that has passed today is tomorrow's.
    if (0..=23).contains(&t.tm_hour) && !has(t.tm_mon) && !has(t.tm_mday) && !has(t.tm_year) && !has(t.tm_wday) {
        t.tm_mon = now.tm_mon;
        t.tm_year = now.tm_year;
        t.tm_mday = now.tm_mday + c_int::from((t.tm_hour, t.tm_min, t.tm_sec) < (now.tm_hour, now.tm_min, now.tm_sec));
    }
    if !has(t.tm_year) {
        t.tm_year = now.tm_year;
    }
    if !has(t.tm_mon) {
        t.tm_mon = now.tm_mon;
    }
    if !has(t.tm_mday) {
        t.tm_mday = now.tm_mday;
    }
    let last = [31, if (t.tm_year % 4 == 0 && t.tm_year % 100 != 0) || (t.tm_year + 1900) % 400 == 0 { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    let carried = t.tm_mon == now.tm_mon && t.tm_mday > now.tm_mday && t.tm_mday <= now.tm_mday + 7;
    if t.tm_mday > last[t.tm_mon.clamp(0, 11) as usize] && !carried {
        return 8;
    }
    if !has(t.tm_wday) {
        t.tm_wday = 0;
    }
    t.tm_isdst = -1;
    if time::mktime(&mut t) == -1 {
        return 8;
    }
    out.write(t);
    0
}
#[no_mangle]
pub unsafe extern "C" fn getdate(s: *const c_char) -> *mut Tm {
    static mut T: core::mem::MaybeUninit<Tm> = core::mem::MaybeUninit::uninit();
    let t = ptr::addr_of_mut!(T).cast::<Tm>();
    let e = getdate_r(s, t);
    if e != 0 {
        getdate_err = e;
        return ptr::null_mut();
    }
    t
}
