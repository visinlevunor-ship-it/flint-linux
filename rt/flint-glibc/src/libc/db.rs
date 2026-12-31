//! The system's text databases: passwd, group, shadow, gshadow, services, protocols, networks,
//! rpc, aliases, hosts, ethers, netgroup, fstab, ttys and shells. One reader for all of them:
//! each kind of entry says how to parse a line, and the functions are made from that.

use super::stdio::{self, FILE};
use crate::fl;
use crate::fl::sys::{sc2, sc3};
use alloc::vec::Vec;
use core::ptr;

type c_char = u8;
type c_int = i32;
type size_t = usize;
type Str = *mut c_char;
type List = *mut *mut c_char;

const ENOENT: c_int = 2;
const EINVAL: c_int = 22;
const ERANGE: c_int = 34;

/// The caller's buffer, filled from the front.
pub struct Pack {
    at: *mut u8,
    left: usize,
    full: bool,
}
impl Pack {
    unsafe fn new(b: *mut c_char, n: usize) -> Pack {
        Pack { at: b, left: n, full: false }
    }
    unsafe fn take(&mut self, n: usize, align: usize) -> *mut u8 {
        let skip = self.at.align_offset(align);
        if self.full || skip + n > self.left {
            self.full = true;
            return ptr::null_mut();
        }
        let p = self.at.add(skip);
        self.at = p.add(n);
        self.left -= skip + n;
        p
    }
    unsafe fn bytes(&mut self, s: &[u8]) -> Str {
        let p = self.take(s.len() + 1, 1);
        if !p.is_null() {
            ptr::copy_nonoverlapping(s.as_ptr(), p, s.len());
            *p.add(s.len()) = 0;
        }
        p
    }
    unsafe fn list(&mut self, v: &[&[u8]]) -> List {
        let p = self.take(8 * (v.len() + 1), 8).cast::<Str>();
        for (i, s) in v.iter().enumerate() {
            let q = self.bytes(s);
            if !self.full {
                *p.add(i) = q;
            }
        }
        if !p.is_null() {
            *p.add(v.len()) = ptr::null_mut();
        }
        p
    }
}

/// One kind of entry.
pub trait Row: Sized {
    const FILE: &'static [u8];
    /// None: the line holds no such entry.
    unsafe fn parse(line: &[u8], p: &mut Pack) -> Option<Self>;
    /// What to go by when there is no such file.
    fn fallback() -> Vec<u8> {
        Vec::new()
    }
}

fn read(path: &[u8]) -> Vec<u8> {
    let mut size = 1 << 14;
    loop {
        let mut v = alloc::vec![0u8; size];
        // SAFETY: every path here ends with a NUL.
        let n = unsafe { fl::resolve::read_file(path, &mut v) };
        if n < size {
            v.truncate(n);
            return v;
        }
        size *= 4;
    }
}
fn table<T: Row>() -> Vec<u8> {
    let t = read(T::FILE);
    if t.is_empty() { T::fallback() } else { t }
}
fn words(l: &[u8]) -> Vec<&[u8]> {
    let l = l.split(|c| *c == b'#').next().unwrap_or(b"");
    l.split(|c| c.is_ascii_whitespace()).filter(|w| !w.is_empty()).collect()
}
fn commas(l: &[u8]) -> Vec<&[u8]> {
    l.split(|c| *c == b',').map(<[u8]>::trim_ascii_start).filter(|w| !w.is_empty()).collect()
}
fn num<T: core::str::FromStr>(s: &[u8]) -> Option<T> {
    core::str::from_utf8(s).ok()?.parse().ok()
}
/// A colon-separated line's fields, unless it is empty or a comment.
fn fields(l: &[u8], most: usize) -> Option<Vec<&[u8]>> {
    let l = l.trim_ascii_start();
    if l.is_empty() || l[0] == b'#' {
        return None;
    }
    Some(l.splitn(most, |c| *c == b':').collect())
}

/// The first entry from offset `from` that `want` accepts: an error number (ENOENT if there is
/// none) and the offset after it.
unsafe fn find<T: Row>(text: &[u8], from: usize, want: &dyn Fn(&T) -> bool, out: *mut T, buf: Str, len: usize) -> (c_int, usize) {
    let mut at = from;
    while at < text.len() {
        let end = text[at..].iter().position(|c| *c == b'\n').map_or(text.len(), |i| at + i);
        let mut p = Pack::new(buf, len);
        let row = T::parse(&text[at..end], &mut p);
        if p.full {
            return (ERANGE, at);
        }
        at = end + 1;
        if let Some(r) = row {
            if want(&r) {
                out.write(r);
                return (0, at);
            }
        }
    }
    (ENOENT, at)
}
/// The name of the service on a port, for getnameinfo.
pub unsafe fn service_on(port: u16, proto: &[u8]) -> Option<Vec<u8>> {
    let mut own: Own<Service> = Own::new();
    let r = own.fill(|o, b, n| find(&table::<Service>(), 0, &|e: &Service| e.port == c_int::from(port.to_be()) && fl::mem::cstr(e.proto) == proto, o, b, n).0);
    (!r.is_null()).then(|| fl::mem::cstr((*r).name).to_vec())
}

/// Where the functions without _r keep their answer.
struct Own<T> {
    row: Option<T>,
    buf: Vec<u8>,
}
impl<T: Row> Own<T> {
    const fn new() -> Self {
        Own { row: None, buf: Vec::new() }
    }
    /// Run `f` with a buffer that grows until it is enough.
    unsafe fn fill(&mut self, mut f: impl FnMut(*mut T, Str, usize) -> c_int) -> *mut T {
        if self.buf.is_empty() {
            self.buf.resize(1024, 0);
        }
        let mut row = core::mem::MaybeUninit::uninit();
        loop {
            match f(row.as_mut_ptr(), self.buf.as_mut_ptr(), self.buf.len()) {
                0 => return self.row.insert(row.assume_init()),
                ERANGE if self.buf.len() < 1 << 24 => {
                    let n = self.buf.len() * 2;
                    self.buf.resize(n, 0);
                }
                e => {
                    if e != ENOENT {
                        fl::errno::set(e);
                    }
                    return ptr::null_mut();
                }
            }
        }
    }
}

/// set…ent, end…ent, get…ent and get…ent_r for one kind of entry.
macro_rules! walk {
    ($t:ident, $mod:ident: $set:ident $end:ident $get:ident $get_r:ident) => {
        mod $mod {
            pub static mut AT: usize = 0;
        }
        /// (Some take a "keep the file open" flag, which changes nothing here.)
        #[no_mangle]
        pub unsafe extern "C" fn $set() {
            $mod::AT = 0;
        }
        #[no_mangle]
        pub unsafe extern "C" fn $end() {
            $mod::AT = 0;
        }
        #[no_mangle]
        pub unsafe extern "C" fn $get() -> *mut $t {
            static mut OWN: Own<$t> = Own::new();
            (*ptr::addr_of_mut!(OWN)).fill(|o, b, n| {
                let (e, at) = find(&table::<$t>(), $mod::AT, &|_| true, o, b, n);
                $mod::AT = at;
                e
            })
        }
        #[no_mangle]
        pub unsafe extern "C" fn $get_r(o: *mut $t, b: Str, n: size_t, r: *mut *mut $t) -> c_int {
            let (e, at) = find(&table::<$t>(), $mod::AT, &|_| true, o, b, n);
            $mod::AT = at;
            *r = if e == 0 { o } else { ptr::null_mut() };
            e
        }
    };
}
/// A lookup and its _r form.
macro_rules! lookup {
    ($t:ident: $get:ident $get_r:ident($($a:ident: $at:ty),+), $missing:expr, |$e:ident| $want:expr) => {
        #[no_mangle]
        pub unsafe extern "C" fn $get($($a: $at),+) -> *mut $t {
            static mut OWN: Own<$t> = Own::new();
            (*ptr::addr_of_mut!(OWN)).fill(|o, b, n| find(&table::<$t>(), 0, &|$e: &$t| $want, o, b, n).0)
        }
        #[no_mangle]
        pub unsafe extern "C" fn $get_r($($a: $at),+, o: *mut $t, b: Str, n: size_t, r: *mut *mut $t) -> c_int {
            let e = find(&table::<$t>(), 0, &|$e: &$t| $want, o, b, n).0;
            *r = if e == 0 { o } else { ptr::null_mut() };
            if e == ENOENT { $missing } else { e }
        }
    };
}
/// fget…ent and fget…ent_r: from a stream.
unsafe fn from_stream<T: Row>(f: *mut FILE, o: *mut T, b: Str, n: usize) -> c_int {
    let (mut line, mut cap) = (ptr::null_mut(), 0);
    let start = stdio::ftello(f);
    let e = loop {
        let len = stdio::getline(&mut line, &mut cap, f);
        if len <= 0 {
            break ENOENT;
        }
        let e = find(core::slice::from_raw_parts(line, len as usize), 0, &|_| true, o, b, n).0;
        if e != ENOENT {
            break e;
        }
    };
    super::umem::free(line.cast());
    if e == ERANGE && start >= 0 {
        stdio::fseeko(f, start, 0);
    }
    e
}
macro_rules! stream {
    ($t:ident: $get:ident $get_r:ident) => {
        #[no_mangle]
        pub unsafe extern "C" fn $get(f: *mut FILE) -> *mut $t {
            static mut OWN: Own<$t> = Own::new();
            (*ptr::addr_of_mut!(OWN)).fill(|o, b, n| from_stream(f, o, b, n))
        }
        #[no_mangle]
        pub unsafe extern "C" fn $get_r(f: *mut FILE, o: *mut $t, b: Str, n: size_t, r: *mut *mut $t) -> c_int {
            let e = from_stream(f, o, b, n);
            *r = if e == 0 { o } else { ptr::null_mut() };
            e
        }
    };
}
/// sget…ent and sget…ent_r: from a string.
macro_rules! text {
    ($t:ident: $get:ident $get_r:ident) => {
        #[no_mangle]
        pub unsafe extern "C" fn $get(s: *const c_char) -> *mut $t {
            static mut OWN: Own<$t> = Own::new();
            (*ptr::addr_of_mut!(OWN)).fill(|o, b, n| find(fl::mem::cstr(s), 0, &|_| true, o, b, n).0)
        }
        #[no_mangle]
        pub unsafe extern "C" fn $get_r(s: *const c_char, o: *mut $t, b: Str, n: size_t, r: *mut *mut $t) -> c_int {
            let e = find(fl::mem::cstr(s), 0, &|_| true, o, b, n).0;
            *r = if e == 0 { o } else { ptr::null_mut() };
            e
        }
    };
}
unsafe fn is(s: *const c_char, t: *const c_char) -> bool {
    fl::mem::cstr(s) == fl::mem::cstr(t)
}
unsafe fn items<'a>(l: List) -> impl Iterator<Item = &'a [u8]> {
    (0..).map(move |i| *l.add(i)).take_while(|p| !p.is_null()).map(|p| fl::mem::cstr(p))
}

// --- writing entries -----------------------------------------------------------------------------

/// Fields with ':' or a new line in them would break the file.
unsafe fn clean(s: *const c_char) -> bool {
    s.is_null() || !fl::mem::cstr(s).iter().any(|c| matches!(c, b':' | b'\n'))
}
unsafe fn text_of<'a>(s: *const c_char) -> &'a [u8] {
    if s.is_null() { b"" } else { fl::mem::cstr(s) }
}
unsafe fn joined(l: List) -> Vec<u8> {
    let mut v = Vec::new();
    if !l.is_null() {
        for (i, m) in items(l).enumerate() {
            if i > 0 {
                v.push(b',');
            }
            v.extend_from_slice(m);
        }
    }
    v
}
unsafe fn put(f: *mut FILE, parts: &[&[u8]]) -> c_int {
    let mut l = parts.join(&b':');
    l.push(b'\n');
    let _l = stdio::locked(f);
    if stdio::put_bytes(f, &l) < l.len() { -1 } else { 0 }
}
fn refuse() -> c_int {
    fl::errno::set(EINVAL);
    -1
}

// --- passwd and group ----------------------------------------------------------------------------------

#[repr(C)]
pub struct Passwd {
    name: Str,
    passwd: Str,
    uid: u32,
    gid: u32,
    gecos: Str,
    dir: Str,
    shell: Str,
}
impl Row for Passwd {
    const FILE: &'static [u8] = b"/etc/passwd\0";
    unsafe fn parse(l: &[u8], p: &mut Pack) -> Option<Self> {
        let f = fields(l, 7)?;
        let [name, pass, uid, gid, gecos, dir, shell] = f[..] else { return None };
        Some(Passwd { uid: num(uid)?, gid: num(gid)?, name: p.bytes(name), passwd: p.bytes(pass), gecos: p.bytes(gecos), dir: p.bytes(dir), shell: p.bytes(shell) })
    }
}
walk!(Passwd, passwd: setpwent endpwent getpwent getpwent_r);
stream!(Passwd: fgetpwent fgetpwent_r);
#[no_mangle]
pub unsafe extern "C" fn putpwent(e: *const Passwd, f: *mut FILE) -> c_int {
    if e.is_null() || f.is_null() {
        return refuse();
    }
    let e = &*e;
    if e.name.is_null() || [e.name, e.passwd, e.dir, e.shell].iter().any(|s| !clean(*s)) {
        return refuse();
    }
    // The comment is the one field that is cleaned instead.
    let gecos: Vec<u8> = text_of(e.gecos).iter().map(|c| if matches!(c, b':' | b'\n') { b' ' } else { *c }).collect();
    let (u, g) = (alloc::format!("{}", e.uid), alloc::format!("{}", e.gid));
    put(f, &[text_of(e.name), text_of(e.passwd), u.as_bytes(), g.as_bytes(), &gecos, text_of(e.dir), text_of(e.shell)])
}
/// The name of a user, into a buffer of the caller's (which has to be big enough).
#[no_mangle]
pub unsafe extern "C" fn getpw(uid: u32, b: Str) -> c_int {
    let mut own: Own<Passwd> = Own::new();
    let r = own.fill(|o, b, n| find(&table::<Passwd>(), 0, &|e: &Passwd| e.uid == uid, o, b, n).0);
    if r.is_null() || b.is_null() {
        return refuse();
    }
    let e = &*r;
    let mut l = [text_of(e.name), text_of(e.passwd), alloc::format!("{}", e.uid).as_bytes(), alloc::format!("{}", e.gid).as_bytes(), text_of(e.gecos), text_of(e.dir), text_of(e.shell)].join(&b':');
    l.push(0);
    ptr::copy_nonoverlapping(l.as_ptr(), b, l.len());
    0
}

#[repr(C)]
pub struct Group {
    name: Str,
    passwd: Str,
    gid: u32,
    mem: List,
}
impl Row for Group {
    const FILE: &'static [u8] = b"/etc/group\0";
    unsafe fn parse(l: &[u8], p: &mut Pack) -> Option<Self> {
        let f = fields(l, 4)?;
        let [name, pass, gid, mem] = f[..] else { return None };
        Some(Group { gid: num(gid)?, name: p.bytes(name), passwd: p.bytes(pass), mem: p.list(&commas(mem)) })
    }
}
walk!(Group, group: setgrent endgrent getgrent getgrent_r);
stream!(Group: fgetgrent fgetgrent_r);
#[no_mangle]
pub unsafe extern "C" fn putgrent(e: *const Group, f: *mut FILE) -> c_int {
    if e.is_null() || f.is_null() {
        return refuse();
    }
    let e = &*e;
    if e.name.is_null() || !clean(e.name) || !clean(e.passwd) || !e.mem.is_null() && items(e.mem).any(|m| m.iter().any(|c| matches!(c, b':' | b',' | b'\n'))) {
        return refuse();
    }
    put(f, &[text_of(e.name), text_of(e.passwd), alloc::format!("{}", e.gid).as_bytes(), &joined(e.mem)])
}

// --- shadow and gshadow ------------------------------------------------------------------------------------

#[repr(C)]
pub struct Shadow {
    name: Str,
    passwd: Str,
    /// last change, minimum, maximum, warning, inactive, expiry; -1 for none
    days: [i64; 6],
    flag: u64,
}
impl Row for Shadow {
    const FILE: &'static [u8] = b"/etc/shadow\0";
    unsafe fn parse(l: &[u8], p: &mut Pack) -> Option<Self> {
        let f = fields(l, 9)?;
        if f.len() < 2 {
            return None;
        }
        let mut days = [-1; 6];
        for (d, s) in days.iter_mut().zip(&f[2..]) {
            if !s.is_empty() {
                *d = num(s)?;
            }
        }
        let flag = match f.get(8) {
            Some(s) if !s.trim_ascii().is_empty() => num(s.trim_ascii())?,
            _ => u64::MAX,
        };
        Some(Shadow { name: p.bytes(f[0]), passwd: p.bytes(f[1]), days, flag })
    }
}
walk!(Shadow, shadow: setspent endspent getspent getspent_r);
lookup!(Shadow: getspnam getspnam_r(name: *const c_char), 0, |e| is(e.name, name));
stream!(Shadow: fgetspent fgetspent_r);
text!(Shadow: sgetspent sgetspent_r);
#[no_mangle]
pub unsafe extern "C" fn putspent(e: *const Shadow, f: *mut FILE) -> c_int {
    let e = &*e;
    if e.name.is_null() || !clean(e.name) || !clean(e.passwd) {
        return refuse();
    }
    let days = e.days.map(|d| if d == -1 { alloc::string::String::new() } else { alloc::format!("{d}") });
    let flag = if e.flag == u64::MAX { alloc::string::String::new() } else { alloc::format!("{}", e.flag) };
    let mut v = alloc::vec![text_of(e.name), text_of(e.passwd)];
    v.extend(days.iter().map(|d| d.as_bytes()));
    v.push(flag.as_bytes());
    put(f, &v)
}

#[repr(C)]
pub struct GroupShadow {
    name: Str,
    passwd: Str,
    admins: List,
    members: List,
}
impl Row for GroupShadow {
    const FILE: &'static [u8] = b"/etc/gshadow\0";
    unsafe fn parse(l: &[u8], p: &mut Pack) -> Option<Self> {
        let f = fields(l, 4)?;
        let [name, pass, admins, members] = f[..] else { return None };
        Some(GroupShadow { name: p.bytes(name), passwd: p.bytes(pass), admins: p.list(&commas(admins)), members: p.list(&commas(members)) })
    }
}
walk!(GroupShadow, gshadow: setsgent endsgent getsgent getsgent_r);
lookup!(GroupShadow: getsgnam getsgnam_r(name: *const c_char), 0, |e| is(e.name, name));
stream!(GroupShadow: fgetsgent fgetsgent_r);
text!(GroupShadow: sgetsgent sgetsgent_r);
#[no_mangle]
pub unsafe extern "C" fn putsgent(e: *const GroupShadow, f: *mut FILE) -> c_int {
    let e = &*e;
    if e.name.is_null() || !clean(e.name) || !clean(e.passwd) {
        return refuse();
    }
    put(f, &[text_of(e.name), text_of(e.passwd), &joined(e.admins), &joined(e.members)])
}

static mut PASSWORD_LOCK: c_int = -1;
/// Wait up to 15 seconds for the lock everything that changes these files takes.
#[no_mangle]
pub unsafe extern "C" fn lckpwdf() -> c_int {
    if PASSWORD_LOCK != -1 {
        return -1;
    }
    let fd = fl::sys::ret_i(sc3(fl::sys::OPEN, b"/etc/.pwd.lock\0".as_ptr() as usize, 0o2000101, 0o600));
    if fd < 0 {
        return -1;
    }
    // struct flock: a write lock on the whole file
    let lock: [i64; 4] = [1, 0, 0, 0];
    for _ in 0..150 {
        if sc3(fl::sys::FCNTL, fd as usize, 6, lock.as_ptr() as usize) == 0 {
            PASSWORD_LOCK = fd;
            return 0;
        }
        let tenth = [0i64, 100_000_000];
        sc2(35, tenth.as_ptr() as usize, 0);
    }
    fl::sys::sc1(fl::sys::CLOSE, fd as usize);
    fl::errno::set(110);
    -1
}
#[no_mangle]
pub unsafe extern "C" fn ulckpwdf() -> c_int {
    if PASSWORD_LOCK == -1 {
        return -1;
    }
    fl::sys::sc1(fl::sys::CLOSE, PASSWORD_LOCK as usize);
    PASSWORD_LOCK = -1;
    0
}

// --- services, protocols, networks, rpc ----------------------------------------------------------------------

#[repr(C)]
pub struct Service {
    name: Str,
    aliases: List,
    port: c_int,
    proto: Str,
}
impl Row for Service {
    const FILE: &'static [u8] = b"/etc/services\0";
    unsafe fn parse(l: &[u8], p: &mut Pack) -> Option<Self> {
        let w = words(l);
        let (name, at) = (w.first()?, w.get(1)?);
        let slash = at.iter().position(|c| *c == b'/')?;
        let port: u16 = num(&at[..slash])?;
        Some(Service { name: p.bytes(name), aliases: p.list(&w[2..]), port: port.to_be().into(), proto: p.bytes(&at[slash + 1..]) })
    }
    fn fallback() -> Vec<u8> {
        super::netdb::SERVICES.iter().flat_map(|(n, p, t)| [*n, alloc::format!(" {p}/").as_bytes(), *t, b"\n"].concat()).collect()
    }
}
walk!(Service, service: setservent endservent getservent getservent_r);
lookup!(Service: getservbyname getservbyname_r(name: *const c_char, proto: *const c_char), 0, |e| (is(e.name, name) || items(e.aliases).any(|a| a == fl::mem::cstr(name))) && (proto.is_null() || is(e.proto, proto)));
lookup!(Service: getservbyport getservbyport_r(port: c_int, proto: *const c_char), 0, |e| e.port == port && (proto.is_null() || is(e.proto, proto)));

#[repr(C)]
pub struct Protocol {
    name: Str,
    aliases: List,
    proto: c_int,
}
impl Row for Protocol {
    const FILE: &'static [u8] = b"/etc/protocols\0";
    unsafe fn parse(l: &[u8], p: &mut Pack) -> Option<Self> {
        let w = words(l);
        let proto = num(w.get(1)?)?;
        Some(Protocol { name: p.bytes(w[0]), aliases: p.list(&w[2..]), proto })
    }
    fn fallback() -> Vec<u8> {
        super::netdb::PROTOCOLS.iter().flat_map(|(n, p)| [*n, alloc::format!(" {p}\n").as_bytes()].concat()).collect()
    }
}
walk!(Protocol, protocol: setprotoent endprotoent getprotoent getprotoent_r);
lookup!(Protocol: getprotobyname getprotobyname_r(name: *const c_char), 0, |e| is(e.name, name) || items(e.aliases).any(|a| a == fl::mem::cstr(name)));
lookup!(Protocol: getprotobynumber getprotobynumber_r(proto: c_int), 0, |e| e.proto == proto);

#[repr(C)]
pub struct Rpc {
    name: Str,
    aliases: List,
    number: c_int,
}
impl Row for Rpc {
    const FILE: &'static [u8] = b"/etc/rpc\0";
    unsafe fn parse(l: &[u8], p: &mut Pack) -> Option<Self> {
        let w = words(l);
        let number = num(w.get(1)?)?;
        Some(Rpc { name: p.bytes(w[0]), aliases: p.list(&w[2..]), number })
    }
}
walk!(Rpc, rpc: setrpcent endrpcent getrpcent getrpcent_r);
lookup!(Rpc: getrpcbyname getrpcbyname_r(name: *const c_char), 0, |e| is(e.name, name) || items(e.aliases).any(|a| a == fl::mem::cstr(name)));
lookup!(Rpc: getrpcbynumber getrpcbynumber_r(number: c_int), 0, |e| e.number == number);

#[repr(C)]
pub struct Network {
    name: Str,
    aliases: List,
    family: c_int,
    net: u32,
}
impl Row for Network {
    const FILE: &'static [u8] = b"/etc/networks\0";
    unsafe fn parse(l: &[u8], p: &mut Pack) -> Option<Self> {
        let w = words(l);
        // 127 stands for 127.0.0.0
        let mut net = 0u32;
        let mut parts = w.get(1)?.split(|c| *c == b'.');
        for _ in 0..4 {
            net = net << 8 | u32::from(parts.next().map_or(Some(0), num::<u8>)?);
        }
        Some(Network { name: p.bytes(w[0]), aliases: p.list(&w[2..]), family: 2, net })
    }
}
/// The network and host functions also report through an h_errno of the caller's.
unsafe fn with_h<T>(e: c_int, o: *mut T, r: *mut *mut T, herr: *mut c_int, missing: c_int) -> c_int {
    *r = if e == 0 { o } else { ptr::null_mut() };
    match e {
        0 => return 0,
        ERANGE => *herr = -1,
        _ => *herr = 1,
    }
    if e == ENOENT { missing } else { e }
}
macro_rules! walk_h {
    ($t:ident, $mod:ident: $set:ident $end:ident $get:ident $get_r:ident) => {
        mod $mod {
            pub static mut AT: usize = 0;
        }
        #[no_mangle]
        pub unsafe extern "C" fn $set(_stay: c_int) {
            $mod::AT = 0;
        }
        #[no_mangle]
        pub unsafe extern "C" fn $end() {
            $mod::AT = 0;
        }
        #[no_mangle]
        pub unsafe extern "C" fn $get() -> *mut $t {
            static mut OWN: Own<$t> = Own::new();
            (*ptr::addr_of_mut!(OWN)).fill(|o, b, n| {
                let (e, at) = find(&table::<$t>(), $mod::AT, &|_| true, o, b, n);
                $mod::AT = at;
                e
            })
        }
        #[no_mangle]
        pub unsafe extern "C" fn $get_r(o: *mut $t, b: Str, n: size_t, r: *mut *mut $t, herr: *mut c_int) -> c_int {
            let (e, at) = find(&table::<$t>(), $mod::AT, &|_| true, o, b, n);
            $mod::AT = at;
            with_h(e, o, r, herr, ENOENT)
        }
    };
}
walk_h!(Network, network: setnetent endnetent getnetent getnetent_r);
#[no_mangle]
pub unsafe extern "C" fn getnetbyname_r(name: *const c_char, o: *mut Network, b: Str, n: size_t, r: *mut *mut Network, herr: *mut c_int) -> c_int {
    let e = find(&table::<Network>(), 0, &|e: &Network| is(e.name, name) || items(e.aliases).any(|a| a == fl::mem::cstr(name)), o, b, n).0;
    with_h(e, o, r, herr, 0)
}
#[no_mangle]
pub unsafe extern "C" fn getnetbyaddr_r(net: u32, family: c_int, o: *mut Network, b: Str, n: size_t, r: *mut *mut Network, herr: *mut c_int) -> c_int {
    let e = find(&table::<Network>(), 0, &|e: &Network| e.net == net && (family == 0 || family == 2), o, b, n).0;
    with_h(e, o, r, herr, 0)
}
static mut NET: Own<Network> = Own::new();
#[no_mangle]
pub unsafe extern "C" fn getnetbyname(name: *const c_char) -> *mut Network {
    let (mut r, mut h) = (ptr::null_mut(), 0);
    (*ptr::addr_of_mut!(NET)).fill(|o, b, n| {
        let e = getnetbyname_r(name, o, b, n, &mut r, &mut h);
        if e == 0 && r.is_null() { ENOENT } else { e }
    })
}
#[no_mangle]
pub unsafe extern "C" fn getnetbyaddr(net: u32, family: c_int) -> *mut Network {
    let (mut r, mut h) = (ptr::null_mut(), 0);
    (*ptr::addr_of_mut!(NET)).fill(|o, b, n| {
        let e = getnetbyaddr_r(net, family, o, b, n, &mut r, &mut h);
        if e == 0 && r.is_null() { ENOENT } else { e }
    })
}

// --- hosts, one after another -----------------------------------------------------------------------------------

#[repr(C)]
pub struct Host {
    name: Str,
    aliases: List,
    family: c_int,
    length: c_int,
    addrs: List,
}
impl Row for Host {
    const FILE: &'static [u8] = b"/etc/hosts\0";
    unsafe fn parse(l: &[u8], p: &mut Pack) -> Option<Self> {
        let w = words(l);
        let (addr, name) = (core::str::from_utf8(w.first()?).ok()?, w.get(1)?);
        // Only IPv4, as in glibc; its loopback also stands for ::1.
        let a = match addr.parse::<core::net::IpAddr>().ok()? {
            core::net::IpAddr::V4(a) => a.octets(),
            core::net::IpAddr::V6(a) if a == core::net::Ipv6Addr::LOCALHOST => [127, 0, 0, 1],
            core::net::IpAddr::V6(a) => a.to_ipv4_mapped()?.octets(),
        };
        let bytes = p.take(4, 4);
        let addrs = p.take(16, 8).cast::<Str>();
        if !p.full {
            ptr::copy_nonoverlapping(a.as_ptr(), bytes, 4);
            *addrs = bytes;
            *addrs.add(1) = ptr::null_mut();
        }
        Some(Host { name: p.bytes(name), aliases: p.list(&w[2..]), family: 2, length: 4, addrs })
    }
}
walk_h!(Host, host: sethostent endhostent gethostent gethostent_r);

// --- mail aliases --------------------------------------------------------------------------------------------------

#[repr(C)]
pub struct Alias {
    name: Str,
    count: size_t,
    members: List,
    local: c_int,
}
impl Row for Alias {
    const FILE: &'static [u8] = b"/etc/aliases\0";
    unsafe fn parse(l: &[u8], p: &mut Pack) -> Option<Self> {
        let f = fields(l, 2)?;
        let [name, members] = f[..] else { return None };
        let m = commas(members);
        if m.is_empty() {
            return None;
        }
        Some(Alias { name: p.bytes(name.trim_ascii()), count: m.len(), members: p.list(&m), local: 1 })
    }
}
walk!(Alias, alias: setaliasent endaliasent getaliasent getaliasent_r);
lookup!(Alias: getaliasbyname getaliasbyname_r(name: *const c_char), 0, |e| fl::mem::cstr(e.name).eq_ignore_ascii_case(fl::mem::cstr(name)));

// --- hardware addresses ------------------------------------------------------------------------------------------------

fn hardware(s: &[u8]) -> Option<([u8; 6], usize)> {
    let mut a = [0; 6];
    let mut i = 0;
    for (n, x) in a.iter_mut().enumerate() {
        let len = s[i..].iter().take(2).take_while(|c| c.is_ascii_hexdigit()).count();
        if len == 0 {
            return None;
        }
        *x = u8::from_str_radix(core::str::from_utf8(&s[i..i + len]).ok()?, 16).ok()?;
        i += len;
        if n < 5 {
            if s.get(i) != Some(&b':') {
                return None;
            }
            i += 1;
        }
    }
    Some((a, i))
}
#[no_mangle]
pub unsafe extern "C" fn ether_aton_r(s: *const c_char, a: *mut [u8; 6]) -> *mut [u8; 6] {
    let Some((v, _)) = hardware(fl::mem::cstr(s)) else { return ptr::null_mut() };
    *a = v;
    a
}
#[no_mangle]
pub unsafe extern "C" fn ether_aton(s: *const c_char) -> *mut [u8; 6] {
    static mut A: [u8; 6] = [0; 6];
    ether_aton_r(s, ptr::addr_of_mut!(A))
}
#[no_mangle]
pub unsafe extern "C" fn ether_ntoa_r(a: *const [u8; 6], b: Str) -> Str {
    let [p, q, r, s, t, u] = *a;
    let v = alloc::format!("{p:x}:{q:x}:{r:x}:{s:x}:{t:x}:{u:x}\0");
    ptr::copy_nonoverlapping(v.as_ptr(), b, v.len());
    b
}
#[no_mangle]
pub unsafe extern "C" fn ether_ntoa(a: *const [u8; 6]) -> Str {
    static mut B: [u8; 18] = [0; 18];
    ether_ntoa_r(a, ptr::addr_of_mut!(B).cast())
}
fn ether_entry(l: &[u8]) -> Option<([u8; 6], &[u8])> {
    let l = l.split(|c| *c == b'#').next()?.trim_ascii();
    let (a, n) = hardware(l)?;
    let name = l[n..].trim_ascii_start().split(|c| c.is_ascii_whitespace()).next()?;
    (!name.is_empty()).then_some((a, name))
}
#[no_mangle]
pub unsafe extern "C" fn ether_line(l: *const c_char, a: *mut [u8; 6], name: Str) -> c_int {
    let Some((v, n)) = ether_entry(fl::mem::cstr(l)) else { return -1 };
    *a = v;
    ptr::copy_nonoverlapping(n.as_ptr(), name, n.len());
    *name.add(n.len()) = 0;
    0
}
#[no_mangle]
pub unsafe extern "C" fn ether_hostton(name: *const c_char, a: *mut [u8; 6]) -> c_int {
    let name = fl::mem::cstr(name);
    let t = read(b"/etc/ethers\0");
    let hit = t.split(|c| *c == b'\n').filter_map(ether_entry).find(|e| e.1.eq_ignore_ascii_case(name));
    hit.map_or(-1, |e| {
        *a = e.0;
        0
    })
}
#[no_mangle]
pub unsafe extern "C" fn ether_ntohost(name: Str, a: *const [u8; 6]) -> c_int {
    let t = read(b"/etc/ethers\0");
    let hit = t.split(|c| *c == b'\n').filter_map(ether_entry).find(|e| e.0 == *a);
    hit.map_or(-1, |e| {
        ptr::copy_nonoverlapping(e.1.as_ptr(), name, e.1.len());
        *name.add(e.1.len()) = 0;
        0
    })
}

// --- netgroups ---------------------------------------------------------------------------------------------------------------

/// (host, user, domain); None matches anything.
type Triple = [Option<Vec<u8>>; 3];
/// The triples of a netgroup, with those of the groups it names.
fn netgroup(name: &[u8], seen: &mut Vec<Vec<u8>>, out: &mut Vec<Triple>) -> bool {
    if seen.iter().any(|s| s == name) {
        return true;
    }
    seen.push(name.to_vec());
    let mut t = read(b"/etc/netgroup\0");
    // A backslash continues a line.
    for i in 1..t.len() {
        if t[i - 1] == b'\\' && t[i] == b'\n' {
            t[i - 1] = b' ';
            t[i] = b' ';
        }
    }
    for l in t.split(|c| *c == b'\n') {
        let l = l.split(|c| *c == b'#').next().unwrap_or(b"").trim_ascii();
        let n = l.iter().position(u8::is_ascii_whitespace).unwrap_or(l.len());
        if &l[..n] != name || name.is_empty() {
            continue;
        }
        let mut rest = l[n..].trim_ascii_start();
        while !rest.is_empty() {
            if rest[0] == b'(' {
                let end = rest.iter().position(|c| *c == b')').unwrap_or(rest.len());
                let mut p = rest[1..end].split(|c| *c == b',').map(|s| (!s.trim_ascii().is_empty()).then(|| s.trim_ascii().to_vec()));
                out.push([p.next().flatten(), p.next().flatten(), p.next().flatten()]);
                rest = &rest[(end + 1).min(rest.len())..];
            } else {
                let end = rest.iter().position(|c| c.is_ascii_whitespace() || *c == b'(').unwrap_or(rest.len());
                netgroup(&rest[..end], seen, out);
                rest = &rest[end..];
            }
            rest = rest.trim_ascii_start();
        }
        return true;
    }
    false
}
static mut NETGROUP: Vec<Triple> = Vec::new();
static mut NETGROUP_AT: usize = 0;
#[no_mangle]
pub unsafe extern "C" fn setnetgrent(name: *const c_char) -> c_int {
    let mut v = Vec::new();
    let found = netgroup(fl::mem::cstr(name), &mut Vec::new(), &mut v);
    *ptr::addr_of_mut!(NETGROUP) = v;
    NETGROUP_AT = 0;
    found.into()
}
#[no_mangle]
pub unsafe extern "C" fn endnetgrent() {
    *ptr::addr_of_mut!(NETGROUP) = Vec::new();
    NETGROUP_AT = 0;
}
#[no_mangle]
pub unsafe extern "C" fn getnetgrent_r(h: *mut Str, u: *mut Str, d: *mut Str, b: Str, n: size_t) -> c_int {
    let Some(t) = (&*ptr::addr_of!(NETGROUP)).get(NETGROUP_AT) else { return 0 };
    let mut p = Pack::new(b, n);
    let [x, y, z] = [&t[0], &t[1], &t[2]].map(|s| s.as_ref().map_or(ptr::null_mut(), |s| p.bytes(s)));
    if p.full {
        fl::errno::set(ERANGE);
        return 0;
    }
    (*h, *u, *d) = (x, y, z);
    NETGROUP_AT += 1;
    1
}
#[no_mangle]
pub unsafe extern "C" fn getnetgrent(h: *mut Str, u: *mut Str, d: *mut Str) -> c_int {
    static mut B: [u8; 1024] = [0; 1024];
    getnetgrent_r(h, u, d, ptr::addr_of_mut!(B).cast(), 1024)
}
#[no_mangle]
pub unsafe extern "C" fn innetgr(g: *const c_char, h: *const c_char, u: *const c_char, d: *const c_char) -> c_int {
    let mut v = Vec::new();
    netgroup(fl::mem::cstr(g), &mut Vec::new(), &mut v);
    let fits = |want: *const c_char, have: &Option<Vec<u8>>, fold: bool| want.is_null() || have.as_ref().is_none_or(|x| if fold { x.eq_ignore_ascii_case(fl::mem::cstr(want)) } else { x == fl::mem::cstr(want) });
    v.iter().any(|t| fits(h, &t[0], true) && fits(u, &t[1], false) && fits(d, &t[2], true)).into()
}

// --- fstab, ttys, shells ----------------------------------------------------------------------------------------------------------

#[repr(C)]
pub struct Mount {
    spec: Str,
    file: Str,
    kind: Str,
    options: Str,
    access: *const c_char,
    freq: c_int,
    pass: c_int,
}
fn spaces(s: &[u8]) -> Vec<u8> {
    // \040 for a space, and so on
    let mut v = Vec::new();
    let mut i = 0;
    while i < s.len() {
        if s[i] == b'\\' && s.len() >= i + 4 && s[i + 1..i + 4].iter().all(|c| (b'0'..=b'7').contains(c)) {
            v.push(s[i + 1..i + 4].iter().fold(0u32, |a, c| a * 8 + u32::from(c - b'0')) as u8);
            i += 4;
        } else {
            v.push(s[i]);
            i += 1;
        }
    }
    v
}
impl Row for Mount {
    const FILE: &'static [u8] = b"/etc/fstab\0";
    unsafe fn parse(l: &[u8], p: &mut Pack) -> Option<Self> {
        let w = words(l);
        if w.len() < 2 {
            return None;
        }
        let word = |i: usize| w.get(i).copied().unwrap_or(b"");
        let opts = commas(word(3));
        let access = [&b"rw\0"[..], b"rq\0", b"ro\0", b"sw\0", b"xx\0"].into_iter().find(|a| opts.contains(&&a[..2])).unwrap_or(b"??\0");
        Some(Mount { spec: p.bytes(&spaces(word(0))), file: p.bytes(&spaces(word(1))), kind: p.bytes(word(2)), options: p.bytes(word(3)), access: access.as_ptr(), freq: num(word(4)).unwrap_or(0), pass: num(word(5)).unwrap_or(0) })
    }
}
static mut MOUNTS: usize = 0;
static mut MOUNT: Own<Mount> = Own::new();
unsafe fn next_mount(want: &dyn Fn(&Mount) -> bool) -> *mut Mount {
    (*ptr::addr_of_mut!(MOUNT)).fill(|o, b, n| {
        let (e, at) = find(&table::<Mount>(), MOUNTS, want, o, b, n);
        MOUNTS = at;
        e
    })
}
#[no_mangle]
pub unsafe extern "C" fn setfsent() -> c_int {
    MOUNTS = 0;
    c_int::from(sc2(21, Mount::FILE.as_ptr() as usize, 4) == 0)
}
#[no_mangle]
pub unsafe extern "C" fn endfsent() {
    MOUNTS = 0;
}
#[no_mangle]
pub unsafe extern "C" fn getfsent() -> *mut Mount {
    next_mount(&|_| true)
}
#[no_mangle]
pub unsafe extern "C" fn getfsspec(s: *const c_char) -> *mut Mount {
    MOUNTS = 0;
    next_mount(&|m| is(m.spec, s))
}
#[no_mangle]
pub unsafe extern "C" fn getfsfile(s: *const c_char) -> *mut Mount {
    MOUNTS = 0;
    next_mount(&|m| is(m.file, s))
}

#[repr(C)]
pub struct Tty {
    name: Str,
    getty: Str,
    kind: Str,
    /// 1: on, 2: root may log in
    status: c_int,
    window: Str,
    comment: Str,
}
impl Row for Tty {
    const FILE: &'static [u8] = b"/etc/ttys\0";
    unsafe fn parse(l: &[u8], p: &mut Pack) -> Option<Self> {
        let hash = l.iter().position(|c| *c == b'#');
        let comment = hash.map(|i| l[i + 1..].trim_ascii().to_vec()).filter(|c| !c.is_empty());
        // Words may be quoted.
        let mut w: Vec<Vec<u8>> = Vec::new();
        let (mut quoted, mut open) = (false, false);
        for c in &l[..hash.unwrap_or(l.len())] {
            match c {
                b'"' => {
                    quoted = !quoted;
                    if !open {
                        w.push(Vec::new());
                        open = true;
                    }
                }
                c if c.is_ascii_whitespace() && !quoted => open = false,
                c => {
                    if !open {
                        w.push(Vec::new());
                        open = true;
                    }
                    w.last_mut()?.push(*c);
                }
            }
        }
        let name = w.first()?;
        let (mut status, mut window) = (0, None);
        for x in w.iter().skip(3) {
            match &x[..] {
                b"on" => status |= 1,
                b"off" => status &= !1,
                b"secure" => status |= 2,
                x if x.starts_with(b"window=") => window = Some(x[7..].to_vec()),
                _ => break,
            }
        }
        let mut maybe = |s: Option<&Vec<u8>>| s.map_or(ptr::null_mut(), |s| p.bytes(s));
        Some(Tty { name: maybe(Some(name)), getty: maybe(w.get(1)), kind: maybe(w.get(2)), status, window: maybe(window.as_ref()), comment: maybe(comment.as_ref()) })
    }
}
static mut TTYS: usize = 0;
static mut TTY: Own<Tty> = Own::new();
#[no_mangle]
pub unsafe extern "C" fn setttyent() -> c_int {
    TTYS = 0;
    c_int::from(sc2(21, Tty::FILE.as_ptr() as usize, 4) == 0)
}
#[no_mangle]
pub unsafe extern "C" fn endttyent() -> c_int {
    TTYS = 0;
    1
}
#[no_mangle]
pub unsafe extern "C" fn getttyent() -> *mut Tty {
    (*ptr::addr_of_mut!(TTY)).fill(|o, b, n| {
        let (e, at) = find(&table::<Tty>(), TTYS, &|_| true, o, b, n);
        TTYS = at;
        e
    })
}
#[no_mangle]
pub unsafe extern "C" fn getttynam(name: *const c_char) -> *mut Tty {
    (*ptr::addr_of_mut!(TTY)).fill(|o, b, n| find(&table::<Tty>(), 0, &|t: &Tty| is(t.name, name), o, b, n).0)
}
/// The line of /etc/ttys this process's terminal is on, from 1; 0 if there is none.
#[no_mangle]
pub unsafe extern "C" fn ttyslot() -> c_int {
    let t = table::<Tty>();
    for fd in 0..3usize {
        let mut path = [0u8; 64];
        let link = alloc::format!("/proc/self/fd/{fd}\0");
        let n = sc3(89, link.as_ptr() as usize, path.as_mut_ptr() as usize, 63);
        let Some(name) = usize::try_from(n).ok().and_then(|n| path[..n].strip_prefix(b"/dev/")) else { continue };
        let mut lines = t.split(|c| *c == b'\n').map(words).filter(|w| !w.is_empty());
        return lines.position(|w| w[0] == name).map_or(0, |i| i as c_int + 1);
    }
    0
}

static mut SHELLS: usize = 0;
#[no_mangle]
pub unsafe extern "C" fn setusershell() {
    SHELLS = 0;
}
#[no_mangle]
pub unsafe extern "C" fn endusershell() {
    SHELLS = 0;
}
#[no_mangle]
pub unsafe extern "C" fn getusershell() -> Str {
    static mut SHELL: Vec<u8> = Vec::new();
    let mut t = read(b"/etc/shells\0");
    if t.is_empty() {
        t = b"/bin/sh\n/bin/csh\n".to_vec();
    }
    // Everything from the first '/' of a line to white space or a comment.
    let shell = t.split(|c| *c == b'\n').filter_map(|l| {
        let l = l.split(|c| *c == b'#').next()?;
        let l = &l[l.iter().position(|c| *c == b'/')?..];
        l.split(|c| c.is_ascii_whitespace()).next()
    });
    let Some(s) = shell.skip(SHELLS).next() else { return ptr::null_mut() };
    SHELLS += 1;
    let own = &mut *ptr::addr_of_mut!(SHELL);
    own.clear();
    own.extend_from_slice(s);
    own.push(0);
    own.as_mut_ptr()
}

// --- who is logged in (utmp and wtmp) ---------------------------------------------------------------------------------------------------

/// One record. Flint's own login writes none, but programs can.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Utmp {
    kind: i16,
    pid: i32,
    line: [u8; 32],
    id: [u8; 4],
    user: [u8; 32],
    host: [u8; 256],
    exit: [i16; 2],
    session: i32,
    time: [i32; 2],
    addr: [u32; 4],
    unused: [u8; 20],
}
const SIZE: usize = 384;
const _: () = assert!(size_of::<Utmp>() == SIZE);
const DEAD: i16 = 8;
static mut UTMP_FILE: Vec<u8> = Vec::new();
static mut UTMP_AT: usize = 0;
static mut UTMP: Utmp = Utmp { kind: 0, pid: 0, line: [0; 32], id: [0; 4], user: [0; 32], host: [0; 256], exit: [0; 2], session: 0, time: [0; 2], addr: [0; 4], unused: [0; 20] };

unsafe fn utmp_file() -> Vec<u8> {
    let f = (*ptr::addr_of!(UTMP_FILE)).clone();
    if f.is_empty() { b"/var/run/utmp\0".to_vec() } else { f }
}
/// The next record `want` accepts, which is then the current one.
unsafe fn next_record(want: &dyn Fn(&Utmp) -> bool, o: *mut Utmp) -> bool {
    let fd = sc3(fl::sys::OPEN, utmp_file().as_ptr() as usize, 0o2000000, 0);
    if fd < 0 {
        fl::errno::set(-fd as c_int);
        return false;
    }
    let mut found = false;
    let mut u = *ptr::addr_of!(UTMP);
    while fl::sys::sc4(17, fd as usize, ptr::addr_of_mut!(u) as usize, SIZE, UTMP_AT * SIZE) == SIZE as isize {
        UTMP_AT += 1;
        if want(&u) {
            *o = u;
            found = true;
            break;
        }
    }
    fl::sys::sc1(fl::sys::CLOSE, fd as usize);
    found
}
/// The same for a search, which says so when it finds nothing.
unsafe fn search(want: &dyn Fn(&Utmp) -> bool, o: *mut Utmp) -> bool {
    let e = fl::errno::get();
    fl::errno::set(0);
    let found = next_record(want, o);
    if !found && fl::errno::get() == 0 {
        fl::errno::set(3); // ESRCH
    } else if found {
        fl::errno::set(e);
    }
    found
}
/// Do two records stand for the same thing, by getutid's rules?
fn same_id(a: &Utmp, b: &Utmp) -> bool {
    match a.kind {
        1..=4 => a.kind == b.kind,
        5..=8 => (5..=8).contains(&b.kind) && if a.id[0] != 0 && b.id[0] != 0 { a.id == b.id } else { a.line == b.line },
        _ => false,
    }
}
fn same_line(a: &Utmp, b: &Utmp) -> bool {
    matches!(b.kind, 6 | 7) && a.line == b.line
}
unsafe fn own_or_null(ok: bool) -> *mut Utmp {
    if ok { ptr::addr_of_mut!(UTMP) } else { ptr::null_mut() }
}
unsafe fn result(ok: bool, o: *mut Utmp, r: *mut *mut Utmp) -> c_int {
    *r = if ok { o } else { ptr::null_mut() };
    if ok { 0 } else { -1 }
}
#[no_mangle]
pub unsafe extern "C" fn utmpname(f: *const c_char) -> c_int {
    let v = &mut *ptr::addr_of_mut!(UTMP_FILE);
    v.clear();
    v.extend_from_slice(fl::mem::cstr(f));
    v.push(0);
    UTMP_AT = 0;
    0
}
#[no_mangle]
pub unsafe extern "C" fn setutent() {
    UTMP_AT = 0;
}
#[no_mangle]
pub unsafe extern "C" fn endutent() {
    UTMP_AT = 0;
}
#[no_mangle]
pub unsafe extern "C" fn getutent() -> *mut Utmp {
    own_or_null(next_record(&|_| true, ptr::addr_of_mut!(UTMP)))
}
#[no_mangle]
pub unsafe extern "C" fn getutent_r(o: *mut Utmp, r: *mut *mut Utmp) -> c_int {
    result(next_record(&|_| true, o), o, r)
}
#[no_mangle]
pub unsafe extern "C" fn getutid(id: *const Utmp) -> *mut Utmp {
    let id = *id;
    own_or_null(search(&|u| same_id(&id, u), ptr::addr_of_mut!(UTMP)))
}
#[no_mangle]
pub unsafe extern "C" fn getutid_r(id: *const Utmp, o: *mut Utmp, r: *mut *mut Utmp) -> c_int {
    let id = *id;
    if !(1..=8).contains(&id.kind) {
        fl::errno::set(EINVAL);
        return result(false, o, r);
    }
    result(search(&|u| same_id(&id, u), o), o, r)
}
#[no_mangle]
pub unsafe extern "C" fn getutline(l: *const Utmp) -> *mut Utmp {
    let l = *l;
    own_or_null(search(&|u| same_line(&l, u), ptr::addr_of_mut!(UTMP)))
}
#[no_mangle]
pub unsafe extern "C" fn getutline_r(l: *const Utmp, o: *mut Utmp, r: *mut *mut Utmp) -> c_int {
    let l = *l;
    result(search(&|u| same_line(&l, u), o), o, r)
}
unsafe fn write_at(fd: usize, u: *const Utmp, at: usize) -> bool {
    fl::sys::ret(fl::sys::sc4(18, fd, u as usize, SIZE, at)) == SIZE as isize
}
#[no_mangle]
pub unsafe extern "C" fn pututline(new: *const Utmp) -> *mut Utmp {
    let new = *new;
    let fd = fl::sys::ret_i(sc3(fl::sys::OPEN, utmp_file().as_ptr() as usize, 0o2000002, 0));
    if fd < 0 {
        return ptr::null_mut();
    }
    let fd = fd as usize;
    sc2(73, fd, 2); // one writer at a time
    let e = fl::errno::get();
    // Over the record it replaces, or at the end.
    let cur = *ptr::addr_of!(UTMP);
    let mut found = *ptr::addr_of!(UTMP);
    if !(UTMP_AT > 0 && same_id(&new, &cur)) {
        UTMP_AT = 0;
        if !next_record(&|u| same_id(&new, u), &mut found) {
            UTMP_AT = 0;
            while fl::sys::sc4(17, fd, ptr::addr_of_mut!(found) as usize, SIZE, UTMP_AT * SIZE) == SIZE as isize {
                UTMP_AT += 1;
            }
            UTMP_AT += 1;
        }
    }
    fl::errno::set(e);
    let ok = write_at(fd, &new, (UTMP_AT - 1) * SIZE);
    fl::sys::sc1(fl::sys::CLOSE, fd);
    if ok {
        UTMP = new;
    }
    own_or_null(ok)
}
/// Add a record to a log such as /var/log/wtmp, if there is one.
#[no_mangle]
pub unsafe extern "C" fn updwtmp(f: *const c_char, u: *const Utmp) {
    let fd = sc3(fl::sys::OPEN, f as usize, 0o2002001, 0);
    if fd >= 0 {
        sc3(fl::sys::WRITE, fd as usize, u as usize, SIZE);
        fl::sys::sc1(fl::sys::CLOSE, fd as usize);
    }
}
fn cut<const N: usize>(s: &[u8]) -> [u8; N] {
    let mut a = [0; N];
    let n = s.len().min(N);
    a[..n].copy_from_slice(&s[..n]);
    a
}
unsafe fn now() -> [i32; 2] {
    let mut t = [0i64; 2];
    sc2(228, 0, t.as_mut_ptr() as usize);
    [t[0] as i32, (t[1] / 1000) as i32]
}
const WTMP: &[u8] = b"/var/log/wtmp\0";
#[no_mangle]
pub unsafe extern "C" fn login(u: *const Utmp) {
    let mut c = *u;
    c.kind = 7;
    c.pid = fl::sys::sc0(39) as i32;
    let mut tty = [0u8; 64];
    let known = (0..3usize).any(|fd| {
        let link = alloc::format!("/proc/self/fd/{fd}\0");
        let n = sc3(89, link.as_ptr() as usize, tty.as_mut_ptr() as usize, 63);
        n > 5 && tty.starts_with(b"/dev/")
    });
    if known {
        utmpname(b"/var/run/utmp\0".as_ptr());
        let len = tty.iter().position(|c| *c == 0).unwrap_or(64);
        c.line = cut(&tty[5..len]);
        setutent();
        pututline(&c);
        endutent();
    } else {
        c.line = cut(b"???");
    }
    updwtmp(WTMP.as_ptr(), &c);
}
#[no_mangle]
pub unsafe extern "C" fn logout(line: *const c_char) -> c_int {
    let mut want = *ptr::addr_of!(UTMP);
    want.line = cut(fl::mem::cstr(line));
    utmpname(b"/var/run/utmp\0".as_ptr());
    let mut u = want;
    let mut ok = next_record(&|r| same_line(&want, r), &mut u);
    if ok {
        UTMP = u;
        u.kind = DEAD;
        u.user = [0; 32];
        u.host = [0; 256];
        u.time = now();
        ok = !pututline(&u).is_null();
    }
    endutent();
    ok.into()
}
#[no_mangle]
pub unsafe extern "C" fn logwtmp(line: *const c_char, name: *const c_char, host: *const c_char) {
    let named = *name != 0;
    let u = Utmp { kind: if named { 7 } else { DEAD }, pid: fl::sys::sc0(39) as i32, line: cut(fl::mem::cstr(line)), id: [0; 4], user: cut(fl::mem::cstr(name)), host: cut(fl::mem::cstr(host)), exit: [0; 2], session: 0, time: now(), addr: [0; 4], unused: [0; 20] };
    updwtmp(WTMP.as_ptr(), &u);
}
/// utmpx and utmp are one structure here.
#[no_mangle]
pub unsafe extern "C" fn getutmp(x: *const Utmp, u: *mut Utmp) {
    *u = *x;
}
