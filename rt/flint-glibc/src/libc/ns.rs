//! libresolv's tools: DNS names between text and wire format, record types and classes by name,
//! times, network numbers, base 64, LOC records, and printing DNS messages as `dig` does.

use super::netdb;
use super::stdio::{self, FILE};
use crate::fl;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::ptr;

type c_char = u8;
type c_int = i32;
type size_t = usize;

const EMSGSIZE: c_int = 90;
const EINVAL: c_int = 22;
const ENOENT: c_int = 2;

fn fail(e: c_int) -> c_int {
    fl::errno::set(e);
    -1
}
unsafe fn text<'a>(s: *const c_char) -> &'a [u8] {
    fl::mem::cstr(s)
}
/// Copy into the caller's buffer with a NUL. False if it does not fit.
unsafe fn put(s: &[u8], b: *mut c_char, n: usize) -> bool {
    if s.len() >= n {
        return false;
    }
    ptr::copy_nonoverlapping(s.as_ptr(), b, s.len());
    *b.add(s.len()) = 0;
    true
}
macro_rules! c {
    ($($name:ident($($a:ident: $t:ty),*) $(-> $r:ty)? = $f:expr;)*) => { $(
        #[no_mangle]
        pub unsafe extern "C" fn $name($($a: $t),*) $(-> $r)? {
            $f
        }
    )* };
}
/// A string that lives until the next call of the same function.
macro_rules! keep {
    ($s:expr) => {{
        static mut KEPT: Vec<u8> = Vec::new();
        let k = &mut *ptr::addr_of_mut!(KEPT);
        k.clear();
        k.extend_from_slice($s.as_ref());
        k.push(0);
        k.as_mut_ptr()
    }};
}

// --- names -------------------------------------------------------------------------------------------

/// The labels of an uncompressed name.
fn labels(mut w: &[u8]) -> Option<Vec<&[u8]>> {
    let mut v = Vec::new();
    loop {
        let n = usize::from(*w.first()?);
        if n == 0 {
            return Some(v);
        }
        if n > 63 || w.len() <= n {
            return None;
        }
        v.push(&w[1..=n]);
        w = &w[n + 1..];
    }
}
fn to_text(w: &[u8]) -> Option<Vec<u8>> {
    let v = labels(w)?;
    if v.is_empty() {
        return Some(b".".to_vec());
    }
    let mut out = Vec::new();
    for (i, l) in v.iter().enumerate() {
        if i > 0 {
            out.push(b'.');
        }
        for c in *l {
            match c {
                b'"' | b'.' | b';' | b'\\' | b'(' | b')' | b'@' | b'$' => out.extend([b'\\', *c]),
                0x21..=0x7e => out.push(*c),
                _ => out.extend_from_slice(format!("\\{c:03}").as_bytes()),
            }
        }
    }
    Some(out)
}
/// The wire form, and whether the name ends with a dot.
fn from_text(s: &[u8]) -> Option<(Vec<u8>, bool)> {
    if s == b"." || s.is_empty() {
        return Some((alloc::vec![0], !s.is_empty()));
    }
    let (mut out, mut at, mut i, mut full) = (alloc::vec![0u8], 0, 0, false);
    while i < s.len() {
        let mut c = s[i];
        i += 1;
        if c == b'.' {
            let n = out.len() - at - 1;
            if n == 0 || n > 63 {
                return None;
            }
            out[at] = n as u8;
            if i == s.len() {
                full = true;
                break;
            }
            if s[i] == b'.' {
                return None;
            }
            at = out.len();
            out.push(0);
            continue;
        }
        if c == b'\\' {
            c = *s.get(i)?;
            i += 1;
            if c.is_ascii_digit() {
                let d = s.get(i - 1..i + 2)?;
                if !d.iter().all(u8::is_ascii_digit) {
                    return None;
                }
                let v = d.iter().fold(0u32, |v, x| v * 10 + u32::from(x - b'0'));
                c = u8::try_from(v).ok()?;
                i += 2;
            }
        }
        out.push(c);
    }
    if !full {
        let n = out.len() - at - 1;
        if n == 0 || n > 63 {
            return None;
        }
        out[at] = n as u8;
    }
    out.push(0);
    (out.len() <= 255).then_some((out, full))
}
/// The bytes of an uncompressed name at `p`.
unsafe fn wire<'a>(p: *const u8) -> Option<&'a [u8]> {
    let mut n = 0;
    while *p.add(n) != 0 {
        if *p.add(n) > 63 || n > 255 {
            return None;
        }
        n += usize::from(*p.add(n)) + 1;
    }
    Some(core::slice::from_raw_parts(p, n + 1))
}
/// Follow a compressed name: its plain form, and how many bytes it takes at `src`.
fn unpack(msg: &[u8], src: usize) -> Option<(Vec<u8>, usize)> {
    let (mut out, mut at, mut used, mut seen) = (Vec::new(), src, None, 0);
    loop {
        let n = usize::from(*msg.get(at)?);
        at += 1;
        match n {
            0 => {
                out.push(0);
                return Some((out, used.unwrap_or(at - src)));
            }
            1..=63 => {
                let l = msg.get(at..at + n)?;
                if out.len() + n + 1 >= 255 {
                    return None;
                }
                out.push(n as u8);
                out.extend_from_slice(l);
                at += n;
                seen += n + 1;
            }
            0xc0.. => {
                let to = (n & 0x3f) << 8 | usize::from(*msg.get(at)?);
                used.get_or_insert(at + 1 - src);
                at = to;
                seen += 2;
            }
            _ => return None,
        }
        if seen >= msg.len() {
            return None; // a loop
        }
    }
}
fn same(a: &[u8], b: &[u8]) -> bool {
    a.eq_ignore_ascii_case(b)
}
#[no_mangle]
pub unsafe extern "C" fn ns_name_ntop(src: *const u8, dst: *mut c_char, n: size_t) -> c_int {
    match wire(src).and_then(to_text) {
        Some(t) if put(&t, dst, n) => t.len() as c_int + 1,
        _ => fail(EMSGSIZE),
    }
}
#[no_mangle]
pub unsafe extern "C" fn ns_name_pton(src: *const c_char, dst: *mut u8, n: size_t) -> c_int {
    match from_text(text(src)) {
        Some((w, full)) if w.len() <= n => {
            ptr::copy_nonoverlapping(w.as_ptr(), dst, w.len());
            full.into()
        }
        _ => fail(EMSGSIZE),
    }
}
#[no_mangle]
pub unsafe extern "C" fn ns_name_ntol(src: *const u8, dst: *mut u8, n: size_t) -> c_int {
    let Some(w) = wire(src).filter(|w| w.len() <= n) else { return fail(EMSGSIZE) };
    let mut i = 0;
    while i < w.len() {
        let len = usize::from(w[i]);
        *dst.add(i) = w[i];
        for k in i + 1..=(i + len).min(w.len() - 1) {
            *dst.add(k) = w[k].to_ascii_lowercase();
        }
        i += len + 1;
    }
    w.len() as c_int
}
#[no_mangle]
pub unsafe extern "C" fn ns_name_unpack(msg: *const u8, eom: *const u8, src: *const u8, dst: *mut u8, n: size_t) -> c_int {
    if src < msg || src >= eom {
        return fail(EMSGSIZE);
    }
    let m = core::slice::from_raw_parts(msg, eom.offset_from(msg) as usize);
    match unpack(m, src.offset_from(msg) as usize) {
        Some((w, used)) if w.len() <= n => {
            ptr::copy_nonoverlapping(w.as_ptr(), dst, w.len());
            used as c_int
        }
        _ => fail(EMSGSIZE),
    }
}
/// Is the name `w` what a message has at `at` (following pointers)?
unsafe fn is_at(msg: *const u8, end: *const u8, at: *const u8, w: &[u8]) -> bool {
    let m = core::slice::from_raw_parts(msg, end.offset_from(msg) as usize);
    unpack(m, at.offset_from(msg) as usize).is_some_and(|(x, _)| same(&x, w))
}
/// Write a name, pointing to an earlier copy of its end if `list` has one. `list` starts with the
/// message, then has the names in it, and ends with a null before `last`.
unsafe fn pack(w: &[u8], dst: *mut u8, n: usize, list: *mut *const u8, last: *mut *const u8) -> Option<usize> {
    let (mut msg, mut free) = (ptr::null(), ptr::null_mut());
    if !list.is_null() && !(*list).is_null() {
        msg = *list;
        free = list.add(1);
        while !(*free).is_null() {
            free = free.add(1);
        }
    }
    let end_of_list = free;
    let (mut i, mut out, mut first) = (0, 0, true);
    loop {
        if w[i] == 0 {
            if out >= n {
                return None;
            }
            *dst.add(out) = 0;
            return Some(out + 1);
        }
        if !msg.is_null() {
            // Any label of an earlier name can be the start of the rest of this one.
            let mut l = list.add(1);
            while l < end_of_list {
                let mut at = *l;
                while *at != 0 && *at & 0xc0 == 0 {
                    let off = at.offset_from(msg);
                    if (0..0x4000).contains(&off) && at < dst.cast_const() && is_at(msg, dst, at, &w[i..]) {
                        if out + 2 > n {
                            return None;
                        }
                        *dst.add(out) = 0xc0 | (off >> 8) as u8;
                        *dst.add(out + 1) = off as u8;
                        return Some(out + 2);
                    }
                    at = at.add(usize::from(*at) + 1);
                }
                l = l.add(1);
            }
            // Remember this name for later ones.
            let here = dst.add(out).cast_const();
            if first && !last.is_null() && free < last.sub(1) && here.offset_from(msg) < 0x4000 {
                *free = here;
                *free.add(1) = ptr::null();
                first = false;
            }
        }
        let len = usize::from(w[i]) + 1;
        if out + len > n {
            return None;
        }
        ptr::copy_nonoverlapping(w[i..].as_ptr(), dst.add(out), len);
        i += len;
        out += len;
    }
}
#[no_mangle]
pub unsafe extern "C" fn ns_name_pack(src: *const u8, dst: *mut u8, n: c_int, list: *mut *const u8, last: *mut *const u8) -> c_int {
    let Some(w) = wire(src).filter(|w| w.len() <= 255) else { return fail(EMSGSIZE) };
    pack(w, dst, n.max(0) as usize, list, last).map_or_else(|| fail(EMSGSIZE), |n| n as c_int)
}
#[no_mangle]
pub unsafe extern "C" fn ns_name_compress(src: *const c_char, dst: *mut u8, n: size_t, list: *mut *const u8, last: *mut *const u8) -> c_int {
    let Some((w, _)) = from_text(text(src)) else { return fail(EMSGSIZE) };
    pack(&w, dst, n, list, last).map_or_else(|| fail(EMSGSIZE), |n| n as c_int)
}
#[no_mangle]
pub unsafe extern "C" fn ns_name_skip(p: *mut *const u8, eom: *const u8) -> c_int {
    let mut at = *p;
    while at < eom {
        let n = *at;
        at = at.add(1);
        match n {
            0 => {
                *p = at;
                return 0;
            }
            1..=63 => at = at.add(n.into()),
            0xc0.. => {
                at = at.add(1);
                break;
            }
            _ => return fail(EMSGSIZE),
        }
    }
    if at > eom {
        return fail(EMSGSIZE);
    }
    *p = at;
    0
}
#[no_mangle]
pub unsafe extern "C" fn ns_name_rollback(src: *const u8, mut list: *mut *const u8, last: *mut *const u8) {
    while list < last && !(*list).is_null() {
        if *list >= src {
            *list = ptr::null();
            break;
        }
        list = list.add(1);
    }
}
c! {
    dn_comp(src: *const c_char, dst: *mut u8, n: c_int, list: *mut *const u8, last: *mut *const u8) -> c_int = ns_name_compress(src, dst, n.max(0) as usize, list, last);
}
/// With exactly one dot at the end.
fn canonical(s: &[u8]) -> Vec<u8> {
    let mut v = s.to_vec();
    while v.last() == Some(&b'.') {
        let n = v.len();
        if n >= 2 && v[n - 2] == b'\\' && (n < 3 || v[n - 3] != b'\\') {
            break;
        }
        v.pop();
    }
    v.push(b'.');
    v
}
#[no_mangle]
pub unsafe extern "C" fn ns_makecanon(src: *const c_char, dst: *mut c_char, n: size_t) -> c_int {
    let s = text(src);
    if s.len() + 2 > n {
        return fail(EMSGSIZE);
    }
    put(&canonical(s), dst, n);
    0
}
#[no_mangle]
pub unsafe extern "C" fn ns_samename(a: *const c_char, b: *const c_char) -> c_int {
    same(&canonical(text(a)), &canonical(text(b))).into()
}
fn within(a: &[u8], b: &[u8]) -> bool {
    // One unescaped dot at the end does not count.
    let escaped = |s: &[u8], end: usize| s[..end].iter().rev().take_while(|c| **c == b'\\').count() % 2 == 1;
    let bare = |s: &'_ [u8]| if s.last() == Some(&b'.') && !escaped(s, s.len() - 1) { s.len() - 1 } else { s.len() };
    let (a, b) = (&a[..bare(a)], &b[..bare(b)]);
    if b.is_empty() {
        return true;
    }
    if b.len() > a.len() {
        return false;
    }
    let d = a.len() - b.len();
    same(&a[d..], b) && (d == 0 || d >= 2 && a[d - 1] == b'.' && !escaped(a, d - 1))
}
c! {
    ns_samedomain(a: *const c_char, b: *const c_char) -> c_int = within(text(a), text(b)).into();
    ns_subdomain(a: *const c_char, b: *const c_char) -> c_int = c_int::from(ns_samename(a, b) != 1 && within(text(a), text(b)));
}
#[no_mangle]
pub unsafe extern "C" fn __dn_count_labels(s: *const c_char) -> c_int {
    let s = text(s);
    let mut n = s.iter().filter(|c| **c == b'.').count() as c_int;
    if s.first() == Some(&b'*') && n > 0 {
        n -= 1;
    }
    if !s.is_empty() && s.last() != Some(&b'.') {
        n += 1;
    }
    n
}

// --- numbers in messages ---------------------------------------------------------------------------------

unsafe fn be16(p: *const u8) -> u16 {
    u16::from_be_bytes(*p.cast())
}
unsafe fn be32(p: *const u8) -> u32 {
    u32::from_be_bytes(*p.cast())
}
c! {
    ns_put16(v: u32, p: *mut u8) = *p.cast::<[u8; 2]>() = (v as u16).to_be_bytes();
    ns_put32(v: u64, p: *mut u8) = *p.cast::<[u8; 4]>() = (v as u32).to_be_bytes();
    __putshort(v: u16, p: *mut u8) = ns_put16(v.into(), p);
    __putlong(v: u32, p: *mut u8) = ns_put32(v.into(), p);
    _getshort(p: *const u8) -> u32 = be16(p).into();
    _getlong(p: *const u8) -> u32 = be32(p);
}
/// ns_msg_getflag takes its struct by value, that is, on the stack.
#[unsafe(naked)]
#[no_mangle]
unsafe extern "C" fn ns_msg_getflag() {
    unsafe extern "C" fn body(flag: c_int, msg: *const u8) -> c_int {
        const BITS: [(u16, u32); 10] = [(0x8000, 15), (0x7800, 11), (0x400, 10), (0x200, 9), (0x100, 8), (0x80, 7), (0x40, 6), (0x20, 5), (0x10, 4), (0xf, 0)];
        // two pointers and the id come before the flags
        let flags = *msg.add(18).cast::<u16>();
        BITS.get(flag as usize).map_or(0, |(m, s)| c_int::from((flags & m) >> s))
    }
    core::arch::naked_asm!("lea rsi, [rsp + 8]", "jmp {f}", f = sym body);
}

// --- times --------------------------------------------------------------------------------------------------

fn ttl_text(t: u64) -> String {
    let parts = [(t / 604800, 'W'), (t / 86400 % 7, 'D'), (t / 3600 % 24, 'H'), (t / 60 % 60, 'M'), (t % 60, 'S')];
    let used: Vec<_> = parts.iter().filter(|p| p.0 != 0).collect();
    match used.len() {
        0 => "0S".into(),
        1 => format!("{}{}", used[0].0, used[0].1),
        _ => used.iter().map(|p| format!("{}{}", p.0, p.1.to_ascii_lowercase())).collect(),
    }
}
#[no_mangle]
pub unsafe extern "C" fn ns_format_ttl(t: u64, b: *mut c_char, n: size_t) -> c_int {
    let s = ttl_text(t);
    if put(s.as_bytes(), b, n) { s.len() as c_int } else { -1 }
}
#[no_mangle]
pub unsafe extern "C" fn ns_parse_ttl(s: *const c_char, out: *mut u64) -> c_int {
    let (mut total, mut n, mut digits, mut units) = (0u64, 0u64, 0, false);
    for c in text(s) {
        if c.is_ascii_digit() {
            n = n.wrapping_mul(10).wrapping_add(u64::from(c - b'0'));
            digits += 1;
            continue;
        }
        let unit = match c.to_ascii_uppercase() {
            b'W' => 604800,
            b'D' => 86400,
            b'H' => 3600,
            b'M' => 60,
            b'S' => 1,
            _ => return fail(EINVAL),
        };
        if digits == 0 {
            return fail(EINVAL);
        }
        total += n * unit;
        (n, digits, units) = (0, 0, true);
    }
    if digits > 0 && units || digits == 0 && !units {
        return fail(EINVAL);
    }
    *out = total + n;
    0
}
#[no_mangle]
pub unsafe extern "C" fn ns_datetosecs(s: *const c_char, err: *mut c_int) -> u32 {
    let s = text(s);
    if s.len() != 14 || !s.iter().all(u8::is_ascii_digit) {
        *err = 1;
        return 0;
    }
    let mut at = 0;
    let mut part = |n: usize, low: u64, high: u64| {
        let v = s[at..at + n].iter().fold(0u64, |v, c| v * 10 + u64::from(c - b'0'));
        at += n;
        if !(low..=high).contains(&v) {
            *err = 1;
        }
        v
    };
    let (y, m, d) = (part(4, 1990, 9999), part(2, 1, 12), part(2, 1, 31));
    let (h, min, sec) = (part(2, 0, 23), part(2, 0, 59), part(2, 0, 59));
    if *err != 0 {
        return 0;
    }
    let leap = |y: u64| y % 4 == 0 && y % 100 != 0 || y % 400 == 0;
    let days = (1970..y).map(|y| 365 + u64::from(leap(y))).sum::<u64>();
    let months = [31, 28 + u64::from(leap(y)), 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    let days = days + months[..m as usize - 1].iter().sum::<u64>() + d - 1;
    (days * 86400 + h * 3600 + min * 60 + sec) as u32
}

// --- names for numbers ------------------------------------------------------------------------------------------

#[repr(C)]
pub struct Symbol {
    number: c_int,
    name: *const c_char,
    human: *const c_char,
}
unsafe impl Sync for Symbol {}
macro_rules! symbols {
    ($(#[$m:meta])* $v:vis $name:ident, $n:literal: $($num:literal $s:literal $h:literal,)*) => {
        $(#[$m])*
        $v static $name: [Symbol; $n] = [
            $(Symbol { number: $num, name: concat!($s, "\0").as_ptr(), human: concat!($h, "\0").as_ptr() },)*
            Symbol { number: 0, name: ptr::null(), human: ptr::null() },
        ];
    };
}
symbols! { #[no_mangle] pub __p_class_syms, 6:
    1 "IN" "", 3 "CHAOS" "", 4 "HS" "", 4 "HESIOD" "", 255 "ANY" "",
}
symbols! { #[no_mangle] pub __p_type_syms, 81:
    1 "A" "address", 2 "NS" "name server", 3 "MD" "mail destination (deprecated)", 4 "MF" "mail forwarder (deprecated)",
    5 "CNAME" "canonical name", 6 "SOA" "start of authority", 7 "MB" "mailbox", 8 "MG" "mail group member", 9 "MR" "mail rename",
    10 "NULL" "null", 11 "WKS" "well-known service (deprecated)", 12 "PTR" "domain name pointer", 13 "HINFO" "host information",
    14 "MINFO" "mailbox information", 15 "MX" "mail exchanger", 16 "TXT" "text", 17 "RP" "responsible person", 18 "AFSDB" "DCE or AFS server",
    19 "X25" "X25 address", 20 "ISDN" "ISDN address", 21 "RT" "router", 22 "NSAP" "nsap address", 23 "NSAP_PTR" "domain name pointer",
    24 "SIG" "signature", 25 "KEY" "key", 26 "PX" "mapping information", 27 "GPOS" "geographical position (withdrawn)",
    28 "AAAA" "IPv6 address", 29 "LOC" "location", 30 "NXT" "next valid name (unimplemented)", 31 "EID" "endpoint identifier (unimplemented)",
    32 "NIMLOC" "NIMROD locator (unimplemented)", 33 "SRV" "server selection", 34 "ATMA" "ATM address (unimplemented)",
    35 "NAPTR" "naptr", 36 "KX" "key exchange", 37 "CERT" "certificate", 38 "A6" "IPv6 address (experminental)",
    39 "DNAME" "non-terminal redirection", 40 "SINK" "kitchen sink (experimental)", 41 "OPT" "opt", 42 "APL" "apl", 43 "DS" "delegation signer",
    44 "SSHFP" "SSH fingerprint", 45 "IPSECKEY" "IPSECKEY", 46 "RRSIG" "rrsig", 47 "NSEC" "nsec", 48 "DNSKEY" "DNS key",
    49 "DHCID" "dynamic host configuration identifier", 50 "NSEC3" "nsec3", 51 "NSEC3PARAM" "NSEC3 parameters", 52 "TLSA" "TLSA",
    55 "HIP" "HIP", 56 "NINFO" "", 57 "RKEY" "", 58 "TALINK" "", 59 "CDS" "", 60 "CDNSKEY" "", 61 "OPENPGPKEY" "", 62 "CSYNC" "",
    99 "SPF" "SPF", 100 "UINFO" "user information (unimplemented)", 101 "UID" "user ID (unimplemented)", 102 "GID" "group ID (unimplemented)",
    103 "UNSPEC" "unspecified data (unimplemented)", 104 "NID" "", 105 "L32" "", 106 "L64" "", 107 "LP" "", 108 "EUI48" "", 109 "EUI64" "",
    249 "TKEY" "tkey", 250 "TSIG" "transaction signature", 251 "IXFR" "incremental zone transfer", 252 "AXFR" "zone transfer",
    253 "MAILB" "mailbox-related data (deprecated)", 254 "MAILA" "mail agent (deprecated)", 255 "ANY" "\"any\"",
    256 "URI" "URI", 257 "CAA" "",
}
symbols! { P_RCODES, 17:
    0 "NOERROR" "no error", 1 "FORMERR" "format error", 2 "SERVFAIL" "server failed", 3 "NXDOMAIN" "no such domain name", 4 "NOTIMP" "not implemented",
    5 "REFUSED" "refused", 6 "YXDOMAIN" "domain name exists", 7 "YXRRSET" "rrset exists", 8 "NXRRSET" "rrset doesn't exist", 9 "NOTAUTH" "not authoritative",
    10 "NOTZONE" "Not in zone", 11 "" "", 12 "" "", 13 "" "", 14 "" "", 16 "BADSIG" "bad signature",
}
unsafe fn find<'a>(s: *const Symbol, n: c_int) -> Option<&'a Symbol> {
    (0..).map(|i| &*s.add(i)).take_while(|s| !s.name.is_null()).find(|s| s.number == n)
}
unsafe fn tell(p: *mut c_int, ok: bool) {
    if !p.is_null() {
        *p = ok.into();
    }
}
#[no_mangle]
pub unsafe extern "C" fn __sym_ston(s: *const Symbol, name: *const c_char, ok: *mut c_int) -> c_int {
    let mut i = 0;
    while !(*s.add(i)).name.is_null() {
        if same(text((*s.add(i)).name), text(name)) {
            tell(ok, true);
            return (*s.add(i)).number;
        }
        i += 1;
    }
    tell(ok, false);
    (*s.add(i)).number
}
#[no_mangle]
pub unsafe extern "C" fn __sym_ntos(s: *const Symbol, n: c_int, ok: *mut c_int) -> *const c_char {
    let f = find(s, n);
    tell(ok, f.is_some());
    f.map_or_else(|| keep!(format!("{n}")).cast_const(), |f| f.name)
}
#[no_mangle]
pub unsafe extern "C" fn __sym_ntop(s: *const Symbol, n: c_int, ok: *mut c_int) -> *const c_char {
    let f = find(s, n);
    tell(ok, f.is_some());
    f.map_or_else(|| keep!(format!("{n}")).cast_const(), |f| f.human)
}
unsafe fn name_or<'a>(s: *const Symbol, n: c_int, prefix: &str) -> alloc::borrow::Cow<'a, str> {
    match find(s, n) {
        Some(f) => String::from_utf8_lossy(text(f.name)),
        None => format!("{prefix}{n}").into(),
    }
}
unsafe fn type_name<'a>(n: c_int) -> alloc::borrow::Cow<'a, str> {
    name_or(__p_type_syms.as_ptr(), n, "TYPE")
}
unsafe fn class_name<'a>(n: c_int) -> alloc::borrow::Cow<'a, str> {
    name_or(__p_class_syms.as_ptr(), n, "CLASS")
}
/// The names of what a program may set in _res.options.
fn option_name(o: u64) -> String {
    const NAMES: [(u64, &str); 18] = [
        (0x1, "init"), (0x2, "debug"), (0x8, "use-vc"), (0x20, "igntc"), (0x40, "recurs"), (0x80, "defnam"), (0x100, "styopn"), (0x200, "dnsrch"), (0x1000, "noaliases"),
        (0x4000, "rotate"), (0x100000, "edns0"), (0x200000, "single-request"), (0x400000, "single-request-reopen"), (0x800000, "dnssec"), (0x1000000, "no-tld-query"),
        (0x2000000, "no-reload"), (0x4000000, "trust-ad"), (0x8000000, "no-aaaa"),
    ];
    NAMES.iter().find(|x| x.0 == o).map_or_else(|| format!("?0x{o:x}?"), |x| x.1.into())
}
c! {
    __p_class(n: c_int) -> *const c_char = keep!(class_name(n).as_bytes());
    __p_type(n: c_int) -> *const c_char = keep!(type_name(n).as_bytes());
    __p_rcode(n: c_int) -> *const c_char = keep!(name_or(P_RCODES.as_ptr(), n, "").as_bytes());
    __p_option(o: u64) -> *const c_char = keep!(option_name(o));
    __p_time(t: u32) -> *const c_char = keep!(ttl_text(t.into()));
}
#[repr(transparent)]
pub struct Names([*const c_char; 16]);
unsafe impl Sync for Names {}
macro_rules! names {
    ($($s:literal)*) => { Names([$(concat!($s, "\0").as_ptr()),*]) };
}
#[no_mangle]
pub static _res_opcodes: Names = names!("QUERY" "IQUERY" "CQUERYM" "CQUERYU" "NOTIFY" "UPDATE" "6" "7" "8" "UPDATEA" "UPDATED" "UPDATEDA" "UPDATEM" "UPDATEMA" "ZONEINIT" "ZONEREF");

// --- names inside messages, printed ------------------------------------------------------------------------------

unsafe fn say(f: *mut FILE, s: &[u8]) {
    let _l = stdio::locked(f);
    stdio::put_bytes(f, s);
}
/// The name at `cp` as text, and how long it is there.
unsafe fn name_at(msg: *const u8, len: usize, cp: *const u8) -> Option<(Vec<u8>, usize)> {
    let (w, n) = unpack(core::slice::from_raw_parts(msg, len), cp.offset_from(msg) as usize)?;
    Some((to_text(&w)?, n))
}
#[no_mangle]
pub unsafe extern "C" fn __p_cdnname(cp: *const u8, msg: *const u8, len: c_int, f: *mut FILE) -> *const u8 {
    let Some((s, n)) = name_at(msg, len as usize, cp) else { return ptr::null() };
    say(f, &s);
    cp.add(n)
}
c! {
    __p_cdname(cp: *const u8, msg: *const u8, f: *mut FILE) -> *const u8 = __p_cdnname(cp, msg, 512, f);
}
#[no_mangle]
pub unsafe extern "C" fn __p_fqnname(cp: *const u8, msg: *const u8, len: c_int, b: *mut c_char, size: c_int) -> *const u8 {
    let Some((mut s, n)) = name_at(msg, len as usize, cp) else { return ptr::null() };
    if s.last() != Some(&b'.') {
        s.push(b'.');
    }
    if put(&s, b, size.max(0) as usize) { cp.add(n) } else { ptr::null() }
}
#[no_mangle]
pub unsafe extern "C" fn __p_fqname(cp: *const u8, msg: *const u8, f: *mut FILE) -> *const u8 {
    let mut b = [0u8; 1025];
    let r = __p_fqnname(cp, msg, 1025, b.as_mut_ptr(), 1025);
    if !r.is_null() {
        say(f, text(b.as_ptr()));
    }
    r
}

/// A string inside a record: length, then bytes.
fn quoted(d: &[u8], at: &mut usize) -> Option<String> {
    let n = usize::from(*d.get(*at)?);
    let s = d.get(*at + 1..*at + 1 + n)?;
    *at += n + 1;
    let mut o = String::from("\"");
    for c in s {
        if matches!(c, b'"' | b'\\' | b'\n') {
            o.push('\\');
        }
        o.push(*c as char);
    }
    o.push('"');
    Some(o)
}
/// A record's data as a zone file has it, or None if this type is not known or the data is bad.
unsafe fn data_text(msg: &[u8], at: usize, len: usize, kind: u16, name: &dyn Fn(&[u8]) -> String) -> Option<String> {
    let d = msg.get(at..at + len)?;
    let n16 = |i: usize| Some(u16::from_be_bytes([*d.get(i)?, *d.get(i + 1)?]));
    let n32 = |i: usize| Some(u32::from_be_bytes([*d.get(i)?, *d.get(i + 1)?, *d.get(i + 2)?, *d.get(i + 3)?]));
    let domain = |i: &mut usize| {
        let (w, n) = unpack(msg, at + *i)?;
        *i += n;
        Some(name(&to_text(&w)?))
    };
    let mut i = 0;
    Some(match kind {
        1 if len == 4 => format!("{}.{}.{}.{}", d[0], d[1], d[2], d[3]),
        28 if len == 16 => format!("{}", core::net::Ipv6Addr::from(<[u8; 16]>::try_from(d).ok()?)),
        2 | 5 | 7 | 8 | 9 | 12 | 39 => domain(&mut i)?,
        13 | 20 => {
            let a = quoted(d, &mut i)?;
            if i == len { a } else { format!("{a} {}", quoted(d, &mut i)?) }
        }
        6 => {
            let (m, r) = (domain(&mut i)?, domain(&mut i)?);
            let v = [n32(i)?, n32(i + 4)?, n32(i + 8)?, n32(i + 12)?, n32(i + 16)?];
            let t = |n: usize| ttl_text(v[n].into());
            let mut o = format!("{m} {r} (\n");
            for (value, what) in [(format!("{}", v[0]), "serial"), (t(1), "refresh"), (t(2), "retry"), (t(3), "expiry")] {
                o += &format!("\t\t\t\t\t{value}{}; {what}\n", tabs(value.len(), 16));
            }
            o += &format!("\t\t\t\t\t{} ){}; minimum\n", t(4), tabs(t(4).len() + 2, 16));
            o
        }
        15 | 18 | 21 => {
            i = 2;
            format!("{} {}", n16(0)?, domain(&mut i)?)
        }
        26 => {
            i = 2;
            format!("{} {} {}", n16(0)?, domain(&mut i)?, domain(&mut i)?)
        }
        19 => quoted(d, &mut i)?,
        16 => {
            let mut v = Vec::new();
            while i < len {
                v.push(quoted(d, &mut i)?);
            }
            v.join(" ")
        }
        22 => String::from_utf8(nsap_text(d)).ok()?,
        29 => loc_text(d)?,
        35 => {
            i = 4;
            let head = format!("{} {} ", n16(0)?, n16(2)?);
            format!("{head}{} {} {} {}", quoted(d, &mut i)?, quoted(d, &mut i)?, quoted(d, &mut i)?, domain(&mut i)?)
        }
        33 => {
            i = 6;
            format!("{} {} {} {}", n16(0)?, n16(2)?, n16(4)?, domain(&mut i)?)
        }
        14 | 17 => format!("{} {}", domain(&mut i)?, domain(&mut i)?),
        11 if len >= 5 => {
            let mut o = format!("{}.{}.{}.{} {} ( ", d[0], d[1], d[2], d[3], d[4]);
            let mut on_line = 0;
            for (byte, bits) in d[5..].iter().enumerate() {
                for bit in 0..8 {
                    if bits << bit & 0x80 != 0 {
                        if on_line == 0 {
                            o += "\n\t\t\t\t";
                            on_line = 10;
                        }
                        o += &format!("{} ", byte * 8 + bit);
                        on_line -= 1;
                    }
                }
            }
            o + ")"
        }
        41 => format!("{len} bytes"),
        _ => return None,
    })
}
/// Tabs from column `at` to column `to`, at least one space.
fn tabs(at: usize, to: usize) -> String {
    if at >= to { return " ".into() }
    "\t".repeat((to - at - 1) / 8 + 1)
}
/// Data of a type with no format of its own: \# length ( hex ... )
fn unknown(d: &[u8], why: &str) -> String {
    let mut o = format!("\\# {}{}\t; {why}", d.len(), if d.is_empty() { "" } else { " (" });
    let mut left = d;
    while !left.is_empty() {
        let n = left.len().min(16);
        let hex: Vec<String> = left[..n].iter().map(|b| format!("{b:02x}")).collect();
        let mut line = format!("\n\t{} ", hex.join(" "));
        if n == left.len() {
            line += ")";
        }
        line += &tabs(line.len() - 2, 48);
        line += "; ";
        line.extend(left[..n].iter().map(|c| if (0x20..0x7f).contains(c) { *c as char } else { '.' }));
        o += &line;
        left = &left[n..];
    }
    o
}
/// A whole record as text. `context` is the name of the record before it, which is not repeated.
#[allow(clippy::too_many_arguments)]
unsafe fn record(msg: &[u8], name: &[u8], class: c_int, kind: u16, ttl: u32, at: usize, len: usize, context: Option<&[u8]>, origin: Option<&[u8]>) -> String {
    let relative = |s: &[u8]| -> String {
        let t = String::from_utf8_lossy(s).into_owned();
        match origin {
            Some(o) if same(&canonical(s), &canonical(o)) => "@".into(),
            Some(o) if within(s, o) && !o.is_empty() && o != b"." => {
                let bare = canonical(o).len() - 1;
                let full = canonical(s).len() - 1;
                t[..full - bare - 1].into()
            }
            _ if s == b"." || s.last() == Some(&b'.') => t,
            _ => t + ".",
        }
    };
    let mut o = String::new();
    if context.is_some_and(|c| same(&canonical(c), &canonical(name))) {
        o += "\t\t\t";
    } else {
        let n = relative(name);
        o += &n;
        o += &tabs(n.len(), 24);
    }
    let head = format!("{} {} {}", ttl_text(ttl.into()), class_name(class), type_name(kind.into()));
    o += &head;
    o += &tabs(head.len(), 16);
    let d = msg.get(at..at + len).unwrap_or(&[]);
    o + &data_text(msg, at, len, kind, &relative).unwrap_or_else(|| unknown(d, if matches!(kind, 1 | 28 | 2 | 5 | 6 | 12 | 15 | 16 | 33) { "RR format error" } else { "unknown RR type" }))
}
unsafe fn maybe<'a>(s: *const c_char) -> Option<&'a [u8]> {
    (!s.is_null()).then(|| text(s))
}
#[no_mangle]
pub unsafe extern "C" fn ns_sprintrrf(msg: *const u8, msglen: size_t, name: *const c_char, class: c_int, kind: c_int, ttl: u64, data: *const u8, len: size_t, context: *const c_char, origin: *const c_char, b: *mut c_char, n: size_t) -> c_int {
    let inside = data >= msg && data.add(len) <= msg.add(msglen);
    let own = core::slice::from_raw_parts(data, len);
    let (m, at) = if inside { (core::slice::from_raw_parts(msg, msglen), data.offset_from(msg) as usize) } else { (own, 0) };
    let s = record(m, text(name), class, kind as u16, ttl as u32, at, len, maybe(context), maybe(origin));
    if put(s.as_bytes(), b, n) { s.len() as c_int } else { fail(28) }
}
/// ns_rr: name (1025 bytes), then type, class, TTL, data length and data.
#[repr(C)]
pub struct Rr {
    name: [u8; 1025],
    kind: u16,
    class: u16,
    ttl: u32,
    len: u16,
    data: *const u8,
}
#[no_mangle]
pub unsafe extern "C" fn ns_sprintrr(msg: *const [*const u8; 2], rr: *const Rr, context: *const c_char, origin: *const c_char, b: *mut c_char, n: size_t) -> c_int {
    let [start, end] = *msg;
    ns_sprintrrf(start, end.offset_from(start) as usize, (*rr).name.as_ptr(), (*rr).class.into(), (*rr).kind.into(), (*rr).ttl.into(), (*rr).data, (*rr).len.into(), context, origin, b, n)
}

/// Print a whole message.
#[no_mangle]
pub unsafe extern "C" fn __fp_nquery(msg: *const u8, len: c_int, f: *mut FILE) {
    let m = core::slice::from_raw_parts(msg, len.max(0) as usize);
    if m.len() < 12 {
        return;
    }
    let n = |i: usize| u16::from_be_bytes([m[i], m[i + 1]]);
    let (id, flags) = (n(0), n(2));
    let count = [n(4), n(6), n(8), n(10)];
    let opcode = usize::from(flags >> 11 & 15);
    let mut o = format!(";; ->>HEADER<<- opcode: {}, status: {}, id: {id}\n;; flags:", String::from_utf8_lossy(text(_res_opcodes.0[opcode])), name_or(P_RCODES.as_ptr(), (flags & 15).into(), ""));
    for (bit, name) in [(0x8000, "qr"), (0x400, "aa"), (0x200, "tc"), (0x100, "rd"), (0x80, "ra"), (0x40, "??"), (0x20, "ad"), (0x10, "cd")] {
        if flags & bit != 0 {
            o += &format!(" {name}");
        }
    }
    o += &format!("; QUERY: {}, ANSWER: {}, AUTHORITY: {}, ADDITIONAL: {}\n", count[0], count[1], count[2], count[3]);
    let mut at = 12;
    for (section, title) in ["QUERY", "ANSWER", "AUTHORITY", "ADDITIONAL"].iter().enumerate() {
        if count[section] > 0 {
            o += &format!(";; {title} SECTION:\n");
        }
        for _ in 0..count[section] {
            let Some((w, used)) = unpack(m, at) else { break };
            let name = to_text(&w).unwrap_or_default();
            at += used;
            if section == 0 {
                if at + 4 > m.len() {
                    break;
                }
                o += &format!(";; {}, type = {}, class = {}\n", String::from_utf8_lossy(if name == b"." { b"" } else { &name }), type_name(n(at).into()), class_name(n(at + 2).into()));
                at += 4;
                continue;
            }
            if at + 10 > m.len() {
                break;
            }
            let (kind, class, ttl, size) = (n(at), n(at + 2), u32::from(n(at + 4)) << 16 | u32::from(n(at + 6)), usize::from(n(at + 8)));
            at += 10;
            o += &record(m, &name, class.into(), kind, ttl, at, size, None, None);
            o += "\n";
            at += size;
        }
        if count[section] > 0 {
            o += "\n";
        }
    }
    say(f, o.as_bytes());
}
c! {
    __fp_query(msg: *const u8, f: *mut FILE) = __fp_nquery(msg, 512, f);
    __p_query(msg: *const u8) = __fp_nquery(msg, 512, stdio::stdout_file());
}
#[no_mangle]
pub unsafe extern "C" fn __fp_resstat(st: *const netdb::ResState, f: *mut FILE) {
    let o = netdb::options(st);
    let mut s = String::from(";; res options:");
    for b in 0..32 {
        if o >> b & 1 == 1 {
            s += &format!(" {}", option_name(1 << b));
        }
    }
    say(f, (s + "\n").as_bytes());
}

// --- questions and servers ----------------------------------------------------------------------------------------------

/// Does the message ask this question?
#[no_mangle]
pub unsafe extern "C" fn __res_nameinquery(name: *const c_char, kind: c_int, class: c_int, msg: *const u8, eom: *const u8) -> c_int {
    let m = core::slice::from_raw_parts(msg, eom.offset_from(msg) as usize);
    let mut at = 12;
    for _ in 0..be16(msg.add(4)) {
        let Some((w, used)) = unpack(m, at) else { return -1 };
        at += used;
        if at + 4 > m.len() {
            return -1;
        }
        let (t, c) = (be16(msg.add(at)), be16(msg.add(at + 2)));
        at += 4;
        if c_int::from(t) == kind && c_int::from(c) == class && to_text(&w).is_some_and(|t| same(&canonical(&t), &canonical(text(name)))) {
            return 1;
        }
    }
    0
}
#[no_mangle]
pub unsafe extern "C" fn __res_queriesmatch(a: *const u8, ea: *const u8, b: *const u8, eb: *const u8) -> c_int {
    if ea < a.add(12) || eb < b.add(12) {
        return -1;
    }
    // Updates are not questions.
    if *a.add(2) >> 3 & 15 == 5 && *b.add(2) >> 3 & 15 == 5 {
        return 1;
    }
    let count = be16(a.add(4));
    if count != be16(b.add(4)) {
        return 0;
    }
    let m = core::slice::from_raw_parts(a, ea.offset_from(a) as usize);
    let mut at = 12;
    for _ in 0..count {
        let Some((w, used)) = unpack(m, at) else { return -1 };
        at += used;
        if at + 4 > m.len() {
            return -1;
        }
        let mut t = to_text(&w).unwrap_or_default();
        t.push(0);
        if __res_nameinquery(t.as_ptr(), be16(a.add(at)).into(), be16(a.add(at + 2)).into(), b, eb) != 1 {
            return 0;
        }
        at += 4;
    }
    1
}
/// Is this address one of the configured name servers?
#[no_mangle]
pub unsafe extern "C" fn __res_isourserver(a: *const u8) -> c_int {
    let family = *a.cast::<u16>();
    let port = &*a.add(2).cast::<[u8; 2]>();
    let ip: core::net::IpAddr = match family {
        2 => (*a.add(4).cast::<[u8; 4]>()).into(),
        10 => (*a.add(8).cast::<[u8; 16]>()).into(),
        _ => return 0,
    };
    let mut conf = alloc::vec![0; 16384];
    let n = fl::resolve::read_file(b"/etc/resolv.conf\0", &mut conf);
    let hit = conf[..n].split(|c| *c == b'\n').any(|l| {
        let mut w = l.split(|c| c.is_ascii_whitespace()).filter(|w| !w.is_empty());
        w.next() == Some(b"nameserver") && w.next().and_then(|s| core::str::from_utf8(s).ok()?.parse::<core::net::IpAddr>().ok()) == Some(ip)
    });
    c_int::from(hit && *port == 53u16.to_be_bytes())
}
extern "C" {
    fn getenv(n: *const c_char) -> *const c_char;
}
unsafe fn host_alias(name: &[u8]) -> Option<Vec<u8>> {
    let path = maybe(getenv(b"HOSTALIASES\0".as_ptr()))?;
    let mut p = path.to_vec();
    p.push(0);
    let mut t = alloc::vec![0; 65536];
    let n = fl::resolve::read_file(&p, &mut t);
    t[..n].split(|c| *c == b'\n').find_map(|l| {
        let mut w = l.split(|c| c.is_ascii_whitespace()).filter(|w| !w.is_empty());
        if same(w.next()?, name) { w.next().map(<[u8]>::to_vec) } else { None }
    })
}
#[no_mangle]
pub unsafe extern "C" fn __res_hostalias(st: *const netdb::ResState, name: *const c_char, b: *mut c_char, n: size_t) -> *const c_char {
    // RES_NOALIASES
    if netdb::options(st) & 0x1000 != 0 {
        return ptr::null();
    }
    match host_alias(text(name)) {
        Some(a) => {
            let k = a.len().min(n.saturating_sub(1));
            put(&a[..k], b, n);
            b
        }
        None => ptr::null(),
    }
}
#[no_mangle]
pub unsafe extern "C" fn __hostalias(name: *const c_char) -> *const c_char {
    host_alias(text(name)).map_or(ptr::null(), |a| keep!(a).cast_const())
}
unsafe fn joined(name: *const c_char, domain: *const c_char) -> Vec<u8> {
    let mut n = text(name).to_vec();
    if domain.is_null() {
        if n.last() == Some(&b'.') {
            n.pop();
        }
    } else {
        n.push(b'.');
        n.extend_from_slice(text(domain));
    }
    n.push(0);
    n
}
#[no_mangle]
pub unsafe extern "C" fn res_nquerydomain(st: *mut netdb::ResState, name: *const c_char, domain: *const c_char, class: c_int, kind: c_int, ans: *mut u8, n: c_int) -> c_int {
    let q = joined(name, domain);
    if q.len() > 1025 {
        *netdb::__h_errno_location() = 3;
        return -1;
    }
    netdb::__res_nquery(st, q.as_ptr(), class, kind, ans, n)
}
c! {
    res_querydomain(name: *const c_char, domain: *const c_char, class: c_int, kind: c_int, ans: *mut u8, n: c_int) -> c_int = res_nquerydomain(netdb::__res_state(), name, domain, class, kind, ans, n);
}

// --- network numbers -------------------------------------------------------------------------------------------------------

/// "10.1/16", or "0x0a01": the number of bits, and the bytes.
fn network(s: &[u8], room: usize) -> Result<(c_int, Vec<u8>), c_int> {
    let mut out: Vec<u8> = Vec::new();
    let mut i = 0;
    if s.len() > 2 && s[0] == b'0' && s[1] | 32 == b'x' && s[2].is_ascii_hexdigit() {
        i = 2;
        let mut half = None;
        while i < s.len() && s[i].is_ascii_hexdigit() {
            let v = (s[i] as char).to_digit(16).unwrap_or(0) as u8;
            half = match half {
                None => Some(v),
                Some(h) => {
                    out.push(h << 4 | v);
                    None
                }
            };
            i += 1;
        }
        if let Some(h) = half {
            out.push(h << 4);
        }
    } else if s.first().is_some_and(u8::is_ascii_digit) {
        loop {
            let start = i;
            let mut v = 0u32;
            while i < s.len() && s[i].is_ascii_digit() {
                v = v * 10 + u32::from(s[i] - b'0');
                if v > 255 {
                    return Err(ENOENT);
                }
                i += 1;
            }
            if i == start {
                return Err(ENOENT);
            }
            out.push(v as u8);
            if s.get(i) != Some(&b'.') {
                break;
            }
            i += 1;
        }
    } else {
        return Err(ENOENT);
    }
    let mut bits = -1;
    if s.get(i) == Some(&b'/') && s.get(i + 1).is_some_and(u8::is_ascii_digit) && !out.is_empty() {
        bits = 0;
        i += 1;
        while i < s.len() && s[i].is_ascii_digit() {
            bits = bits * 10 + c_int::from(s[i] - b'0');
            if bits > 32 {
                return Err(EMSGSIZE);
            }
            i += 1;
        }
    }
    if i != s.len() {
        return Err(ENOENT);
    }
    if bits == -1 {
        // By the old classes, unless there are more bytes than that.
        bits = match out[0] {
            240.. => 32,
            224.. => 8,
            192.. => 24,
            128.. => 16,
            _ => 8,
        };
        bits = bits.max(8 * out.len() as c_int);
        if bits == 8 && out[0] == 224 {
            bits = 4;
        }
    }
    while (out.len() as c_int) < (bits + 7) / 8 {
        out.push(0);
    }
    if out.len() > room { Err(EMSGSIZE) } else { Ok((bits, out)) }
}
#[no_mangle]
pub unsafe extern "C" fn inet_net_pton(family: c_int, s: *const c_char, dst: *mut u8, n: size_t) -> c_int {
    if family != 2 {
        return fail(97);
    }
    match network(text(s), n) {
        Ok((bits, v)) => {
            ptr::copy_nonoverlapping(v.as_ptr(), dst, v.len());
            bits
        }
        Err(e) => fail(e),
    }
}
#[no_mangle]
pub unsafe extern "C" fn inet_net_ntop(family: c_int, src: *const u8, bits: c_int, b: *mut c_char, n: size_t) -> *mut c_char {
    let s = match family {
        2 if (0..=32).contains(&bits) => {
            let mut v: Vec<String> = (0..bits as usize / 8).map(|i| format!("{}", *src.add(i))).collect();
            if bits % 8 != 0 {
                v.push(format!("{}", *src.add(bits as usize / 8) & (0xffu16 << (8 - bits % 8)) as u8));
            }
            format!("{}/{bits}", if bits == 0 { "0".into() } else { v.join(".") })
        }
        10 if (0..=128).contains(&bits) => {
            let mut a = [0u8; 16];
            let k = (bits as usize).div_ceil(8);
            ptr::copy_nonoverlapping(src, a.as_mut_ptr(), k);
            if bits % 8 != 0 {
                a[k - 1] &= (0xffu16 << (8 - bits % 8)) as u8;
            }
            format!("{}/{bits}", core::net::Ipv6Addr::from(a))
        }
        2 | 10 => {
            fail(EINVAL);
            return ptr::null_mut();
        }
        _ => {
            fail(97);
            return ptr::null_mut();
        }
    };
    if put(s.as_bytes(), b, n) {
        return b;
    }
    fail(EMSGSIZE);
    ptr::null_mut()
}
#[no_mangle]
pub unsafe extern "C" fn inet_neta(mut net: u32, b: *mut c_char, n: size_t) -> *mut c_char {
    let mut v = Vec::new();
    while net != 0 {
        let top = net >> 24;
        net <<= 8;
        if top != 0 {
            v.push(format!("{top}"));
        }
    }
    let s = if v.is_empty() { "0.0.0.0".into() } else { v.join(".") };
    if put(s.as_bytes(), b, n) {
        return b;
    }
    fail(EMSGSIZE);
    ptr::null_mut()
}
/// OSI addresses: 0x47.0005.80...
fn nsap_text(d: &[u8]) -> Vec<u8> {
    let mut o = b"0x".to_vec();
    for (i, b) in d.iter().take(255).enumerate() {
        o.extend_from_slice(format!("{b:02X}").as_bytes());
        if i % 2 == 0 && i + 1 < d.len() {
            o.push(b'.');
        }
    }
    o
}
#[no_mangle]
pub unsafe extern "C" fn inet_nsap_addr(s: *const c_char, dst: *mut u8, most: c_int) -> u32 {
    let s = text(s);
    if s.len() < 2 || s[0] != b'0' || s[1] | 32 != b'x' {
        return 0;
    }
    let (mut n, mut half) = (0, None);
    for c in &s[2..] {
        if matches!(c, b'.' | b'+' | b'/') {
            continue;
        }
        let Some(v) = (*c as char).to_digit(16) else { return 0 };
        if n >= most {
            return n as u32;
        }
        half = match half {
            None => Some(v),
            Some(h) => {
                *dst.add(n as usize) = (h << 4 | v) as u8;
                n += 1;
                None
            }
        };
    }
    if half.is_some() { 0 } else { n as u32 }
}

// --- base 64 ----------------------------------------------------------------------------------------------------------------------

const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
#[no_mangle]
pub unsafe extern "C" fn __b64_ntop(src: *const u8, len: size_t, b: *mut c_char, n: size_t) -> c_int {
    let mut o = Vec::new();
    for c in core::slice::from_raw_parts(src, len).chunks(3) {
        let v = u32::from(c[0]) << 16 | u32::from(*c.get(1).unwrap_or(&0)) << 8 | u32::from(*c.get(2).unwrap_or(&0));
        for i in 0..4 {
            o.push(if i <= c.len() { DIGITS[(v >> (18 - 6 * i) & 63) as usize] } else { b'=' });
        }
    }
    if put(&o, b, n) { o.len() as c_int } else { -1 }
}
#[no_mangle]
pub unsafe extern "C" fn __b64_pton(s: *const c_char, dst: *mut u8, room: size_t) -> c_int {
    let s: Vec<u8> = text(s).iter().copied().filter(|c| !matches!(c, b' ' | 9..=13)).collect();
    let end = s.iter().position(|c| *c == b'=').unwrap_or(s.len());
    let (mut out, mut v, mut bits) = (Vec::new(), 0u32, 0);
    for c in &s[..end] {
        let Some(d) = DIGITS.iter().position(|x| x == c) else { return -1 };
        v = v << 6 | d as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((v >> bits) as u8);
            v &= (1 << bits) - 1;
        }
    }
    // Whole groups of four, with zeros in what is left over.
    let pad = &s[end..];
    let need = [0, 9, 2, 1][end % 4];
    if pad.len() != need || pad.iter().any(|c| *c != b'=') || v != 0 {
        return -1;
    }
    if !dst.is_null() {
        if out.len() > room {
            return -1;
        }
        ptr::copy_nonoverlapping(out.as_ptr(), dst, out.len());
    }
    out.len() as c_int
}

// --- LOC records: a place on earth ----------------------------------------------------------------------------------------------------

fn size_text(p: u8) -> String {
    let (m, e) = (u64::from(p >> 4) % 10, u32::from(p & 15) % 10);
    let v = m * 10u64.pow(e);
    format!("{}.{:02}", v / 100, v % 100)
}
fn loc_text(d: &[u8]) -> Option<String> {
    if d.len() < 16 {
        return None;
    }
    if d[0] != 0 {
        return Some("; error: unknown LOC RR version".into());
    }
    let n = |i: usize| i64::from(u32::from_be_bytes([d[i], d[i + 1], d[i + 2], d[i + 3]]));
    let angle = |v: i64, plus: char, minus: char| {
        let v = v - (1 << 31);
        let (side, v) = if v < 0 { (minus, -v) } else { (plus, v) };
        format!("{} {:02} {:02}.{:03} {side}", v / 3_600_000, v / 60_000 % 60, v / 1000 % 60, v % 1000)
    };
    let alt = n(12) - 10_000_000;
    let sign = if alt < 0 { "-" } else { "" };
    let alt = alt.abs();
    Some(format!("{} {} {sign}{}.{:02}m {}m {}m {}m", angle(n(4), 'N', 'S'), angle(n(8), 'E', 'W'), alt / 100, alt % 100, size_text(d[1]), size_text(d[2]), size_text(d[3])))
}
#[no_mangle]
pub unsafe extern "C" fn __loc_ntoa(d: *const u8, b: *mut c_char) -> *const c_char {
    let s = loc_text(core::slice::from_raw_parts(d, 16)).unwrap_or_default();
    if b.is_null() {
        return keep!(s);
    }
    put(s.as_bytes(), b, 256);
    b
}
/// Centimetres as one digit and a power of ten.
fn size_byte(s: &[u8]) -> u8 {
    let digits = |s: &[u8]| s.iter().take_while(|c| c.is_ascii_digit()).fold(0u64, |v, c| v * 10 + u64::from(c - b'0'));
    let dot = s.iter().position(|c| *c == b'.');
    let cm = match dot {
        Some(i) => {
            let f = &s[i + 1..];
            let digit = |k: usize| f.get(k).filter(|c| c.is_ascii_digit()).map_or(0, |c| u64::from(c - b'0'));
            digit(0) * 10 + if f.first().is_some_and(u8::is_ascii_digit) { digit(1) } else { 0 }
        }
        None => 0,
    };
    let v = digits(s) * 100 + cm;
    let mut e = 0;
    while e < 9 && v >= 10u64.pow(e + 1) {
        e += 1;
    }
    let m = (v / 10u64.pow(e)).min(9);
    (m << 4) as u8 | e as u8
}
#[no_mangle]
pub unsafe extern "C" fn __loc_aton(s: *const c_char, d: *mut u8) -> u32 {
    let s = text(s);
    let mut w = s.split(|c| c.is_ascii_whitespace()).filter(|w| !w.is_empty()).peekable();
    let number = |w: &[u8]| core::str::from_utf8(w).ok()?.parse::<i64>().ok();
    let mut angle = |plus: u8, minus: u8, most: i64| -> Option<u32> {
        let mut v = number(w.next()?)? * 3_600_000;
        let mut unit = 60_000;
        loop {
            let x = w.next()?;
            let c = x[0].to_ascii_uppercase();
            if c == plus || c == minus {
                if v > most * 3_600_000 {
                    return None;
                }
                return Some(((1i64 << 31) + if c == plus { v } else { -v }) as u32);
            }
            let dot = x.iter().position(|c| *c == b'.').unwrap_or(x.len());
            v += number(&x[..dot])? * unit;
            if dot < x.len() {
                let f: Vec<u8> = x[dot + 1..].iter().copied().chain(core::iter::repeat(b'0')).take(3).collect();
                v += number(&f)?;
            }
            unit = 1000;
        }
    };
    let (Some(lat), Some(long)) = (angle(b'N', b'S', 90), angle(b'E', b'W', 180)) else { return 0 };
    let Some(a) = w.next() else { return 0 };
    let (sign, a) = match a[0] {
        b'-' => (-1, &a[1..]),
        b'+' => (1, &a[1..]),
        _ => (1, a),
    };
    let dot = a.iter().position(|c| *c == b'.').unwrap_or(a.len());
    let whole: i64 = a[..dot].iter().take_while(|c| c.is_ascii_digit()).fold(0, |v, c| v * 10 + i64::from(c - b'0'));
    let cents: i64 = a[dot..].iter().skip(1).take(2).filter(|c| c.is_ascii_digit()).fold(0, |v, c| v * 10 + i64::from(c - b'0'));
    let alt = (10_000_000 + sign * (whole * 100 + cents)) as u32;
    let mut sizes = [0x12, 0x16, 0x13];
    for z in &mut sizes {
        if let Some(x) = w.next() {
            *z = size_byte(x);
        }
    }
    let mut o = alloc::vec![0, sizes[0], sizes[1], sizes[2]];
    for v in [lat, long, alt] {
        o.extend(v.to_be_bytes());
    }
    ptr::copy_nonoverlapping(o.as_ptr(), d, 16);
    16
}
