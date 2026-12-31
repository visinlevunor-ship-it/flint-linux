//! gettext: the translations of programs, from their message catalogs (.mo files).

use super::locale;
use crate::fl;
use alloc::vec::Vec;
use core::ptr;

type c_char = u8;
type c_int = i32;

const LC_MESSAGES: c_int = 5;
const LC_ALL: c_int = 6;

/// What bindtextdomain and bind_textdomain_codeset said about a domain
struct Binding {
    domain: Vec<u8>,
    dir: *const c_char,
    codeset: *const c_char,
}
struct Loaded {
    /// The directory, locale, category and domain
    key: Vec<u8>,
    catalog: Option<Catalog>,
}
struct Catalog {
    /// Sorted by the message as the program has it: up to the first NUL
    messages: Vec<(Vec<u8>, Vec<u8>)>,
    charset: Vec<u8>,
    plurals: Option<(u64, Vec<u8>)>,
    /// Translations that were handed out, by message and character set: they stay valid.
    given: Vec<(usize, Vec<u8>, &'static [u8])>,
}
static LOCK: fl::lock::Lock = fl::lock::Lock::new();
static mut BINDINGS: Vec<Binding> = Vec::new();
static mut LOADED: Vec<Loaded> = Vec::new();
static mut CURRENT: *const c_char = b"messages\0".as_ptr();

/// Programs count this up to have translations looked up again.
#[no_mangle]
pub static mut _nl_msg_cat_cntr: c_int = 0;
#[no_mangle]
pub static _nl_default_dirname: [u8; 18] = *b"/usr/share/locale\0";
#[no_mangle]
pub static _libc_intl_domainname: [u8; 5] = *b"libc\0";
/// glibc's list of bindings, of which only the debugger ever reads: ours is above.
#[no_mangle]
pub static mut _nl_domain_bindings: *mut core::ffi::c_void = ptr::null_mut();

fn keep(s: &[u8]) -> &'static [u8] {
    let mut v = s.to_vec();
    v.push(0);
    let v: &'static mut [u8] = v.leak();
    &v[..v.len() - 1]
}
unsafe fn env(n: &[u8]) -> Option<&'static [u8]> {
    let v = fl::env::getenv(n.as_ptr());
    (!v.is_null() && *v != 0).then(|| fl::mem::cstr(v))
}

#[no_mangle]
pub unsafe extern "C" fn textdomain(d: *const c_char) -> *mut c_char {
    let _g = LOCK.guard();
    if !d.is_null() {
        let n = fl::mem::cstr(d);
        if n != fl::mem::cstr(CURRENT) || n.is_empty() {
            CURRENT = if n.is_empty() { b"messages\0".as_ptr() } else { keep(n).as_ptr() };
        }
        _nl_msg_cat_cntr += 1;
    }
    CURRENT.cast_mut()
}
/// Change (or with NULL only ask for) one part of a domain's binding.
unsafe fn bind(d: *const c_char, new: *const c_char, which: impl Fn(&mut Binding) -> &mut *const c_char, unset: *const c_char) -> *mut c_char {
    if d.is_null() || *d == 0 {
        return ptr::null_mut();
    }
    let _g = LOCK.guard();
    let domain = fl::mem::cstr(d);
    let list = &mut *ptr::addr_of_mut!(BINDINGS);
    let at = list.iter().position(|b| b.domain == domain);
    if new.is_null() {
        return at.map(|i| *which(&mut list[i])).filter(|p| !p.is_null()).unwrap_or(unset).cast_mut();
    }
    let at = at.unwrap_or_else(|| {
        list.push(Binding { domain: domain.to_vec(), dir: ptr::null(), codeset: ptr::null() });
        list.len() - 1
    });
    let slot = which(&mut list[at]);
    let n = fl::mem::cstr(new);
    if slot.is_null() || fl::mem::cstr(*slot) != n {
        *slot = keep(n).as_ptr();
        _nl_msg_cat_cntr += 1;
    }
    (*slot).cast_mut()
}
#[no_mangle]
pub unsafe extern "C" fn bindtextdomain(d: *const c_char, dir: *const c_char) -> *mut c_char {
    bind(d, dir, |b| &mut b.dir, _nl_default_dirname.as_ptr())
}
#[no_mangle]
pub unsafe extern "C" fn bind_textdomain_codeset(d: *const c_char, cs: *const c_char) -> *mut c_char {
    bind(d, cs, |b| &mut b.codeset, ptr::null())
}

// --- the catalogs ----------------------------------------------------------------------------------------

fn header<'a>(text: &'a [u8], field: &[u8]) -> Option<&'a [u8]> {
    let at = text.windows(field.len()).position(|w| w == field)? + field.len();
    Some(&text[at..])
}
impl Catalog {
    fn parse(b: &[u8]) -> Option<Catalog> {
        let swap = match b.get(..4)? {
            [0xde, 0x12, 0x04, 0x95] => false,
            [0x95, 0x04, 0x12, 0xde] => true,
            _ => return None,
        };
        let n = |at: usize| -> Option<usize> {
            let v: [u8; 4] = b.get(at..at + 4)?.try_into().ok()?;
            Some(if swap { u32::from_be_bytes(v) } else { u32::from_le_bytes(v) } as usize)
        };
        let revision = n(4)?;
        if revision >> 16 > 1 {
            return None;
        }
        let (count, from, to) = (n(8)?, n(12)?, n(16)?);
        let mut messages = Vec::new();
        for i in 0..count {
            let text = |table: usize| -> Option<Vec<u8>> {
                let (len, at) = (n(table + 8 * i)?, n(table + 8 * i + 4)?);
                Some(b.get(at..at + len)?.to_vec())
            };
            messages.push((text(from)?, text(to)?));
        }
        // Messages with the width of this machine's numbers in them
        if revision & 0xffff >= 1 {
            let (segments, seg_table, count, from, to) = (n(28)?, n(32)?, n(36)?, n(40)?, n(44)?);
            let name = |i: usize| -> Option<&'static [u8]> {
                if i >= segments {
                    return None;
                }
                let (len, at) = (n(seg_table + 8 * i)?, n(seg_table + 8 * i + 4)?);
                let s = b.get(at..at + len)?;
                let s = s.strip_suffix(b"\0").unwrap_or(s);
                if s == b"I" {
                    return Some(b"I");
                }
                // PRId64 and the like
                let s = s.strip_prefix(b"PRI")?;
                let conv: &'static [u8] = match s.first()? {
                    b'd' => b"dld",
                    b'i' => b"ili",
                    b'o' => b"olo",
                    b'u' => b"ulu",
                    b'x' => b"xlx",
                    _ => b"XlX",
                };
                match &s[1..] {
                    b"64" | b"LEAST64" | b"FAST64" | b"FAST16" | b"FAST32" | b"MAX" | b"PTR" => Some(&conv[1..]),
                    b"8" | b"16" | b"32" | b"LEAST8" | b"LEAST16" | b"LEAST32" | b"FAST8" => Some(&conv[..1]),
                    _ => None,
                }
            };
            for i in 0..count {
                let text = |table: usize| -> Option<Vec<u8>> {
                    let mut at = n(table + 4 * i)?;
                    let mut text_at = n(at)?;
                    at += 4;
                    let mut v = Vec::new();
                    loop {
                        let (len, which) = (n(at)?, n(at + 4)?);
                        v.extend_from_slice(b.get(text_at..text_at + len)?);
                        text_at += len;
                        at += 8;
                        if which == 0xffff_ffff {
                            // Its own NUL at the end does not count.
                            v.pop();
                            return Some(v);
                        }
                        v.extend_from_slice(name(which)?);
                    }
                };
                if let (Some(a), Some(b)) = (text(from), text(to)) {
                    messages.push((a, b));
                }
            }
        }
        for m in &mut messages {
            if let Some(i) = m.0.iter().position(|c| *c == 0) {
                m.0.truncate(i);
            }
        }
        messages.sort_by(|a, b| a.0.cmp(&b.0));
        let (mut charset, mut plurals) = (Vec::new(), None);
        if let Ok(i) = messages.binary_search_by(|m| m.0[..].cmp(b"")) {
            let h = &messages[i].1;
            if let Some(c) = header(h, b"charset=") {
                charset = c.iter().take_while(|c| !c.is_ascii_whitespace()).copied().collect();
            }
            if let (Some(n), Some(p)) = (header(h, b"nplurals="), header(h, b"plural=")) {
                let n = n.trim_ascii_start().iter().take_while(|c| c.is_ascii_digit()).fold(0, |v: u64, c| v.wrapping_mul(10).wrapping_add(u64::from(c - b'0')));
                let e: Vec<u8> = p.iter().take_while(|c| !matches!(c, b';' | b'\n' | 0)).copied().collect();
                plurals = Some((n, e)).filter(|p| p.0 > 0 && Plural { s: &p.1, i: 0, n: 1 }.whole().is_some());
            }
        }
        Some(Catalog { messages, charset, plurals, given: Vec::new() })
    }
    /// The translation number `i` in the character set the program wants, all its forms
    unsafe fn give(&mut self, i: usize, to: &[u8]) -> &'static [u8] {
        if let Some(g) = self.given.iter().find(|g| g.0 == i && g.1 == to) {
            return g.2;
        }
        let t = &self.messages[i].1;
        let same = self.charset.is_empty() || to.is_empty() || self.charset.eq_ignore_ascii_case(to);
        let r = if same { None } else { convert(t, &self.charset, to) };
        let r = keep(r.as_deref().unwrap_or(t));
        self.given.push((i, to.to_vec(), r));
        r
    }
}
unsafe fn convert(t: &[u8], from: &[u8], to: &[u8]) -> Option<Vec<u8>> {
    let to = if to.contains(&b'/') { [to, b"\0"].concat() } else { [to, b"//TRANSLIT\0"].concat() };
    let cd = locale::iconv_open(to.as_ptr(), [from, b"\0"].concat().as_ptr());
    if cd as usize == usize::MAX {
        return None;
    }
    let mut out = alloc::vec![0u8; 4 * t.len() + 16];
    let (mut i, mut il, mut o, mut ol) = (t.as_ptr().cast_mut(), t.len(), out.as_mut_ptr(), out.len());
    let r = locale::iconv(cd, &mut i, &mut il, &mut o, &mut ol);
    locale::iconv_close(cd);
    out.truncate(out.len() - ol);
    (r != usize::MAX).then_some(out)
}

/// The rule for plurals: a C expression of n.
struct Plural<'a> {
    s: &'a [u8],
    i: usize,
    n: u64,
}
impl Plural<'_> {
    fn whole(mut self) -> Option<u64> {
        let v = self.choice(0)?;
        self.blank();
        (self.i == self.s.len()).then_some(v)
    }
    fn blank(&mut self) {
        while self.s.get(self.i).is_some_and(u8::is_ascii_whitespace) {
            self.i += 1;
        }
    }
    fn eat(&mut self, t: &[u8]) -> bool {
        self.blank();
        let yes = self.s[self.i..].starts_with(t);
        self.i += if yes { t.len() } else { 0 };
        yes
    }
    fn choice(&mut self, depth: usize) -> Option<u64> {
        let c = self.level(0, depth + 1)?;
        if !self.eat(b"?") {
            return Some(c);
        }
        let a = self.choice(depth + 1)?;
        if !self.eat(b":") {
            return None;
        }
        let b = self.choice(depth + 1)?;
        Some(if c != 0 { a } else { b })
    }
    fn level(&mut self, l: usize, depth: usize) -> Option<u64> {
        const OPS: [&[&[u8]]; 6] = [&[b"||"], &[b"&&"], &[b"==", b"!="], &[b"<=", b">=", b"<", b">"], &[b"+", b"-"], &[b"*", b"/", b"%"]];
        if depth > 100 {
            return None;
        }
        if l == OPS.len() {
            return self.single(depth);
        }
        let mut a = self.level(l + 1, depth + 1)?;
        while let Some(op) = OPS[l].iter().find(|o| self.eat(o)) {
            let b = self.level(l + 1, depth + 1)?;
            a = match *op {
                b"||" => u64::from(a != 0 || b != 0),
                b"&&" => u64::from(a != 0 && b != 0),
                b"==" => u64::from(a == b),
                b"!=" => u64::from(a != b),
                b"<=" => u64::from(a <= b),
                b">=" => u64::from(a >= b),
                b"<" => u64::from(a < b),
                b">" => u64::from(a > b),
                b"+" => a.wrapping_add(b),
                b"-" => a.wrapping_sub(b),
                b"*" => a.wrapping_mul(b),
                // Dividing by zero must not end the program.
                b"/" => a.checked_div(b).unwrap_or(0),
                _ => a.checked_rem(b).unwrap_or(0),
            };
        }
        Some(a)
    }
    fn single(&mut self, depth: usize) -> Option<u64> {
        if self.eat(b"!") {
            return Some(u64::from(self.level(6, depth + 1)? == 0));
        }
        if self.eat(b"(") {
            let v = self.choice(depth + 1)?;
            return self.eat(b")").then_some(v);
        }
        if self.eat(b"n") {
            return Some(self.n);
        }
        let from = self.i;
        let mut v = 0u64;
        while let Some(d) = self.s.get(self.i).filter(|c| c.is_ascii_digit()) {
            v = v.wrapping_mul(10).wrapping_add(u64::from(d - b'0'));
            self.i += 1;
        }
        (self.i > from).then_some(v)
    }
}

/// The names to look for, best first: pl_PL.UTF-8@x, pl_PL@x, pl@x, pl_PL.UTF-8, pl_PL, pl, ...
fn variants(l: &[u8]) -> Vec<Vec<u8>> {
    let (rest, modifier) = split(l, b'@');
    let (rest, codeset) = split(rest, b'.');
    let (language, territory) = split(rest, b'_');
    // "UTF-8" is also written "utf8".
    let norm: Vec<u8> = codeset.iter().filter(|c| c.is_ascii_alphanumeric()).map(u8::to_ascii_lowercase).collect();
    let norm = if !norm.is_empty() && norm.iter().all(u8::is_ascii_digit) { [b"iso", &norm[..]].concat() } else { norm };
    let mut v = Vec::new();
    for m in [modifier, b""] {
        for t in [territory, b""] {
            for c in [codeset, &norm[..], b""] {
                let mut n = language.to_vec();
                for (mark, part) in [(b'_', t), (b'.', c), (b'@', m)] {
                    if !part.is_empty() {
                        n.push(mark);
                        n.extend_from_slice(part);
                    }
                }
                if !v.contains(&n) {
                    v.push(n);
                }
            }
        }
    }
    v
}
fn split(s: &[u8], at: u8) -> (&[u8], &[u8]) {
    s.iter().position(|c| *c == at).map_or((s, &s[s.len()..]), |i| (&s[..i], &s[i + 1..]))
}

unsafe fn load(path: &[u8]) -> Option<Catalog> {
    let p = [path, b"\0"].concat();
    let fd = fl::sys::sc3(2, p.as_ptr() as usize, 0o2000000, 0);
    if fd < 0 {
        return None;
    }
    let mut st = [0u64; 18];
    fl::sys::sc2(5, fd as usize, st.as_mut_ptr() as usize);
    let mut b = alloc::vec![0u8; (st[6] as usize).min(1 << 28)];
    let mut n = 0;
    while n < b.len() {
        let r = fl::sys::sc3(0, fd as usize, b.as_mut_ptr() as usize + n, b.len() - n);
        if r <= 0 && r != -4 {
            break;
        }
        n += r.max(0) as usize;
    }
    fl::sys::sc1(3, fd as usize);
    b.truncate(n);
    Catalog::parse(&b)
}

unsafe fn find(domain: *const c_char, msg: *const c_char, plural: Option<u64>, category: c_int) -> Option<*const c_char> {
    if !(0..=12).contains(&category) || category == LC_ALL {
        return None;
    }
    let name = locale::name_of(category);
    // C.UTF-8 has no language either.
    if name == b"C" || name.starts_with(b"C.") {
        return None;
    }
    let _g = LOCK.guard();
    let domain = if domain.is_null() { fl::mem::cstr(CURRENT) } else { fl::mem::cstr(domain) };
    let bound = (*ptr::addr_of!(BINDINGS)).iter().find(|b| b.domain == domain);
    let dir = bound.map(|b| b.dir).filter(|d| !d.is_null()).unwrap_or(_nl_default_dirname.as_ptr());
    let codeset: &[u8] = match bound.map(|b| b.codeset).filter(|c| !c.is_null()) {
        Some(c) => fl::mem::cstr(c),
        None => env(b"OUTPUT_CHARSET\0").unwrap_or_else(|| fl::mem::cstr(locale::nl_langinfo(14))),
    };
    let mut dir = fl::mem::cstr(dir).to_vec();
    if dir.first() != Some(&b'/') {
        let mut here = [0u8; 4096];
        if fl::sys::sc2(79, here.as_mut_ptr() as usize, here.len()) < 0 {
            return None;
        }
        dir = [fl::mem::cstr(here.as_ptr()), b"/", &dir].concat();
    }
    let msg = fl::mem::cstr(msg);
    let wanted = env(b"LANGUAGE\0").unwrap_or(name);
    for l in wanted.split(|c| *c == b':').filter(|l| !l.is_empty()) {
        if l == b"C" || l == b"POSIX" {
            break;
        }
        if l.contains(&b'/') {
            continue;
        }
        for v in variants(l) {
            let path = [&dir[..], b"/", &v, b"/", locale::CATEGORIES[category as usize], b"/", domain, b".mo"].concat();
            let list = &mut *ptr::addr_of_mut!(LOADED);
            let at = list.iter().position(|c| c.key == path).unwrap_or_else(|| {
                let catalog = load(&path);
                list.push(Loaded { key: path, catalog });
                list.len() - 1
            });
            let Some(c) = &mut list[at].catalog else { continue };
            let Ok(i) = c.messages.binary_search_by(|m| m.0[..].cmp(msg)) else { continue };
            let t = c.give(i, codeset);
            let Some(n) = plural else { return Some(t.as_ptr()) };
            let which = match &c.plurals {
                Some((forms, e)) => Plural { s: e, i: 0, n }.whole().filter(|w| w < forms).unwrap_or(0),
                None => u64::from(n != 1),
            };
            let form = t.split(|c| *c == 0).nth(which as usize).unwrap_or(t);
            return Some(form.as_ptr());
        }
    }
    None
}
unsafe fn translate(d: *const c_char, a: *const c_char, b: *const c_char, n: Option<u64>, category: c_int) -> *mut c_char {
    if a.is_null() {
        return ptr::null_mut();
    }
    let e = fl::errno::get();
    let t = find(d, a, n, category);
    fl::errno::set(e);
    t.unwrap_or(if n.is_some_and(|n| n != 1) { b } else { a }).cast_mut()
}

#[no_mangle]
pub unsafe extern "C" fn gettext(m: *const c_char) -> *mut c_char {
    translate(ptr::null(), m, m, None, LC_MESSAGES)
}
#[no_mangle]
pub unsafe extern "C" fn dgettext(d: *const c_char, m: *const c_char) -> *mut c_char {
    translate(d, m, m, None, LC_MESSAGES)
}
#[no_mangle]
pub unsafe extern "C" fn dcgettext(d: *const c_char, m: *const c_char, c: c_int) -> *mut c_char {
    translate(d, m, m, None, c)
}
#[no_mangle]
pub unsafe extern "C" fn __dcgettext(d: *const c_char, m: *const c_char, c: c_int) -> *mut c_char {
    translate(d, m, m, None, c)
}
#[no_mangle]
pub unsafe extern "C" fn ngettext(a: *const c_char, b: *const c_char, n: u64) -> *mut c_char {
    translate(ptr::null(), a, b, Some(n), LC_MESSAGES)
}
#[no_mangle]
pub unsafe extern "C" fn dngettext(d: *const c_char, a: *const c_char, b: *const c_char, n: u64) -> *mut c_char {
    translate(d, a, b, Some(n), LC_MESSAGES)
}
#[no_mangle]
pub unsafe extern "C" fn dcngettext(d: *const c_char, a: *const c_char, b: *const c_char, n: u64, c: c_int) -> *mut c_char {
    translate(d, a, b, Some(n), c)
}
