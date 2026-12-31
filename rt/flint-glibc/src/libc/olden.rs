//! The oldest corners of glibc: running commands on other computers the 1980s way (rcmd, rexec,
//! .rhosts, .netrc), profiling (gmon.out), malloc's checks, and variables nobody should need.

use super::stdio::{self, FILE};
use crate::fl;
use crate::fl::sys::{sc1, sc2, sc3, sc6};
use alloc::format;
use alloc::vec::Vec;
use core::ffi::c_void;
use core::ptr;
use core::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

type c_char = u8;
type c_int = i32;
type P = *mut c_void;

const EINVAL: c_int = 22;
const EADDRINUSE: c_int = 98;
const EAFNOSUPPORT: c_int = 97;
const EAGAIN: c_int = 11;
const AF_INET: u16 = 2;
const AF_INET6: u16 = 10;

fn fail(e: c_int) -> c_int {
    fl::errno::set(e);
    -1
}
extern "C" {
    fn getaddrinfo(n: *const c_char, s: *const c_char, h: *const Info, r: *mut *mut Info) -> c_int;
    fn freeaddrinfo(r: *mut Info);
    fn gai_strerror(e: c_int) -> *const c_char;
    fn innetgr(g: *const c_char, h: *const c_char, u: *const c_char, d: *const c_char) -> c_int;
    fn getpwnam(n: *const c_char) -> *const Passwd;
    fn seteuid(u: u32) -> c_int;
    fn strerror(e: c_int) -> *const c_char;
    fn getpass(p: *const c_char) -> *mut c_char;
    fn getlogin() -> *const c_char;
    fn strdup(s: *const c_char) -> *mut c_char;
    fn sigaction(sig: c_int, new: *const c_void, old: *mut c_void) -> c_int;
}
#[repr(C)]
struct Info {
    flags: c_int,
    family: c_int,
    socktype: c_int,
    protocol: c_int,
    len: u32,
    addr: *mut u8,
    canon: *mut c_char,
    next: *mut Info,
}
#[repr(C)]
struct Passwd {
    name: *const c_char,
    passwd: *const c_char,
    uid: u32,
    gid: u32,
    gecos: *const c_char,
    dir: *const c_char,
    shell: *const c_char,
}
unsafe fn warn(m: &[u8]) {
    stdio::put_bytes(stdio::stderr_file(), &[m, b"\n"].concat());
}
/// The same with the program's name in front
unsafe fn tell(m: &[u8]) {
    warn(&[fl::mem::cstr(*super::start::PROGNAME), b": ", m].concat());
}
unsafe fn why(e: c_int) -> &'static [u8] {
    fl::mem::cstr(strerror(e))
}
/// From malloc, for the program to free or keep
unsafe fn give(s: &[u8]) -> *mut c_char {
    strdup([s, b"\0"].concat().as_ptr())
}

// --- ports only root can have -----------------------------------------------------------------------------

/// How long an address of this family is, 0 if unknown
#[no_mangle]
pub extern "C" fn __libc_sa_len(family: u16) -> c_int {
    match family {
        1 => 110,
        2 | 3 | 4 | 5 | 19 => 16,
        18 => 32,
        10 | 11 => 28,
        17 => 20,
        _ => 0,
    }
}
unsafe fn socket(family: u16) -> c_int {
    fl::sys::ret_i(sc3(41, family.into(), 1, 0))
}
unsafe fn close(fd: c_int) {
    sc1(3, fd as usize);
}
/// A socket on the highest free port up to *port that only root can have.
#[no_mangle]
pub unsafe extern "C" fn rresvport_af(port: *mut c_int, family: u16) -> c_int {
    if family != AF_INET && family != AF_INET6 {
        return fail(EAFNOSUPPORT);
    }
    let s = socket(family);
    if s < 0 {
        return -1;
    }
    *port = (*port).clamp(512, 1023);
    let start = *port;
    loop {
        let mut a = [0u8; 28];
        a[..2].copy_from_slice(&family.to_ne_bytes());
        a[2..4].copy_from_slice(&(*port as u16).to_be_bytes());
        match -sc3(49, s as usize, a.as_ptr() as usize, __libc_sa_len(family) as usize) as c_int {
            0 => return s,
            EADDRINUSE => {}
            e => {
                close(s);
                return fail(e);
            }
        }
        *port = if *port == 512 { 1023 } else { *port - 1 };
        if *port == start {
            close(s);
            return fail(EAGAIN);
        }
    }
}
#[no_mangle]
pub unsafe extern "C" fn rresvport(port: *mut c_int) -> c_int {
    rresvport_af(port, AF_INET)
}
/// Bind a socket to such a port.
#[no_mangle]
pub unsafe extern "C" fn bindresvport(s: c_int, addr: *mut u8) -> c_int {
    static PORT: AtomicU32 = AtomicU32::new(0);
    let mut own = [0u8; 16];
    own[..2].copy_from_slice(&AF_INET.to_ne_bytes());
    let a = if addr.is_null() { own.as_mut_ptr() } else { addr };
    if a.cast::<u16>().read_unaligned() != AF_INET {
        return fail(EAFNOSUPPORT);
    }
    let mut port = PORT.load(Ordering::Relaxed);
    if port == 0 {
        port = 600 + sc1(39, 0) as u32 % 424;
    }
    let mut e = EADDRINUSE;
    for i in 0..424 + 88 {
        // First 600 to 1023, then what is below
        if i == 424 {
            port = 512;
        }
        a.add(2).cast::<[u8; 2]>().write((port as u16).to_be_bytes());
        port = match (i, port) {
            (_, 1023) => 600,
            (_, p) => p + 1,
        };
        e = -sc3(49, s as usize, a as usize, 16) as c_int;
        if e != EADDRINUSE {
            break;
        }
    }
    PORT.store(if port < 600 { 600 } else { port }, Ordering::Relaxed);
    if e == 0 { 0 } else { fail(e) }
}

// --- rcmd and rexec -------------------------------------------------------------------------------------------

unsafe fn lookup(host: *const c_char, port: u16, family: u16) -> Result<*mut Info, c_int> {
    let mut h: Info = core::mem::zeroed();
    (h.flags, h.family, h.socktype) = (2, family.into(), 1); // AI_CANONNAME
    let service = format!("{port}\0");
    let mut r = ptr::null_mut();
    match getaddrinfo(host, service.as_ptr(), &h, &mut r) {
        0 => Ok(r),
        e => Err(e),
    }
}
unsafe fn write(fd: c_int, mut b: &[u8]) -> bool {
    while !b.is_empty() {
        let n = sc3(1, fd as usize, b.as_ptr() as usize, b.len());
        if n <= 0 && n != -4 {
            return false;
        }
        b = &b[n.max(0) as usize..];
    }
    true
}
unsafe fn read_one(fd: c_int) -> Option<u8> {
    let mut c = 0u8;
    loop {
        match sc3(0, fd as usize, ptr::addr_of_mut!(c) as usize, 1) {
            1 => return Some(c),
            -4 => {}
            _ => return None,
        }
    }
}
/// Wait for the other side's connection for error output on `listening`; close that.
unsafe fn second(listening: c_int, main: c_int) -> Result<(c_int, u16), c_int> {
    // Whichever comes first: the connection, or an answer that there will be none
    let mut p = [[main as u32, 1], [listening as u32, 1]];
    let r = sc3(7, p.as_mut_ptr() as usize, 2, usize::MAX);
    if r < 1 || p[1][1] >> 16 & 1 == 0 {
        close(listening);
        return Err(if r < 0 { -r as c_int } else { 0 });
    }
    let mut a = [0u8; 28];
    let mut len = 28u32;
    let s = sc3(43, listening as usize, a.as_mut_ptr() as usize, ptr::addr_of_mut!(len) as usize);
    close(listening);
    if s < 0 { Err(-s as c_int) } else { Ok((s as c_int, u16::from_be_bytes([a[2], a[3]]))) }
}
/// The rest of both protocols: the server answers with 0, or with 1 and a message.
unsafe fn answer(s: c_int) -> bool {
    match read_one(s) {
        Some(0) => true,
        Some(_) => {
            while let Some(c) = read_one(s) {
                sc3(1, 2, ptr::addr_of!(c) as usize, 1);
                if c == b'\n' {
                    break;
                }
            }
            false
        }
        None => false,
    }
}
/// The canonical name of the host, as *ahost becomes
unsafe fn canonical(r: *const Info, ahost: *mut *mut c_char, keep: *mut *mut c_char) {
    if !(*r).canon.is_null() {
        super::umem::free((*keep).cast());
        *keep = strdup((*r).canon);
        *ahost = *keep;
    }
}

#[no_mangle]
pub unsafe extern "C" fn rcmd_af(ahost: *mut *mut c_char, rport: u16, locuser: *const c_char, remuser: *const c_char, cmd: *const c_char, fd2p: *mut c_int, family: u16) -> c_int {
    static mut NAME: *mut c_char = ptr::null_mut();
    if !matches!(family, 0 | AF_INET | AF_INET6) {
        return fail(EAFNOSUPPORT);
    }
    let port = u16::from_be(rport);
    let r = match lookup(*ahost, port, family) {
        Ok(r) => r,
        Err(e) => {
            if e == -2 && !(*ahost).is_null() {
                warn(&[fl::mem::cstr(*ahost), b": Unknown host"].concat());
            } else {
                warn(&[b"rcmd: getaddrinfo: ", fl::mem::cstr(gai_strerror(e))].concat());
            }
            return -1;
        }
    };
    canonical(r, ahost, ptr::addr_of_mut!(NAME));
    // Urgent data from there is for this process, and must not come while things are set up.
    let urgent = 1u64 << 22;
    let mut old = 0u64;
    fl::sys::sc4(14, 0, ptr::addr_of!(urgent) as usize, ptr::addr_of_mut!(old) as usize, 8);
    let done = |v: c_int| {
        fl::sys::sc4(14, 2, ptr::addr_of!(old) as usize, 0, 8);
        v
    };
    let pid = sc1(39, 0) as c_int;
    let mut local = 1023;
    let (mut at, mut refused, mut pause) = (r, false, 1i64);
    let s = loop {
        let s = rresvport_af(&mut local, (*at).family as u16);
        if s < 0 {
            let e = fl::errno::get();
            warn(&if e == EAGAIN { b"rcmd: socket: All ports in use".to_vec() } else { [b"rcmd: socket: ", why(e)].concat() });
            freeaddrinfo(r);
            return done(fail(e));
        }
        sc3(72, s as usize, 8, pid as usize); // F_SETOWN
        let e = -sc3(42, s as usize, (*at).addr as usize, (*at).len as usize) as c_int;
        if e == 0 {
            break s;
        }
        close(s);
        if e == EADDRINUSE {
            local -= 1;
            continue;
        }
        refused |= e == 111;
        if !(*at).next.is_null() {
            warn(&[b"connect to address ", &shown((*at).addr)[..], b": ", why(e)].concat());
            at = (*at).next;
            warn(&[b"Trying ", &shown((*at).addr)[..], b"..."].concat());
            continue;
        }
        if refused && pause <= 16 {
            let t = [pause, 0];
            sc2(35, t.as_ptr() as usize, 0);
            (pause, at, refused) = (pause * 2, r, false);
            continue;
        }
        freeaddrinfo(r);
        warn(&[fl::mem::cstr(*ahost), b": ", why(e)].concat());
        return done(fail(e));
    };
    local -= 1;
    let mut s2 = -1;
    let mut ok = true;
    if fd2p.is_null() {
        ok = write(s, b"\0");
    } else {
        let l = rresvport_af(&mut local, (*at).family as u16);
        if l < 0 {
            ok = false;
        } else {
            sc2(50, l as usize, 1);
            if !write(s, format!("{local}\0").as_bytes()) {
                warn(&[b"rcmd: write (setting up stderr): ", why(fl::errno::get())].concat());
                close(l);
                ok = false;
            } else {
                match second(l, s) {
                    Ok((c, from)) => {
                        s2 = c;
                        if !(512..1024).contains(&from) {
                            warn(b"socket: protocol failure in circuit setup");
                            ok = false;
                        }
                    }
                    Err(e) => {
                        warn(&if e == 0 { b"poll: protocol failure in circuit setup".to_vec() } else { [b"rcmd: poll (setting up stderr): ", why(e)].concat() });
                        ok = false;
                    }
                }
            }
        }
    }
    freeaddrinfo(r);
    if ok {
        for t in [locuser, remuser, cmd] {
            ok = ok && write(s, core::slice::from_raw_parts(t, fl::mem::cstr(t).len() + 1));
        }
        ok = ok && answer(s);
    }
    if !ok {
        if s2 >= 0 {
            close(s2);
        }
        close(s);
        return done(-1);
    }
    if !fd2p.is_null() {
        *fd2p = s2;
    }
    done(s)
}
#[no_mangle]
pub unsafe extern "C" fn rcmd(ahost: *mut *mut c_char, port: u16, l: *const c_char, r: *const c_char, cmd: *const c_char, fd2p: *mut c_int) -> c_int {
    rcmd_af(ahost, port, l, r, cmd, fd2p, AF_INET)
}
unsafe fn shown(a: *const u8) -> Vec<u8> {
    let (ip, len) = if a.cast::<u16>().read_unaligned() == AF_INET { (a.add(4), 4) } else { (a.add(8), 16) };
    let b = core::slice::from_raw_parts(ip, len);
    match <[u8; 4]>::try_from(b) {
        Ok(v4) => format!("{}", core::net::Ipv4Addr::from(v4)).into_bytes(),
        Err(_) => format!("{}", core::net::Ipv6Addr::from(<[u8; 16]>::try_from(b).unwrap_or([0; 16]))).into_bytes(),
    }
}

#[no_mangle]
pub static mut rexecoptions: c_int = 0;
#[no_mangle]
pub unsafe extern "C" fn rexec_af(ahost: *mut *mut c_char, rport: u16, name: *const c_char, pass: *const c_char, cmd: *const c_char, fd2p: *mut c_int, family: u16) -> c_int {
    static mut NAME: *mut c_char = ptr::null_mut();
    let Ok(r) = lookup(*ahost, u16::from_be(rport), family) else { return -1 };
    if (*r).canon.is_null() {
        freeaddrinfo(r);
        return fail(2);
    }
    canonical(r, ahost, ptr::addr_of_mut!(NAME));
    let (mut name, mut pass) = (name, pass);
    ruserpass((*r).canon, &mut name, &mut pass);
    let mut pause = 1i64;
    let s = loop {
        let s = socket((*r).family as u16);
        if s < 0 {
            freeaddrinfo(r);
            warn(&[b"rexec: socket: ", why(fl::errno::get())].concat());
            return -1;
        }
        let e = -sc3(42, s as usize, (*r).addr as usize, (*r).len as usize) as c_int;
        if e == 0 {
            break s;
        }
        close(s);
        if e == 111 && pause <= 16 {
            let t = [pause, 0];
            sc2(35, t.as_ptr() as usize, 0);
            pause *= 2;
            continue;
        }
        freeaddrinfo(r);
        warn(&[fl::mem::cstr(*ahost), b": ", why(e)].concat());
        return fail(e);
    };
    let mut s2 = -1;
    let mut ok = true;
    if fd2p.is_null() {
        ok = write(s, b"\0");
    } else {
        let l = socket((*r).family as u16);
        let mut a = [0u8; 28];
        let mut len = 28u32;
        if l < 0 || sc2(50, l as usize, 1) < 0 || sc3(51, l as usize, a.as_mut_ptr() as usize, ptr::addr_of_mut!(len) as usize) < 0 {
            ok = false;
        } else {
            let port = u16::from_be_bytes([a[2], a[3]]);
            ok = write(s, format!("{port}\0").as_bytes());
            match second(l, s) {
                Ok((c, _)) => s2 = c,
                Err(e) => {
                    warn(&[b"accept: ", why(e)].concat());
                    ok = false;
                }
            }
        }
    }
    freeaddrinfo(r);
    for t in [name, pass, cmd] {
        ok = ok && write(s, core::slice::from_raw_parts(t, fl::mem::cstr(t).len() + 1));
    }
    if !(ok && answer(s)) {
        if s2 >= 0 {
            close(s2);
        }
        close(s);
        return -1;
    }
    if !fd2p.is_null() {
        *fd2p = s2;
    }
    s
}
#[no_mangle]
pub unsafe extern "C" fn rexec(ahost: *mut *mut c_char, port: u16, name: *const c_char, pass: *const c_char, cmd: *const c_char, fd2p: *mut c_int) -> c_int {
    rexec_af(ahost, port, name, pass, cmd, fd2p, AF_INET)
}

fn slurp(path: &[u8]) -> Option<(Vec<u8>, u32, u32, u64)> {
    let p = [path, b"\0"].concat();
    let mut st = [0u64; 18];
    // SAFETY: the path ends with a NUL; the buffers are as long as said.
    unsafe {
        let fd = sc3(2, p.as_ptr() as usize, 0o2000000, 0);
        if fd < 0 {
            return None;
        }
        sc2(5, fd as usize, st.as_mut_ptr() as usize);
        let mut v = Vec::new();
        let mut b = [0u8; 4096];
        loop {
            let n = sc3(0, fd as usize, b.as_mut_ptr() as usize, b.len());
            if n <= 0 {
                break;
            }
            v.extend_from_slice(&b[..n as usize]);
        }
        sc1(3, fd as usize);
        // Mode, owner, links
        Some((v, st[3] as u32, (st[3] >> 32) as u32, st[2]))
    }
}
/// Name and password for a host: from ~/.netrc, or asked for.
#[no_mangle]
pub unsafe extern "C" fn ruserpass(host: *const c_char, aname: *mut *const c_char, apass: *mut *const c_char) -> c_int {
    let home = fl::env::getenv(b"HOME\0".as_ptr());
    let file = if home.is_null() { None } else { slurp(&[fl::mem::cstr(home), b"/.netrc"].concat()) };
    if let Some((text, mode, _, _)) = file {
        let t = tokens(&text);
        let me = {
            let mut u = [0u8; 390];
            sc1(63, u.as_mut_ptr() as usize);
            fl::mem::cstr(u.as_ptr().add(65)).to_vec()
        };
        // "host" also means "host.our.domain".
        let domain: Vec<u8> = me.iter().position(|c| *c == b'.').map_or(Vec::new(), |i| me[i..].to_vec());
        let host = fl::mem::cstr(host);
        let same = |n: &[u8]| n.eq_ignore_ascii_case(host) || !domain.is_empty() && host.len() == n.len() + domain.len() && host[..n.len()].eq_ignore_ascii_case(n) && host[n.len()..].eq_ignore_ascii_case(&domain);
        let mut i = 0;
        while i < t.len() {
            let default = t[i] == b"default";
            if t[i] == b"machine" {
                i += 1;
                if !t.get(i).is_some_and(|n| same(n)) {
                    i += 1;
                    continue;
                }
            } else if !default {
                i += 1;
                continue;
            }
            i += 1;
            while i < t.len() && t[i] != b"machine" && t[i] != b"default" {
                let word = &t[i][..];
                match word {
                    b"login" => {
                        i += 1;
                        if let Some(n) = t.get(i) {
                            if (*aname).is_null() {
                                *aname = give(n);
                            } else if fl::mem::cstr(*aname) != &n[..] {
                                break;
                            }
                        }
                    }
                    b"password" | b"passwd" => {
                        let anonymous = !(*aname).is_null() && fl::mem::cstr(*aname) == b"anonymous";
                        if mode & 0o77 != 0 && !anonymous {
                            tell(b"Error: .netrc file is readable by others.");
                            tell(b"Remove 'password' line or make file unreadable by others.");
                            return -1;
                        }
                        i += 1;
                        if let Some(n) = t.get(i).filter(|_| (*apass).is_null()) {
                            *apass = give(n);
                        }
                    }
                    b"account" => {}
                    b"macdef" => break,
                    w => tell(&[b"Unknown .netrc keyword ", w].concat()),
                }
                i += 1;
            }
            break;
        }
    }
    if (*aname).is_null() {
        let login = getlogin();
        let me: &[u8] = if login.is_null() { b"" } else { fl::mem::cstr(login) };
        stdio::put_bytes(stdio::stdout_file(), &[b"Name (", fl::mem::cstr(host), b":", me, b"): "].concat());
        stdio::fflush(stdio::stdout_file());
        let mut b = [0u8; 256];
        if stdio::fgets(b.as_mut_ptr(), 256, stdio::stdin_file()).is_null() {
            return -1;
        }
        let n = fl::mem::cstr(b.as_ptr()).trim_ascii_end();
        *aname = give(if n.is_empty() { me } else { n });
    }
    if (*apass).is_null() {
        let p = getpass([b"Password (", fl::mem::cstr(host), b":", fl::mem::cstr(*aname), b"): \0"].concat().as_ptr());
        *apass = if p.is_null() { p } else { strdup(p) };
    }
    0
}
/// The words of .netrc: "quoted ones" may have blanks, and \ takes the next character as it is.
fn tokens(t: &[u8]) -> Vec<Vec<u8>> {
    let mut v = Vec::new();
    let mut i = 0;
    let blank = |c: u8| matches!(c, b' ' | b'\t' | b'\n' | b',' | b'\r');
    while i < t.len() {
        if blank(t[i]) {
            i += 1;
            continue;
        }
        let quoted = t[i] == b'"';
        i += usize::from(quoted);
        let mut w = Vec::new();
        while i < t.len() && if quoted { t[i] != b'"' } else { !blank(t[i]) } {
            if t[i] == b'\\' && i + 1 < t.len() {
                i += 1;
            }
            w.push(t[i]);
            i += 1;
        }
        i += usize::from(quoted);
        v.push(w);
    }
    v
}

// --- who may come in without a password: hosts.equiv and .rhosts ------------------------------------------------

#[no_mangle]
pub static mut __check_rhosts_file: c_int = 1;
#[no_mangle]
pub static mut __rcmd_errstr: *const c_char = ptr::null();

/// A list of trusted hosts and users; only one that nobody else can change counts.
unsafe fn trusted_file(path: &[u8], owner: u32) -> Option<Vec<u8>> {
    let mut st = [0u64; 18];
    let p = [path, b"\0"].concat();
    let e: &[u8] = if sc2(6, p.as_ptr() as usize, st.as_mut_ptr() as usize) < 0 {
        b"lstat failed\0"
    } else if st[3] as u32 & 0o170000 != 0o100000 {
        b"not regular file\0"
    } else {
        match slurp(path) {
            None => b"cannot open\0",
            Some((_, _, uid, _)) if uid != 0 && uid != owner => b"bad owner\0",
            Some((_, mode, _, _)) if mode & 0o22 != 0 => b"writeable by other than owner\0",
            Some((_, _, _, links)) if links > 1 => b"hard linked somewhere\0",
            Some((t, _, _, _)) => return Some(t),
        }
    };
    __rcmd_errstr = e.as_ptr();
    None
}
/// 1 yes, -1 no, 0 not this one
unsafe fn in_group(word: &[u8], check: impl Fn(*const c_char) -> c_int, plain: impl Fn(&[u8]) -> bool) -> c_int {
    let c = |s: &[u8]| check([s, b"\0"].concat().as_ptr());
    match word {
        [b'+', b'@', g @ ..] => c(g),
        [b'-', b'@', g @ ..] => -c(g),
        b"-" => -1,
        [b'-', n @ ..] => -c_int::from(plain(n)),
        b"+" => 1,
        [b'+', n @ ..] | n => plain(n).into(),
    }
}
unsafe fn allowed(text: &[u8], addr: &[u8], family: u16, luser: &[u8], ruser: &[u8], rhost: &[u8]) -> bool {
    let c = |s: &[u8]| [s, b"\0"].concat();
    let host_group = |g: *const c_char| innetgr(g, c(rhost).as_ptr(), ptr::null(), ptr::null());
    let user_group = |g: *const c_char| innetgr(g, ptr::null(), c(ruser).as_ptr(), ptr::null());
    let has_address = |n: &[u8]| {
        let mut r = ptr::null_mut();
        let mut h: Info = core::mem::zeroed();
        h.family = family.into();
        if n.is_empty() || getaddrinfo(c(n).as_ptr(), ptr::null(), &h, &mut r) != 0 {
            return false;
        }
        let mut at = r;
        let mut yes = false;
        while !at.is_null() {
            let from = if family == AF_INET { 4 } else { 8 };
            yes |= core::slice::from_raw_parts((*at).addr.add(from), addr.len()) == addr;
            at = (*at).next;
        }
        freeaddrinfo(r);
        yes
    };
    for line in text.split(|c| *c == b'\n') {
        let mut w = line.split(|c| matches!(c, b' ' | b'\t')).filter(|w| !w.is_empty());
        let Some(host) = w.next().filter(|w| w[0] != b'#') else { continue };
        match in_group(host, host_group, has_address) {
            -1 => return false,
            0 => continue,
            _ => {}
        }
        match in_group(w.next().unwrap_or(luser), user_group, |n| n == ruser) {
            0 => {}
            r => return r > 0,
        }
    }
    false
}
unsafe fn may_enter(addr: &[u8], family: u16, root: bool, ruser: *const c_char, luser: *const c_char, rhost: &[u8]) -> bool {
    let (l, r) = (fl::mem::cstr(luser), fl::mem::cstr(ruser));
    if !root && trusted_file(b"/etc/hosts.equiv", 0).is_some_and(|t| allowed(&t, addr, family, l, r, rhost)) {
        return true;
    }
    if __check_rhosts_file == 0 && !root {
        return false;
    }
    let p = getpwnam(luser);
    if p.is_null() {
        return false;
    }
    // Read it as that user: root may not be able to, over a network.
    let (path, uid, me) = ([fl::mem::cstr((*p).dir), b"/.rhosts"].concat(), (*p).uid, sc1(107, 0) as u32);
    seteuid(uid);
    let t = trusted_file(&path, uid);
    seteuid(me);
    t.is_some_and(|t| allowed(&t, addr, family, l, r, rhost))
}
unsafe fn verdict(yes: bool) -> c_int {
    if yes { 0 } else { -1 }
}
#[no_mangle]
pub unsafe extern "C" fn iruserok_af(addr: *const u8, root: c_int, ruser: *const c_char, luser: *const c_char, family: u16) -> c_int {
    let len = match family {
        AF_INET => 4,
        AF_INET6 => 16,
        _ => return 0,
    };
    verdict(may_enter(core::slice::from_raw_parts(addr, len), family, root != 0, ruser, luser, b"-"))
}
#[no_mangle]
pub unsafe extern "C" fn iruserok(addr: u32, root: c_int, ruser: *const c_char, luser: *const c_char) -> c_int {
    iruserok_af(addr.to_ne_bytes().as_ptr(), root, ruser, luser, AF_INET)
}
#[no_mangle]
pub unsafe extern "C" fn ruserok_af(rhost: *const c_char, root: c_int, ruser: *const c_char, luser: *const c_char, family: u16) -> c_int {
    let mut h: Info = core::mem::zeroed();
    h.family = family.into();
    let mut r = ptr::null_mut();
    if getaddrinfo(rhost, ptr::null(), &h, &mut r) != 0 {
        return -1;
    }
    let mut at = r;
    let mut yes = false;
    while !at.is_null() && !yes {
        let f = (*at).family as u16;
        let (from, len) = if f == AF_INET { (4, 4) } else { (8, 16) };
        yes = may_enter(core::slice::from_raw_parts((*at).addr.add(from), len), f, root != 0, ruser, luser, fl::mem::cstr(rhost));
        at = (*at).next;
    }
    freeaddrinfo(r);
    verdict(yes)
}
#[no_mangle]
pub unsafe extern "C" fn ruserok(rhost: *const c_char, root: c_int, ruser: *const c_char, luser: *const c_char) -> c_int {
    ruserok_af(rhost, root, ruser, luser, AF_INET)
}

// --- profiling --------------------------------------------------------------------------------------------------

/// sprofil's struct prof: a buffer, its size in bytes, what it covers, and how fine
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Prof {
    base: *mut u8,
    size: usize,
    off: usize,
    scale: usize,
}
// SAFETY: only read by the signal handler, after the timer is set.
unsafe impl Sync for Prof {}
struct Sampling {
    parts: Vec<Prof>,
    wide: bool,
}
static mut SAMPLING: Sampling = Sampling { parts: Vec::new(), wide: false };
static mut OLD_ACTION: [u64; 19] = [0; 19];
static mut OLD_TIMER: [i64; 4] = [0; 4];
const SIGPROF: c_int = 27;
const ITIMER_PROF: usize = 2;

unsafe extern "C" fn sample(_: c_int, _: P, context: *const usize) {
    // uc_mcontext's RIP
    let pc = *context.add(5 + 16);
    let s = &*ptr::addr_of!(SAMPLING);
    let count = if s.wide { 4 } else { 2 };
    let slot = |p: &Prof| -> Option<usize> {
        let i = ((pc.checked_sub(p.off)? / 2) as u128 * p.scale as u128 / 65536) as usize;
        (i < p.size / count).then_some(i)
    };
    // The last part takes what fits nowhere else, if it is for that.
    let found = s.parts.iter().find_map(|p| slot(p).map(|i| (p, i))).or_else(|| s.parts.last().filter(|p| p.scale == 2 && p.off == 0).map(|p| (p, 0)));
    if let Some((p, i)) = found.filter(|f| !f.0.base.is_null()) {
        if s.wide {
            let c = p.base.cast::<u32>().add(i);
            *c = (*c).wrapping_add(1);
        } else {
            let c = p.base.cast::<u16>().add(i);
            *c = (*c).wrapping_add(1);
        }
    }
}
unsafe fn sampling(parts: Vec<Prof>, wide: bool) -> c_int {
    let on = !(*ptr::addr_of!(SAMPLING)).parts.is_empty();
    if on {
        fl::sys::sc3(38, ITIMER_PROF, ptr::addr_of!(OLD_TIMER) as usize, 0);
        sigaction(SIGPROF, ptr::addr_of!(OLD_ACTION).cast(), ptr::null_mut());
        SAMPLING = Sampling { parts: Vec::new(), wide: false };
    }
    if parts.is_empty() {
        return 0;
    }
    SAMPLING = Sampling { parts, wide };
    let mut act = [0u64; 19];
    act[0] = sample as unsafe extern "C" fn(c_int, P, *const usize) as usize as u64;
    act[1] = u64::MAX; // nothing may interrupt it
    act[17] = 0x1000_0004; // SA_RESTART | SA_SIGINFO
    if sigaction(SIGPROF, act.as_ptr().cast(), ptr::addr_of_mut!(OLD_ACTION).cast()) < 0 {
        return -1;
    }
    let us = 1_000_000 / i64::from(__profile_frequency());
    let t = [0, us, 0, us];
    fl::sys::ret_i(sc3(38, ITIMER_PROF, t.as_ptr() as usize, ptr::addr_of_mut!(OLD_TIMER) as usize))
}
#[no_mangle]
pub extern "C" fn __profile_frequency() -> c_int {
    100
}
#[no_mangle]
pub unsafe extern "C" fn profil(buf: *mut u16, size: usize, off: usize, scale: u32) -> c_int {
    sampling(if buf.is_null() { Vec::new() } else { alloc::vec![Prof { base: buf.cast(), size, off, scale: scale as usize }] }, false)
}
#[no_mangle]
pub unsafe extern "C" fn sprofil(p: *const Prof, n: c_int, period: *mut [i64; 2], flags: u32) -> c_int {
    if !period.is_null() {
        *period = [0, 1_000_000 / i64::from(__profile_frequency())];
    }
    if flags & !3 != 0 {
        return fail(EINVAL);
    }
    let mut v = if n > 0 { core::slice::from_raw_parts(p, n as usize).to_vec() } else { Vec::new() };
    v.sort_by_key(|p| core::cmp::Reverse(p.off));
    sampling(v, flags & 1 != 0)
}

/// What gprof reads from gmon.out: how often each function was called by whom, and samples.
struct Gmon {
    low: usize,
    high: usize,
    counts: *mut u16,
    counts_len: usize,
    /// A table of (caller, callee, calls)
    arcs: *mut [AtomicUsize; 3],
    arcs_len: usize,
}
static mut GMON: Gmon = Gmon { low: 0, high: 0, counts: ptr::null_mut(), counts_len: 0, arcs: ptr::null_mut(), arcs_len: 0 };
/// 0 counting, 1 busy, 2 full, 3 off
static GMON_STATE: AtomicU32 = AtomicU32::new(3);

#[no_mangle]
pub unsafe extern "C" fn __monstartup(low: usize, high: usize) {
    // As glibc rounds them: whole buckets
    let (low, high) = (low & !7, (high + 7) & !7);
    let size = high.saturating_sub(low);
    let counts_len = size / 4;
    let arcs_len = (size / 64).clamp(1024, 1 << 20).next_power_of_two();
    let bytes = (counts_len * 2 + arcs_len * 24 + 4095) & !4095;
    let m = sc6(9, 0, bytes, 3, 0x22, usize::MAX, 0);
    if m < 0 {
        warn(b"monstartup: out of memory");
        return;
    }
    let arcs = m as usize as *mut [AtomicUsize; 3];
    GMON = Gmon { low, high, arcs, arcs_len, counts: arcs.add(arcs_len).cast(), counts_len };
    moncontrol(1);
}
#[no_mangle]
pub unsafe extern "C" fn moncontrol(on: c_int) {
    let g = &*ptr::addr_of!(GMON);
    if on != 0 && g.arcs_len != 0 {
        profil(g.counts, g.counts_len * 2, g.low, 0x8000);
        GMON_STATE.store(0, Ordering::Release);
    } else {
        profil(ptr::null_mut(), 0, 0, 0);
        GMON_STATE.store(3, Ordering::Release);
    }
}
unsafe extern "C" fn called(from: usize, own: usize) {
    if GMON_STATE.compare_exchange(0, 1, Ordering::Acquire, Ordering::Relaxed).is_err() {
        return;
    }
    let g = &*ptr::addr_of!(GMON);
    let mut full = false;
    if (g.low..=g.high).contains(&from) {
        let mask = g.arcs_len - 1;
        let mut i = (from ^ own.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 20) & mask;
        full = true;
        for _ in 0..g.arcs_len {
            let a = &*g.arcs.add(i);
            let n = a[2].load(Ordering::Relaxed);
            if n == 0 {
                a[0].store(from, Ordering::Relaxed);
                a[1].store(own, Ordering::Relaxed);
            }
            if n == 0 || a[0].load(Ordering::Relaxed) == from && a[1].load(Ordering::Relaxed) == own {
                a[2].store(n + 1, Ordering::Relaxed);
                full = false;
                break;
            }
            i = (i + 1) & mask;
        }
    }
    GMON_STATE.store(if full { 2 } else { 0 }, Ordering::Release);
}
/// What -pg puts at the start of every function: registers with arguments must survive it.
macro_rules! count_calls {
    ($($name:ident: $own:literal, $from:literal;)*) => { $(
        #[no_mangle]
        #[unsafe(naked)]
        pub unsafe extern "C" fn $name() {
            core::arch::naked_asm!(
                "sub rsp, 200",
                "mov [rsp + 128], rax", "mov [rsp + 136], rcx", "mov [rsp + 144], rdx", "mov [rsp + 152], rsi",
                "mov [rsp + 160], rdi", "mov [rsp + 168], r8", "mov [rsp + 176], r9", "mov [rsp + 184], r10", "mov [rsp + 192], r11",
                "movups [rsp], xmm0", "movups [rsp + 16], xmm1", "movups [rsp + 32], xmm2", "movups [rsp + 48], xmm3",
                "movups [rsp + 64], xmm4", "movups [rsp + 80], xmm5", "movups [rsp + 96], xmm6", "movups [rsp + 112], xmm7",
                concat!("mov rsi, ", $own), concat!("mov rdi, ", $from),
                // The stack may be off by 8 here.
                "push rbp", "mov rbp, rsp", "and rsp, -16", "call {f}", "mov rsp, rbp", "pop rbp",
                "movups xmm0, [rsp]", "movups xmm1, [rsp + 16]", "movups xmm2, [rsp + 32]", "movups xmm3, [rsp + 48]",
                "movups xmm4, [rsp + 64]", "movups xmm5, [rsp + 80]", "movups xmm6, [rsp + 96]", "movups xmm7, [rsp + 112]",
                "mov rax, [rsp + 128]", "mov rcx, [rsp + 136]", "mov rdx, [rsp + 144]", "mov rsi, [rsp + 152]",
                "mov rdi, [rsp + 160]", "mov r8, [rsp + 168]", "mov r9, [rsp + 176]", "mov r10, [rsp + 184]", "mov r11, [rsp + 192]",
                "add rsp, 200", "ret", f = sym called)
        }
    )* };
}
count_calls! {
    // Called after the function has set up its frame, and before
    _mcount: "[rsp + 200]", "[rbp + 8]";
    __fentry__: "[rsp + 200]", "[rsp + 208]";
}
#[no_mangle]
pub unsafe extern "C" fn _mcleanup() {
    moncontrol(0);
    let g = &*ptr::addr_of!(GMON);
    if g.arcs_len == 0 {
        return;
    }
    let mut o = b"gmon".to_vec();
    o.extend(1u32.to_le_bytes());
    o.extend([0; 12]);
    if g.counts_len > 0 {
        o.push(0);
        o.extend(g.low.to_le_bytes());
        o.extend(g.high.to_le_bytes());
        o.extend((g.counts_len as u32).to_le_bytes());
        o.extend((__profile_frequency() as u32).to_le_bytes());
        o.extend(b"seconds\0\0\0\0\0\0\0\0s");
        o.extend_from_slice(core::slice::from_raw_parts(g.counts.cast::<u8>(), g.counts_len * 2));
    }
    for i in 0..g.arcs_len {
        let [from, own, n] = &*g.arcs.add(i);
        let n = n.load(Ordering::Relaxed);
        if n != 0 {
            o.push(1);
            o.extend(from.load(Ordering::Relaxed).to_le_bytes());
            o.extend(own.load(Ordering::Relaxed).to_le_bytes());
            o.extend((n as u32).to_le_bytes());
        }
    }
    let prefix = fl::env::getenv(b"GMON_OUT_PREFIX\0".as_ptr());
    let name = if prefix.is_null() { b"gmon.out\0".to_vec() } else { [fl::mem::cstr(prefix), format!(".{}\0", sc1(39, 0)).as_bytes()].concat() };
    let fd = sc3(2, name.as_ptr() as usize, 0o401101, 0o666); // write, create, empty, not through a link
    if fd < 0 {
        warn(&[b"_mcleanup: ", &name[..name.len() - 1], b": ", why(-fd as c_int)].concat());
        return;
    }
    write(fd as c_int, &o);
    sc1(3, fd as usize);
    sc2(11, g.arcs as usize, (g.counts_len * 2 + g.arcs_len * 24 + 4095) & !4095);
    GMON = Gmon { low: 0, high: 0, counts: ptr::null_mut(), counts_len: 0, arcs: ptr::null_mut(), arcs_len: 0 };
}
/// For programs with -finstrument-functions that define neither of these
#[no_mangle]
pub extern "C" fn __cyg_profile_func_enter(_f: P, _site: P) {}
#[no_mangle]
pub extern "C" fn __cyg_profile_func_exit(_f: P, _site: P) {}
/// Calls through pointers, for LD_PROFILE, which nothing here writes
#[no_mangle]
pub extern "C" fn _dl_mcount_wrapper(_own: P) {}
#[no_mangle]
pub extern "C" fn _dl_mcount_wrapper_check(_own: P) {}

// --- checks of the heap ---------------------------------------------------------------------------------------------

// Since glibc 2.34 these only do something with libc_malloc_debug.so preloaded; without it they say
// so, as here.
#[no_mangle]
pub extern "C" fn mcheck(_f: P) -> c_int {
    -1
}
#[no_mangle]
pub extern "C" fn mcheck_pedantic(_f: P) -> c_int {
    -1
}
#[no_mangle]
pub extern "C" fn mcheck_check_all() {}
#[no_mangle]
pub extern "C" fn mprobe(_p: P) -> c_int {
    -1 // MCHECK_DISABLED
}
#[no_mangle]
pub extern "C" fn mtrace() {}
#[no_mangle]
pub extern "C" fn muntrace() {}
/// For leak checkers: forget what was only kept to be faster next time.
#[no_mangle]
pub unsafe extern "C" fn __libc_freeres() {
    fl::malloc::trim();
}

// --- odds and ends --------------------------------------------------------------------------------------------------------

struct Texts([&'static [u8; 32]; 5]);
/// The messages of h_errno
#[no_mangle]
pub static h_errlist: Texts = Texts([
    b"Resolver Error 0 (no error)\0\0\0\0\0",
    b"Unknown host\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0",
    b"Host name lookup failure\0\0\0\0\0\0\0\0",
    b"Unknown server error\0\0\0\0\0\0\0\0\0\0\0\0",
    b"No address associated with name\0",
]);
#[no_mangle]
pub static h_nerr: c_int = 5;
/// How the 387 starts: a program that defines its own gets that.
#[no_mangle]
pub static __fpu_control: u16 = 0x037f;
pub unsafe fn bind(scope: &[*mut crate::loader::Dso]) {
    if let Some(a) = super::start::program_copy(scope, &[b"__fpu_control"]) {
        let w = *(a as *const u16);
        if w != __fpu_control {
            core::arch::asm!("fldcw [{}]", in(reg) &w, options(nostack));
        }
    }
}
#[no_mangle]
pub unsafe extern "C" fn __res_randomid() -> u32 {
    let mut id = 0u16;
    sc3(318, ptr::addr_of_mut!(id) as usize, 2, 0);
    id.into()
}
#[no_mangle]
pub unsafe extern "C" fn __libc_init_first(argc: c_int, argv: *mut *mut c_char, _env: *mut *mut c_char) {
    super::start::set_args(argc, argv);
}
/// With `signal` a signal to let through, otherwise a mask
#[no_mangle]
pub unsafe extern "C" fn __sigpause(sig_or_mask: c_int, signal: c_int) -> c_int {
    extern "C" {
        fn __xpg_sigpause(sig: c_int) -> c_int;
        fn sigpause(mask: c_int) -> c_int;
    }
    if signal != 0 { __xpg_sigpause(sig_or_mask) } else { sigpause(sig_or_mask) }
}
/// If the name is an address already, its entry: 1 (and *result, or *status). 0 for a real name.
#[no_mangle]
pub unsafe extern "C" fn __nss_hostname_digits_dots(name: *const c_char, h: *mut super::netdb::Hostent, buffer: *mut *mut c_char, size: *mut usize, len: usize, result: *mut *mut super::netdb::Hostent, status: *mut c_int, family: c_int, herr: *mut c_int) -> c_int {
    let n = fl::mem::cstr(name);
    let v4 = n.first().is_some_and(u8::is_ascii_digit) && n.iter().all(|c| c.is_ascii_digit() || *c == b'.') && n.last() != Some(&b'.');
    let v6 = n.contains(&b':') && n.iter().all(|c| c.is_ascii_hexdigit() || matches!(c, b':' | b'.'));
    if !v4 && !v6 {
        return 0;
    }
    let family = if family == 0 { if v6 { 10 } else { 2 } } else { family };
    let mut own = ptr::null_mut();
    let r = if result.is_null() { ptr::addr_of_mut!(own) } else { result };
    let len = if size.is_null() { len } else { *size };
    let mut e = super::netdb::gethostbyname2_r(name, family, h, *buffer, len, r, herr);
    // ERANGE: with a size to change, the buffer is the caller's to grow.
    if e == 34 && !size.is_null() {
        let b = super::umem::realloc((*buffer).cast(), 2048).cast::<c_char>();
        if !b.is_null() {
            (*buffer, *size) = (b, 2048);
            e = super::netdb::gethostbyname2_r(name, family, h, b, 2048, r, herr);
        }
    }
    if !status.is_null() {
        *status = if e == 34 { -2 } else if (*r).is_null() { 0 } else { 1 };
    }
    1
}
/// Which databases are looked up where. Flint always asks files, then DNS for hosts; a program may ask
/// for that again, and gets an error for anything that is not here.
#[no_mangle]
pub unsafe extern "C" fn __nss_configure_lookup(db: *const c_char, line: *const c_char) -> c_int {
    const ALL: [&[u8]; 16] = [b"aliases", b"ethers", b"group", b"group_compat", b"gshadow", b"hosts", b"initgroups", b"netgroup", b"networks", b"passwd", b"passwd_compat", b"protocols", b"publickey", b"rpc", b"services", b"shadow"];
    let d = fl::mem::cstr(db);
    if !ALL.contains(&d) && d != b"shadow_compat" {
        return -1;
    }
    let t = fl::mem::cstr(line);
    // NAME [STATUS=action ...] ...
    let mut i = 0;
    while i < t.len() {
        if t[i].is_ascii_whitespace() {
            i += 1;
        } else if t[i] == b'[' {
            let Some(end) = t[i..].iter().position(|c| *c == b']')else { return fail(EINVAL) };
            for a in t[i + 1..i + end].split(u8::is_ascii_whitespace).filter(|a| !a.is_empty()) {
                let a = a.strip_prefix(b"!").unwrap_or(a).to_ascii_lowercase();
                let Some(eq) = a.iter().position(|c| *c == b'=') else { return fail(EINVAL) };
                if ![&b"success"[..], b"notfound", b"unavail", b"tryagain"].contains(&&a[..eq]) || ![&b"return"[..], b"continue", b"merge"].contains(&&a[eq + 1..]) {
                    return fail(EINVAL);
                }
            }
            i += end + 1;
        } else {
            i += t[i..].iter().take_while(|c| !c.is_ascii_whitespace() && **c != b'[').count();
        }
    }
    0
}
/// Print a floating point number the way a printf_info says, for functions given to
/// register_printf_function.
#[no_mangle]
pub unsafe extern "C" fn __printf_fp(f: *mut FILE, i: *const super::hooks::Info, args: *const *const c_void) -> c_int {
    extern "C" {
        fn fprintf(f: *mut FILE, fmt: *const c_char, ...) -> c_int;
    }
    let (fmt, long) = (*i).format();
    if long {
        // A long double goes on the stack whole: two words, as print() makes them.
        return super::printf::long_double(f, &fmt, (*args).cast::<[u64; 2]>().read());
    }
    fprintf(f, fmt.as_ptr(), (*args).cast::<f64>().read())
}

/// What /etc/host.conf says, as glibc's resolver keeps it: whether that was read, how many domains to
/// trim (and which), and flags. Only "multi on" (4) means anything here, and is always so.
#[repr(C)]
pub struct HostConf {
    read: c_int,
    trims: c_int,
    trim: [*const c_char; 4],
    flags: u32,
}
#[no_mangle]
pub static mut _res_hconf: HostConf = HostConf { read: 1, trims: 0, trim: [ptr::null(); 4], flags: 4 };

// --- the processor ------------------------------------------------------------------------------------------------------

/// cpuid registers eax, ebx, ecx, edx: what the processor says, and what can be used
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Feature {
    cpuid: [u32; 4],
    active: [u32; 4],
}
#[no_mangle]
pub unsafe extern "C" fn __x86_get_cpuid_feature_leaf(leaf: u32) -> *const Feature {
    static mut ALL: [Feature; 11] = [Feature { cpuid: [0; 4], active: [0; 4] }; 11];
    static DONE: AtomicU32 = AtomicU32::new(0);
    let all = &mut *ptr::addr_of_mut!(ALL);
    if DONE.load(Ordering::Acquire) == 0 {
        for (i, f) in all[..10].iter_mut().enumerate() {
            *f = feature(i);
        }
        DONE.store(1, Ordering::Release);
    }
    all.as_ptr().add((leaf as usize).min(10))
}
unsafe fn feature(i: usize) -> Feature {
    use core::arch::x86_64::{__cpuid_count, __get_cpuid_max, _xgetbv};
    // The leaves of glibc's enum: 1, 7, 0x80000001, 0xd/1, 0x80000007, 0x80000008, 7/1, 0x19, 0x14/0, 0x24/0
    let (leaf, sub) = [(1, 0), (7, 0), (0x8000_0001, 0), (0xd, 1), (0x8000_0007, 0), (0x8000_0008, 0), (7, 1), (0x19, 0), (0x14, 0), (0x24, 0)][i];
    if leaf > __get_cpuid_max(leaf & 0x8000_0000).0 {
        return Feature { cpuid: [0; 4], active: [0; 4] };
    }
    let r = __cpuid_count(leaf, sub);
    let cpuid = [r.eax, r.ebx, r.ecx, r.edx];
    let has = __cpuid_count(1, 0).ecx;
    #[target_feature(enable = "xsave")]
    unsafe fn states() -> u64 {
        _xgetbv(0)
    }
    let xcr0 = if has >> 27 & 1 == 1 { states() } else { 0 };
    let (ymm, zmm, amx) = (xcr0 & 6 == 6, xcr0 & 0xe6 == 0xe6, xcr0 & 0x60000 == 0x60000);
    let one = |bits: &[u32]| bits.iter().fold(0u32, |v, b| v | 1 << b);
    let mut a = cpuid;
    let mut keep = |reg: usize, always: &[u32], y: &[u32], z: &[u32], m: &[u32]| {
        a[reg] &= one(always) | if ymm { one(y) } else { 0 } | if zmm { one(z) } else { 0 } | if amx { one(m) } else { 0 };
    };
    match i {
        0 => {
            keep(0, &[], &[], &[], &[]);
            keep(1, &[], &[], &[], &[]);
            keep(2, &[0, 1, 9, 13, 19, 20, 22, 23, 25, 26, 27, 30], &[12, 28, 29], &[], &[]);
            keep(3, &[4, 8, 15, 19, 23, 24, 25, 26, 28], &[], &[], &[]);
        }
        1 => {
            keep(0, &[], &[], &[], &[]);
            keep(1, &[0, 3, 4, 8, 9, 11, 18, 19, 23, 24, 29], &[5], &[16, 17, 21, 26, 27, 28, 30, 31], &[]);
            keep(2, &[0, 3, 4, 5, 8, 22, 25, 27, 28], &[9, 10], &[1, 6, 11, 12, 14], &[]);
            keep(3, &[4, 11, 14, 16, 20], &[], &[2, 3, 8, 23], &[22, 24, 25]);
        }
        2 => {
            keep(0, &[], &[], &[], &[]);
            keep(1, &[], &[], &[], &[]);
            keep(2, &[0, 5, 6, 8, 21], &[11, 16], &[], &[]);
            keep(3, &[27], &[], &[], &[]);
        }
        3 => {
            a = [cpuid[0] & if has >> 27 & 1 == 1 { one(&[0, 1, 2, 4]) } else { 0 }, 0, 0, 0];
        }
        5 => {
            keep(0, &[], &[], &[], &[]);
            keep(1, &[9], &[], &[], &[]);
            keep(2, &[], &[], &[], &[]);
            keep(3, &[], &[], &[], &[]);
        }
        6 => {
            keep(0, &[3, 10, 11, 12, 22], &[4, 23], &[5], &[21]);
            keep(1, &[], &[], &[], &[]);
            keep(2, &[], &[], &[], &[]);
            keep(3, &[14], &[4, 5, 19], &[], &[]);
        }
        7 => a = [0, cpuid[1] & one(&[0, 2]), 0, 0],
        9 => {
            // AVX10: how wide its registers may be
            keep(0, &[], &[], &[], &[]);
            keep(1, &[], &[16, 17], &[18], &[]);
            keep(2, &[], &[], &[], &[]);
            keep(3, &[], &[], &[], &[]);
        }
        _ => a = [0; 4],
    }
    Feature { cpuid, active: a }
}
