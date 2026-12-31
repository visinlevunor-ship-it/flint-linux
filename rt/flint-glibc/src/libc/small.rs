//! Many small things: thread and spawn attributes, checked variants, IPv6 option headers, source
//! filters, digits of numbers, and functions Linux has long refused.

use super::printf;
use super::start::__chk_fail;
use super::stdio::{self, FILE};
use crate::fl;
use crate::fl::sys::{ret, ret_i, sc1, sc2, sc3, sc4, sc5};
use crate::fl::thread::{Attr, Extra};
use alloc::vec::Vec;
use core::ffi::c_void;
use core::ptr;

type c_char = u8;
type c_int = i32;
type size_t = usize;
type P = *mut c_void;

const EINVAL: c_int = 22;
const ENOSYS: c_int = 38;

fn fail(e: c_int) -> c_int {
    fl::errno::set(e);
    -1
}
/// Functions in one line each.
macro_rules! c {
    ($($name:ident($($a:ident: $t:ty),*) $(-> $r:ty)? = $f:expr;)*) => { $(
        #[no_mangle]
        pub unsafe extern "C" fn $name($($a: $t),*) $(-> $r)? {
            $f
        }
    )* };
}
/// Store into the caller's variable and report success.
unsafe fn give<T>(p: *mut T, v: T) -> c_int {
    *p = v;
    0
}

// --- thread attributes ----------------------------------------------------------------------------

unsafe fn extra(a: *mut Attr) -> *mut Extra {
    if (*a).extra.is_null() {
        let e = fl::malloc::imalloc(size_of::<Extra>()).cast::<Extra>();
        if !e.is_null() {
            e.write(Extra::default());
        }
        (*a).extra = e;
    }
    (*a).extra
}
c! {
    pthread_attr_setinheritsched(a: *mut Attr, i: c_int) -> c_int = if (0..=1).contains(&i) { give(&mut (*a).explicit, i) } else { EINVAL };
    pthread_attr_getinheritsched(a: *const Attr, i: *mut c_int) -> c_int = give(i, (*a).explicit);
    pthread_attr_setschedpolicy(a: *mut Attr, p: c_int) -> c_int = if (0..=2).contains(&p) { give(&mut (*a).policy, p) } else { EINVAL };
    pthread_attr_getschedpolicy(a: *const Attr, p: *mut c_int) -> c_int = give(p, (*a).policy);
    pthread_attr_getschedparam(a: *const Attr, p: *mut c_int) -> c_int = give(p, (*a).priority);
    pthread_attr_getstackaddr(a: *const Attr, p: *mut usize) -> c_int = give(p, if (*a).stack_addr == 0 { 0 } else { (*a).stack_addr + (*a).stack_size });
    pthread_attr_setstackaddr(a: *mut Attr, top: usize) -> c_int = give(&mut (*a).stack_addr, top - (*a).stack_size);
}
#[no_mangle]
pub unsafe extern "C" fn pthread_attr_setschedparam(a: *mut Attr, p: *const c_int) -> c_int {
    let (low, high) = (sc1(147, (*a).policy as usize) as c_int, sc1(146, (*a).policy as usize) as c_int);
    if low < 0 || !(low..=high).contains(&*p) {
        return EINVAL;
    }
    give(&mut (*a).priority, *p)
}
#[no_mangle]
pub unsafe extern "C" fn pthread_attr_setstack(a: *mut Attr, low: usize, size: usize) -> c_int {
    if size < 16384 {
        return EINVAL;
    }
    (*a).stack_addr = low;
    give(&mut (*a).stack_size, size)
}
#[no_mangle]
pub unsafe extern "C" fn pthread_attr_setaffinity_np(a: *mut Attr, n: usize, s: *const u8) -> c_int {
    if s.is_null() || n == 0 {
        if !(*a).extra.is_null() {
            (*(*a).extra).cpus = None;
        }
        return 0;
    }
    let bytes = core::slice::from_raw_parts(s, n);
    if bytes.iter().skip(128).any(|b| *b != 0) {
        return EINVAL;
    }
    let mut c = [0u64; 16];
    ptr::copy_nonoverlapping(s, c.as_mut_ptr().cast(), n.min(128));
    let e = extra(a);
    if e.is_null() {
        return 12;
    }
    give(&mut (*e).cpus, Some(c))
}
#[no_mangle]
pub unsafe extern "C" fn pthread_attr_getaffinity_np(a: *const Attr, n: usize, s: *mut u8) -> c_int {
    let cpus = (*a).extra.as_ref().and_then(|e| e.cpus);
    ptr::write_bytes(s, if cpus.is_some() { 0 } else { 0xff }, n);
    if let Some(c) = cpus {
        let b = core::slice::from_raw_parts(c.as_ptr().cast::<u8>(), 128);
        if b.iter().skip(n).any(|b| *b != 0) {
            return EINVAL;
        }
        ptr::copy_nonoverlapping(b.as_ptr(), s, n.min(128));
    }
    0
}
#[no_mangle]
pub unsafe extern "C" fn pthread_attr_setsigmask_np(a: *mut Attr, m: *const u64) -> c_int {
    if m.is_null() {
        if !(*a).extra.is_null() {
            (*(*a).extra).mask = None;
        }
        return 0;
    }
    let e = extra(a);
    if e.is_null() { 12 } else { give(&mut (*e).mask, Some(*m)) }
}
#[no_mangle]
pub unsafe extern "C" fn pthread_attr_getsigmask_np(a: *const Attr, m: *mut [u64; 16]) -> c_int {
    let v = (*a).extra.as_ref().and_then(|e| e.mask);
    *m = [0; 16];
    (*m)[0] = v.unwrap_or(0);
    // PTHREAD_ATTR_NO_SIGMASK_NP
    if v.is_some() { 0 } else { -1 }
}
static mut DEFAULTS: Option<Attr> = None;
#[no_mangle]
pub unsafe extern "C" fn pthread_getattr_default_np(a: *mut Attr) -> c_int {
    fl::thread::pthread_attr_init(a);
    if let Some(d) = &*ptr::addr_of!(DEFAULTS) {
        (*a).guard_size = d.guard_size;
        (*a).policy = d.policy;
        (*a).priority = d.priority;
    }
    0
}
#[no_mangle]
pub unsafe extern "C" fn pthread_setattr_default_np(a: *const Attr) -> c_int {
    if (*a).stack_addr != 0 || (*a).stack_size != 0 && (*a).stack_size < 16384 {
        return EINVAL;
    }
    if (*a).stack_size != 0 {
        fl::thread::DEFAULT_SIZE.store((*a).stack_size, core::sync::atomic::Ordering::Relaxed);
    }
    let mut d = core::mem::zeroed::<Attr>();
    (d.guard_size, d.policy, d.priority) = ((*a).guard_size, (*a).policy, (*a).priority);
    give(ptr::addr_of_mut!(DEFAULTS), Some(d))
}
#[no_mangle]
pub unsafe extern "C" fn pthread_clockjoin_np(t: usize, r: *mut P, clock: c_int, end: *const [i64; 2]) -> c_int {
    if !(0..=1).contains(&clock) {
        return EINVAL;
    }
    let e = fl::thread::wait_dead_until(t as *mut _, clock, end);
    if e != 0 { e } else { fl::thread::pthread_join(t as _, r) }
}
c! {
    pthread_timedjoin_np(t: usize, r: *mut P, end: *const [i64; 2]) -> c_int = pthread_clockjoin_np(t, r, 0, end);
    pthread_barrierattr_getpshared(a: *const c_int, p: *mut c_int) -> c_int = give(p, *a);
    pthread_barrierattr_setpshared(a: *mut c_int, p: c_int) -> c_int = if (0..=1).contains(&p) { give(a, p) } else { EINVAL };
    pthread_rwlockattr_getkind_np(a: *const c_int, k: *mut c_int) -> c_int = give(k, *a);
    pthread_rwlockattr_getpshared(a: *const c_int, p: *mut c_int) -> c_int = give(p, *a.add(1));
    pthread_mutexattr_getrobust(a: *const c_int, r: *mut c_int) -> c_int = give(r, c_int::from(*a & 16 != 0));
}
#[no_mangle]
pub unsafe extern "C" fn pthread_sigqueue(t: usize, sig: c_int, value: usize) -> c_int {
    let tid = (*(t as *const fl::tls::Thread)).tid.load(core::sync::atomic::Ordering::Relaxed);
    let mut info = [0u8; 128];
    let pid = fl::sys::sc0(39) as i32;
    info[..4].copy_from_slice(&sig.to_ne_bytes());
    info[8..12].copy_from_slice(&(-1i32).to_ne_bytes());
    info[16..20].copy_from_slice(&pid.to_ne_bytes());
    info[20..24].copy_from_slice(&(fl::sys::sc0(102) as u32).to_ne_bytes());
    info[24..32].copy_from_slice(&value.to_ne_bytes());
    -sc4(297, pid as usize, tid as usize, sig as usize, info.as_ptr() as usize) as c_int
}
/// The clock of another process's CPU time.
#[no_mangle]
pub unsafe extern "C" fn clock_getcpuclockid(pid: c_int, c: *mut c_int) -> c_int {
    let id = !pid << 3 | 2;
    match sc2(229, id as usize, 0) {
        0 => give(c, id),
        e if e == -(EINVAL as isize) => 3,
        e => -e as c_int,
    }
}

// --- spawn attributes --------------------------------------------------------------------------------

/// As in flint-libc: flags, group, two signal sets, priority, policy.
#[repr(C)]
pub struct SpawnAttr {
    flags: i16,
    group: c_int,
    default: [u64; 16],
    mask: [u64; 16],
    priority: c_int,
    policy: c_int,
    cgroup: c_int,
}
c! {
    posix_spawnattr_getflags(a: *const SpawnAttr, f: *mut i16) -> c_int = give(f, (*a).flags);
    posix_spawnattr_getpgroup(a: *const SpawnAttr, g: *mut c_int) -> c_int = give(g, (*a).group);
    posix_spawnattr_getsigdefault(a: *const SpawnAttr, s: *mut [u64; 16]) -> c_int = give(s, (*a).default);
    posix_spawnattr_getsigmask(a: *const SpawnAttr, s: *mut [u64; 16]) -> c_int = give(s, (*a).mask);
    posix_spawnattr_getschedparam(a: *const SpawnAttr, p: *mut c_int) -> c_int = give(p, (*a).priority);
    posix_spawnattr_setschedparam(a: *mut SpawnAttr, p: *const c_int) -> c_int = give(&mut (*a).priority, *p);
    posix_spawnattr_getschedpolicy(a: *const SpawnAttr, p: *mut c_int) -> c_int = give(p, (*a).policy);
    posix_spawnattr_setschedpolicy(a: *mut SpawnAttr, p: c_int) -> c_int = if (0..=2).contains(&p) { give(&mut (*a).policy, p) } else { EINVAL };
    posix_spawnattr_getcgroup_np(a: *const SpawnAttr, c: *mut c_int) -> c_int = give(c, (*a).cgroup);
    posix_spawnattr_setcgroup_np(a: *mut SpawnAttr, c: c_int) -> c_int = give(&mut (*a).cgroup, c);
}

// --- with the size of the destination checked --------------------------------------------------------------

unsafe fn check(need: usize, have: usize) {
    if need > have {
        __chk_fail()
    }
}
extern "C" {
    fn confstr(n: c_int, b: *mut c_char, len: size_t) -> size_t;
    fn gethostname(b: *mut c_char, n: size_t) -> c_int;
    fn ttyname_r(fd: c_int, b: *mut c_char, n: size_t) -> c_int;
    fn getcwd(b: *mut c_char, n: size_t) -> *mut c_char;
    fn wait4(p: c_int, s: *mut c_int, o: c_int, r: P) -> c_int;
    fn readdir(d: P) -> *mut u8;
    fn strerror(e: c_int) -> *mut c_char;
    fn fork() -> c_int;
    fn tcgetattr(fd: c_int, t: P) -> c_int;
    fn tcsetattr(fd: c_int, w: c_int, t: *const c_void) -> c_int;
}
c! {
    __confstr_chk(n: c_int, b: *mut c_char, len: size_t, have: size_t) -> size_t = { check(len, have); confstr(n, b, len) };
    __gethostname_chk(b: *mut c_char, n: size_t, have: size_t) -> c_int = { check(n, have); gethostname(b, n) };
    __getdomainname_chk(b: *mut c_char, n: size_t, have: size_t) -> c_int = { check(n, have); super::more::getdomainname(b, n) };
    __getlogin_r_chk(b: *mut c_char, n: size_t, have: size_t) -> c_int = { check(n, have); super::more::getlogin_r(b, n) };
    __ptsname_r_chk(fd: c_int, b: *mut c_char, n: size_t, have: size_t) -> c_int = { check(n, have); super::more::ptsname_r(fd, b, n) };
    __ttyname_r_chk(fd: c_int, b: *mut c_char, n: size_t, have: size_t) -> c_int = { check(n, have); ttyname_r(fd, b, n) };
    __mq_open_2(name: *const c_char, flags: c_int) -> c_int = { if flags & 0o100 != 0 { __chk_fail() }; super::more::mq_open(name, flags) };
    __memcmpeq(a: *const u8, b: *const u8, n: size_t) -> c_int = c_int::from(core::slice::from_raw_parts(a, n) != core::slice::from_raw_parts(b, n));
}
#[no_mangle]
pub unsafe extern "C" fn getwd(b: *mut c_char) -> *mut c_char {
    let mut path = [0u8; 4096];
    if b.is_null() {
        fl::errno::set(EINVAL);
        return b;
    }
    if getcwd(path.as_mut_ptr(), 4096).is_null() {
        let e = fl::mem::cstr(strerror(fl::errno::get()));
        ptr::copy_nonoverlapping(e.as_ptr(), b, e.len());
        *b.add(e.len()) = 0;
        return ptr::null_mut();
    }
    ptr::copy_nonoverlapping(path.as_ptr(), b, fl::mem::cstrlen(path.as_ptr()) + 1);
    b
}
#[no_mangle]
pub unsafe extern "C" fn __getwd_chk(b: *mut c_char, have: size_t) -> *mut c_char {
    let mut path = [0u8; 4096];
    if !getcwd(path.as_mut_ptr(), 4096).is_null() {
        check(fl::mem::cstrlen(path.as_ptr()) + 1, have);
    }
    getwd(b)
}
/// A line of standard input without its end, `have` bytes at most (or the program ends).
#[no_mangle]
pub unsafe extern "C" fn __gets_chk(b: *mut c_char, have: size_t) -> *mut c_char {
    let f = stdio::stdin_file();
    let _l = stdio::locked(f);
    let mut n = 0;
    loop {
        match stdio::getc_unl(f) {
            -1 if n == 0 || (*f).flags & stdio::F_ERR != 0 => return ptr::null_mut(),
            -1 | 10 => break,
            c => {
                check(n + 2, have);
                *b.add(n) = c as u8;
                n += 1;
            }
        }
    }
    *b.add(n) = 0;
    b
}
c! {
    gets(b: *mut c_char) -> *mut c_char = __gets_chk(b, usize::MAX);
    putw(w: c_int, f: *mut FILE) -> c_int = if stdio::fwrite(ptr::addr_of!(w).cast(), 4, 1, f) == 1 { 0 } else { -1 };
}
#[no_mangle]
pub unsafe extern "C" fn getw(f: *mut FILE) -> c_int {
    let mut w: c_int = 0;
    if stdio::fread(ptr::addr_of_mut!(w).cast(), 4, 1, f) == 1 { w } else { -1 }
}

// --- processes, files, machines ---------------------------------------------------------------------------------

/// Read a whole small file.
unsafe fn read(path: &[u8]) -> Vec<u8> {
    let mut v = alloc::vec![0; 8192];
    let n = fl::resolve::read_file(path, &mut v);
    v.truncate(n);
    v
}
c! {
    _Fork() -> c_int = fork();
    __bsd_getpgrp(p: c_int) -> c_int = ret_i(sc1(121, p as usize));
    wait3(s: *mut c_int, o: c_int, r: P) -> c_int = wait4(-1, s, o, r);
    __xmknodat(_v: c_int, d: c_int, p: *const c_char, m: u32, dev: *const u64) -> c_int = ret_i(sc4(259, d as usize, p as usize, m as usize, *dev as usize));
    __xmknod(v: c_int, p: *const c_char, m: u32, dev: *const u64) -> c_int = __xmknodat(v, -100, p, m, dev);
    chflags(_p: *const c_char, _f: u64) -> c_int = fail(ENOSYS);
    fchflags(_f: c_int, _g: u64) -> c_int = fail(ENOSYS);
    revoke(_p: *const c_char) -> c_int = fail(ENOSYS);
    setlogin(_n: *const c_char) -> c_int = fail(ENOSYS);
    stty(_f: c_int, _p: *const c_void) -> c_int = fail(ENOSYS);
    gtty(_f: c_int, _p: P) -> c_int = fail(ENOSYS);
    sigreturn(_c: P) -> c_int = fail(ENOSYS);
    __isctype(c: c_int, m: c_int) -> c_int = isctype(c, m);
    isctype(c: c_int, m: c_int) -> c_int = c_int::from(*super::string::ctype_tables().0.offset(c as isize)) & m & 0xffff;
}
/// The older sigaltstack: where the stack's top is, and whether it is in use.
#[no_mangle]
pub unsafe extern "C" fn sigstack(new: *const [usize; 2], old: *mut [usize; 2]) -> c_int {
    let (mut n, mut o) = ([0usize; 3], [0usize; 3]);
    if !new.is_null() {
        // It never had a size: down to address 0.
        n = [0, (*new)[1] as u32 as usize, (*new)[0]];
    }
    let r = ret_i(sc2(131, if new.is_null() { 0 } else { n.as_ptr() as usize }, o.as_mut_ptr() as usize));
    if r == 0 && !old.is_null() {
        *old = [o[0] + o[2], o[1] & 1];
    }
    r
}
#[no_mangle]
pub unsafe extern "C" fn vlimit(what: c_int, value: c_int) -> c_int {
    // LIM_CPU ... LIM_MAXRSS are the RLIMIT_ numbers plus one.
    if !(1..=6).contains(&what) {
        return fail(EINVAL);
    }
    let mut l = [0u64; 2];
    if ret_i(sc2(97, what as usize - 1, l.as_mut_ptr() as usize)) < 0 {
        return -1;
    }
    l[0] = value as u64;
    ret_i(sc2(160, what as usize - 1, l.as_ptr() as usize))
}
/// /etc/hostid, or else made from the machine's IPv4 address.
#[no_mangle]
pub unsafe extern "C" fn gethostid() -> i64 {
    let f = read(b"/etc/hostid\0");
    if f.len() >= 4 {
        return i32::from_ne_bytes([f[0], f[1], f[2], f[3]]).into();
    }
    let mut name = [0u8; 65];
    if gethostname(name.as_mut_ptr(), 64) < 0 || name[0] == 0 {
        return 0;
    }
    let h = super::netdb::gethostbyname(name.as_ptr());
    if h.is_null() {
        return 0;
    }
    let a = super::netdb::first_v4(h);
    i64::from((a << 16 | a >> 16) as i32)
}
#[no_mangle]
pub unsafe extern "C" fn sethostid(id: i64) -> c_int {
    if sc1_uid() != 0 {
        return fail(1);
    }
    let v = id as i32;
    if i64::from(v) != id {
        return fail(75);
    }
    let fd = ret_i(sc3(fl::sys::OPEN, b"/etc/hostid\0".as_ptr() as usize, 0o2001101, 0o644));
    if fd < 0 {
        return -1;
    }
    let n = ret(sc3(fl::sys::WRITE, fd as usize, ptr::addr_of!(v) as usize, 4));
    sc1(fl::sys::CLOSE, fd as usize);
    if n == 4 { 0 } else { -1 }
}
unsafe fn sc1_uid() -> isize {
    fl::sys::sc0(107)
}
/// A password from the terminal, without showing it.
#[no_mangle]
pub unsafe extern "C" fn getpass(prompt: *const c_char) -> *mut c_char {
    static mut LINE: Vec<u8> = Vec::new();
    let tty = sc3(fl::sys::OPEN, b"/dev/tty\0".as_ptr() as usize, 0o2000402, 0);
    let (from, to) = if tty >= 0 { (tty as usize, tty as usize) } else { (0, 2) };
    let mut old = [0u32; 15];
    let quiet = tcgetattr(from as c_int, old.as_mut_ptr().cast()) == 0;
    if quiet {
        let mut t = old;
        t[3] &= !0o11; // ECHO ISIG
        tcsetattr(from as c_int, 2, t.as_ptr().cast());
    }
    let p = fl::mem::cstr(prompt);
    sc3(fl::sys::WRITE, to, p.as_ptr() as usize, p.len());
    let line = &mut *ptr::addr_of_mut!(LINE);
    line.clear();
    let mut c = 0u8;
    let mut any = false;
    while sc3(fl::sys::READ, from, ptr::addr_of_mut!(c) as usize, 1) == 1 {
        any = true;
        if c == b'\n' {
            break;
        }
        line.push(c);
    }
    line.push(0);
    if quiet {
        sc3(fl::sys::WRITE, to, b"\n".as_ptr() as usize, 1);
        tcsetattr(from as c_int, 2, old.as_ptr().cast());
    }
    if tty >= 0 {
        sc1(fl::sys::CLOSE, tty as usize);
    }
    if any { line.as_mut_ptr() } else { ptr::null_mut() }
}
#[no_mangle]
pub unsafe extern "C" fn readdir_r(d: P, e: *mut u8, r: *mut *mut u8) -> c_int {
    let old = fl::errno::get();
    fl::errno::set(0);
    let p = readdir(d);
    let err = fl::errno::get();
    fl::errno::set(old);
    *r = ptr::null_mut();
    if !p.is_null() {
        let len = usize::from(*p.add(16).cast::<u16>()).min(280);
        ptr::copy_nonoverlapping(p, e, len);
        *r = e;
    }
    err
}
#[no_mangle]
pub unsafe extern "C" fn __assert_perror_fail(e: c_int, file: *const c_char, line: u32, func: *const c_char) -> ! {
    // The message where the expression would be.
    let mut m = b"Unexpected error: ".to_vec();
    m.extend_from_slice(fl::mem::cstr(strerror(e)));
    m.push(b'.');
    super::start::fail_plain(&m, file, line, func)
}

// --- real-time signals, protection keys, pidfds, the clock's state ----------------------------------------------------

static TAKEN: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
/// Set a real-time signal aside: from the low (urgent) or the high end.
#[no_mangle]
pub unsafe extern "C" fn __libc_allocate_rtsig(high: c_int) -> c_int {
    use core::sync::atomic::Ordering::SeqCst;
    // How many went from the low end, and from the high end, in 16 bits each.
    loop {
        let t = TAKEN.load(SeqCst);
        let (l, h) = (t & 0xffff, t >> 16);
        if 34 + l > 64 - h {
            return -1;
        }
        let new = if high != 0 { t + 1 } else { t + 0x10000 };
        if TAKEN.compare_exchange(t, new, SeqCst, SeqCst).is_ok() {
            return if high != 0 { 34 + l as c_int } else { 64 - h as c_int };
        }
    }
}
unsafe fn has_keys() -> bool {
    // CPUID 7: OSPKE
    core::arch::x86_64::__cpuid_count(7, 0).ecx & 16 != 0
}
#[no_mangle]
pub unsafe extern "C" fn pkey_get(k: c_int) -> c_int {
    if !(0..=15).contains(&k) {
        return fail(EINVAL);
    }
    if !has_keys() {
        return fail(ENOSYS);
    }
    let v: u32;
    core::arch::asm!("rdpkru", in("ecx") 0, out("eax") v, out("edx") _, options(nomem, nostack));
    (v >> (2 * k) & 3) as c_int
}
#[no_mangle]
pub unsafe extern "C" fn pkey_set(k: c_int, rights: u32) -> c_int {
    if !(0..=15).contains(&k) || rights > 3 {
        return fail(EINVAL);
    }
    if !has_keys() {
        return fail(ENOSYS);
    }
    let v: u32;
    core::arch::asm!("rdpkru", in("ecx") 0, out("eax") v, out("edx") _, options(nomem, nostack));
    let v = v & !(3 << (2 * k)) | rights << (2 * k);
    core::arch::asm!("wrpkru", in("eax") v, in("ecx") 0, in("edx") 0, options(nostack));
    0
}
/// The process a pidfd stands for, from /proc/self/fdinfo.
#[no_mangle]
pub unsafe extern "C" fn pidfd_getpid(fd: c_int) -> c_int {
    let t = read(alloc::format!("/proc/self/fdinfo/{fd}\0").as_bytes());
    if t.is_empty() {
        return fail(9);
    }
    let pid = t.split(|c| *c == b'\n').find_map(|l| core::str::from_utf8(l.strip_prefix(b"Pid:")?).ok()?.trim().parse::<c_int>().ok());
    match pid {
        None => fail(EINVAL),
        Some(-1) => fail(3),
        Some(0) => fail(66), // EREMOTE: in another pid namespace
        Some(p) => p,
    }
}
#[no_mangle]
pub unsafe extern "C" fn ntp_gettimex(o: *mut [i64; 9]) -> c_int {
    // struct timex: maxerror at 24, esterror 32, status 40, time 72, tai 160
    let mut t = [0i64; 26];
    let r = ret_i(sc1(159, t.as_mut_ptr() as usize));
    *o = [t[9], t[10], t[3], t[4], t[20] & 0xffff_ffff, 0, 0, 0, 0];
    r
}
#[no_mangle]
pub unsafe extern "C" fn ntp_gettime(o: *mut [i64; 4]) -> c_int {
    let mut x = [0; 9];
    let r = ntp_gettimex(&mut x);
    (*o).copy_from_slice(&x[..4]);
    r
}

// --- digits: ecvt and its relatives ----------------------------------------------------------------------------------

use super::flt;
use super::mathx::{Real, X87};
use super::num::{self, Class, Ctx, Fmt, Num};

/// The power of ten that brings a number to between 1 and 10, and the number then. glibc does this
/// with the format's own arithmetic, whose rounding shows in the last digits, so this does too.
fn scaled(x: Num, f: &'static Fmt) -> (Num, c_int) {
    if x.class != Class::Finite {
        return (x, 0);
    }
    let c = &mut Ctx { f, mode: 0, flags: 0 };
    let small = if f.p == 53 { 307 } else { 4931 };
    let [one, ten, low] = [0, 1, -small].map(|e| flt::to_num(&flt::Text::Decimal(b"1".to_vec(), e), false, c));
    let less = |c: &mut Ctx, a: Num, b: Num| num::totalorder(c, b, a) == 0;
    let (mut x, mut d, mut e, mut p) = (x, Num { neg: false, ..x }, 0, one);
    if less(c, d, low) {
        x = num::div(c, x, low);
        d = num::div(c, d, low);
        e = -small as c_int;
    }
    if less(c, d, one) {
        loop {
            p = num::mul(c, p, ten);
            e -= 1;
            let t = num::mul(c, d, p);
            if !less(c, t, one) {
                break;
            }
        }
        x = num::mul(c, x, p);
    } else if !less(c, d, ten) {
        loop {
            p = num::mul(c, p, ten);
            e += 1;
            let t = num::mul(c, p, ten);
            if less(c, d, t) {
                break;
            }
        }
        x = num::div(c, x, p);
    }
    (x, e)
}
/// Digits, where the point goes, and the sign; the C library's oldest number formatting.
unsafe fn cvt(x: Num, f: &'static Fmt, digits: c_int, fixed: bool, point: *mut c_int, sign: *mut c_int) -> Vec<u8> {
    let most = if f.p == 53 { 17 } else { 21 };
    let finite = matches!(x.class, Class::Zero | Class::Finite);
    if !fixed {
        let (y, e) = scaled(x, f);
        if digits <= 0 {
            (*point, *sign) = (1 + e, c_int::from(finite && x.neg));
            return Vec::new();
        }
        let d = cvt(y, f, digits.min(most) - 1, true, point, sign);
        *point += e;
        return d;
    }
    if !finite {
        (*point, *sign) = (0, 0);
        let t = if x.class == Class::Nan { &b"nan"[..] } else { b"inf" };
        return if x.neg { [b"-", t].concat() } else { t.to_vec() };
    }
    *sign = x.neg.into();
    // Rounding to the left of the point is rounding a smaller number.
    if digits < 0 {
        let all = flt::fixed(x, 0, 0);
        let keep = all.len() as i64 + i64::from(digits);
        *point = all.len() as c_int;
        if keep <= 0 {
            return all[..1].iter().copied().chain(core::iter::repeat(b'0')).take(all.len()).collect();
        }
        let (mut d, _) = flt::scientific(x, keep as usize - 1, 0);
        d.retain(|c| *c != b'.');
        d.resize(all.len(), b'0');
        return d;
    }
    let mut d = flt::fixed(x, digits.min(most) as usize, 0);
    let dot = d.iter().position(|c| *c == b'.');
    *point = dot.unwrap_or(d.len()) as c_int;
    d.retain(|c| *c != b'.');
    if dot == Some(1) && d[0] == b'0' && x.class != Class::Zero {
        let zeros = d.iter().take_while(|c| **c == b'0').count();
        *point = 1 - zeros as c_int;
        d.drain(..zeros);
    }
    d
}
unsafe fn put(d: &[u8], b: *mut c_char, n: size_t) -> c_int {
    if d.len() >= n {
        return -1;
    }
    ptr::copy_nonoverlapping(d.as_ptr(), b, d.len());
    *b.add(d.len()) = 0;
    0
}
static mut DIGITS: [u8; 400] = [0; 400];
unsafe fn own(d: Vec<u8>) -> *mut c_char {
    let b = ptr::addr_of_mut!(DIGITS).cast::<u8>();
    put(&d[..d.len().min(399)], b, 400);
    b
}
c! {
    ecvt(x: f64, n: c_int, p: *mut c_int, s: *mut c_int) -> *mut c_char = own(cvt(x.split(), f64::F, n, false, p, s));
    fcvt(x: f64, n: c_int, p: *mut c_int, s: *mut c_int) -> *mut c_char = own(cvt(x.split(), f64::F, n, true, p, s));
    ecvt_r(x: f64, n: c_int, p: *mut c_int, s: *mut c_int, b: *mut c_char, len: size_t) -> c_int = put(&cvt(x.split(), f64::F, n, false, p, s), b, len);
    fcvt_r(x: f64, n: c_int, p: *mut c_int, s: *mut c_int, b: *mut c_char, len: size_t) -> c_int = put(&cvt(x.split(), f64::F, n, true, p, s), b, len);
}
unsafe fn general(x: Num, f: &'static super::num::Fmt, n: c_int, b: *mut c_char) -> *mut c_char {
    printf::strfrom(b, 400, alloc::format!("%.{}g\0", n.max(0)).as_ptr(), x, f);
    b
}
#[no_mangle]
pub unsafe extern "C" fn gcvt(x: f64, n: c_int, b: *mut c_char) -> *mut c_char {
    general(x.split(), f64::F, n.min(17), b)
}
/// The long double versions: the number is on the stack, the rest in registers.
macro_rules! on_stack {
    ($name:ident, $reg:literal, |$($a:ident: $t:ty),+| -> $r:ty $f:block) => {
        #[unsafe(naked)]
        #[no_mangle]
        unsafe extern "C" fn $name() {
            unsafe extern "C" fn body($($a: $t),+) -> $r $f
            core::arch::naked_asm!(concat!("lea ", $reg, ", [rsp + 8]"), "jmp {f}", f = sym body);
        }
    };
}
on_stack!(qecvt, "rcx", |n: c_int, p: *mut c_int, s: *mut c_int, x: *const X87| -> *mut c_char { own(cvt((*x).split(), X87::F, n, false, p, s)) });
on_stack!(qfcvt, "rcx", |n: c_int, p: *mut c_int, s: *mut c_int, x: *const X87| -> *mut c_char { own(cvt((*x).split(), X87::F, n, true, p, s)) });
on_stack!(qecvt_r, "r9", |n: c_int, p: *mut c_int, s: *mut c_int, b: *mut c_char, len: size_t, x: *const X87| -> c_int { put(&cvt((*x).split(), X87::F, n, false, p, s), b, len) });
on_stack!(qfcvt_r, "r9", |n: c_int, p: *mut c_int, s: *mut c_int, b: *mut c_char, len: size_t, x: *const X87| -> c_int { put(&cvt((*x).split(), X87::F, n, true, p, s), b, len) });
on_stack!(qgcvt, "rdx", |n: c_int, b: *mut c_char, x: *const X87| -> *mut c_char { general((*x).split(), X87::F, n.min(21), b) });

// --- IPv6 extension headers -----------------------------------------------------------------------------------------------

/// struct cmsghdr: length, level, type, data.
#[repr(C)]
pub struct Cmsg {
    len: usize,
    level: c_int,
    kind: c_int,
}
const HEAD: usize = 16;
#[no_mangle]
pub unsafe extern "C" fn __cmsg_nxthdr(m: *const u8, c: *const Cmsg) -> *mut Cmsg {
    // struct msghdr: control at 32, its length at 40
    let end = *m.add(32).cast::<usize>() + *m.add(40).cast::<usize>();
    let here = c as usize;
    if (*c).len < HEAD || end - here < (*c).len {
        return ptr::null_mut();
    }
    let next = here + (*c).len.next_multiple_of(8);
    if next + HEAD > end || next + (*(next as *const Cmsg)).len.max(HEAD) > end { ptr::null_mut() } else { next as *mut Cmsg }
}
fn pad(b: &mut [u8]) {
    // Pad1, or PadN with its length
    match b {
        [] => {}
        [one] => *one = 0,
        [kind, len, rest @ ..] => {
            *kind = 1;
            *len = rest.len() as u8;
            rest.fill(0);
        }
    }
}
c! {
    inet6_opt_init(b: *mut u8, n: u32) -> c_int = {
        if !b.is_null() {
            if n == 0 || n % 8 != 0 || n / 8 > 256 { return -1; }
            *b.add(1) = (n / 8 - 1) as u8;
        }
        2
    };
    inet6_opt_get_val(d: *const u8, off: c_int, v: *mut u8, n: u32) -> c_int = { ptr::copy_nonoverlapping(d.add(off as usize), v, n as usize); off + n as c_int };
    inet6_opt_set_val(d: *mut u8, off: c_int, v: *const u8, n: u32) -> c_int = { ptr::copy_nonoverlapping(v, d.add(off as usize), n as usize); off + n as c_int };
}
#[no_mangle]
pub unsafe extern "C" fn inet6_opt_append(b: *mut u8, blen: u32, off: c_int, kind: u8, n: u32, align: u8, data: *mut *mut u8) -> c_int {
    if off < 2 || kind <= 1 || n > 255 || align == 0 || align > 8 || !align.is_power_of_two() || u32::from(align) > n {
        return -1;
    }
    let start = off as usize;
    // The data, two bytes in, has to be aligned.
    let gap = (start + 2).next_multiple_of(align.into()) - start - 2;
    let end = start + gap + 2 + n as usize;
    if !b.is_null() {
        if end > blen as usize {
            return -1;
        }
        pad(core::slice::from_raw_parts_mut(b.add(start), gap));
        *b.add(start + gap) = kind;
        *b.add(start + gap + 1) = n as u8;
        *data = b.add(start + gap + 2);
    }
    end as c_int
}
#[no_mangle]
pub unsafe extern "C" fn inet6_opt_finish(b: *mut u8, blen: u32, off: c_int) -> c_int {
    if off < 2 {
        return -1;
    }
    let end = (off as usize).next_multiple_of(8);
    if !b.is_null() {
        if end > blen as usize {
            return -1;
        }
        pad(core::slice::from_raw_parts_mut(b.add(off as usize), end - off as usize));
    }
    end as c_int
}
#[no_mangle]
pub unsafe extern "C" fn inet6_opt_next(b: *mut u8, blen: u32, off: c_int, kind: *mut u8, n: *mut u32, data: *mut *mut u8) -> c_int {
    let mut at = off.max(2) as usize;
    if off != 0 && off < 2 {
        return -1;
    }
    let len = blen as usize;
    while at < len {
        let k = *b.add(at);
        if k == 0 {
            at += 1;
            continue;
        }
        if at + 2 > len || at + 2 + usize::from(*b.add(at + 1)) > len {
            return -1;
        }
        let size = usize::from(*b.add(at + 1));
        if k == 1 {
            at += 2 + size;
            continue;
        }
        (*kind, *n, *data) = (k, size as u32, b.add(at + 2));
        return (at + 2 + size) as c_int;
    }
    -1
}
#[no_mangle]
pub unsafe extern "C" fn inet6_opt_find(b: *mut u8, blen: u32, off: c_int, want: u8, n: *mut u32, data: *mut *mut u8) -> c_int {
    if off != 0 && off < 2 {
        return -1;
    }
    let mut at = off.max(2) as usize;
    let len = blen as usize;
    while at < len {
        let k = *b.add(at);
        if k == 0 {
            at += 1;
            if want == 0 {
                (*n, *data) = (0, ptr::null_mut());
                return at as c_int;
            }
            continue;
        }
        if at + 2 > len || at + 2 + usize::from(*b.add(at + 1)) > len {
            return -1;
        }
        let size = usize::from(*b.add(at + 1));
        if k == want {
            (*n, *data) = (size as u32, b.add(at + 2));
            return (at + 2 + size) as c_int;
        }
        at += 2 + size;
    }
    -1
}
// The interface of RFC 2292: options in a control message that grows.
#[no_mangle]
pub extern "C" fn inet6_option_space(n: c_int) -> c_int {
    // Room for the header, its two bytes and up to seven of alignment.
    ((HEAD + (n as usize + 2).next_multiple_of(8)).next_multiple_of(8)) as c_int
}
#[no_mangle]
pub unsafe extern "C" fn inet6_option_init(b: P, c: *mut *mut Cmsg, kind: c_int) -> c_int {
    // IPV6_HOPOPTS or IPV6_DSTOPTS
    if kind != 54 && kind != 59 {
        return -1;
    }
    let h = b.cast::<Cmsg>();
    *h = Cmsg { len: HEAD, level: 41, kind };
    *c = h;
    0
}
unsafe fn option_room(c: *mut Cmsg, data: usize, times: c_int, plus: c_int) -> *mut u8 {
    if !matches!(times, 1 | 2 | 4 | 8) || !(0..=7).contains(&plus) {
        return ptr::null_mut();
    }
    let base = c.cast::<u8>().add(HEAD);
    let mut used = (*c).len - HEAD;
    if used == 0 {
        ptr::write_bytes(base, 0, 2);
        used = 2;
    }
    // The option starts at a multiple of `times`, plus `plus`.
    let mut at = used;
    while at % times as usize != plus as usize % times as usize {
        at += 1;
    }
    pad(core::slice::from_raw_parts_mut(base.add(used), at - used));
    let end = at + data;
    let full = end.next_multiple_of(8);
    pad(core::slice::from_raw_parts_mut(base.add(end), full - end));
    if full / 8 > 256 {
        return ptr::null_mut();
    }
    *base.add(1) = (full / 8 - 1) as u8;
    (*c).len = HEAD + full;
    base.add(at)
}
#[no_mangle]
pub unsafe extern "C" fn inet6_option_alloc(c: *mut Cmsg, n: c_int, times: c_int, plus: c_int) -> *mut u8 {
    option_room(c, n as usize, times, plus)
}
#[no_mangle]
pub unsafe extern "C" fn inet6_option_append(c: *mut Cmsg, opt: *const u8, times: c_int, plus: c_int) -> c_int {
    let n = if *opt == 0 { 1 } else { usize::from(*opt.add(1)) + 2 };
    let p = option_room(c, n, times, plus);
    if p.is_null() {
        return -1;
    }
    ptr::copy_nonoverlapping(opt, p, n);
    0
}
unsafe fn option_next(c: *const Cmsg, at: *mut *mut u8, want: Option<u8>) -> c_int {
    if (*c).level != 41 || (*c).kind != 54 && (*c).kind != 59 || (*c).len < HEAD + 8 {
        return -1;
    }
    let base = c.cast::<u8>().add(HEAD).cast_mut();
    let len = 8 * (usize::from(*base.add(1)) + 1);
    if (*c).len < HEAD + len {
        return -1;
    }
    let size = |p: usize| if *base.add(p) == 0 { Some(1) } else { (p + 1 < len).then(|| usize::from(*base.add(p + 1)) + 2).filter(|n| p + n <= len) };
    let mut p = 2;
    if !(*at).is_null() {
        if *at < base.add(2) || *at >= base.add(len) {
            return -1;
        }
        p = (*at).offset_from(base) as usize;
        match size(p) {
            Some(n) => p += n,
            None => return -1,
        }
    }
    while p < len {
        let Some(n) = size(p) else { break };
        let k = *base.add(p);
        if want.map_or(k > 1, |w| w == k) {
            *at = base.add(p);
            return 0;
        }
        p += n;
    }
    *at = ptr::null_mut();
    -1
}
c! {
    inet6_option_next(c: *const Cmsg, at: *mut *mut u8) -> c_int = option_next(c, at, None);
    inet6_option_find(c: *const Cmsg, at: *mut *mut u8, kind: c_int) -> c_int = option_next(c, at, Some(kind as u8));
}
// Routing headers: next header, length, type, segments left, 4 bytes, then addresses. Only type 0.
c! {
    inet6_rth_space(kind: c_int, n: c_int) -> u32 = if kind == 0 && (0..=127).contains(&n) { 8 + 16 * n as u32 } else { 0 };
    inet6_rth_segments(b: *const u8) -> c_int = if *b.add(2) == 0 { c_int::from(*b.add(1)) / 2 } else { -1 };
    inet6_rth_getaddr(b: *const u8, i: c_int) -> *mut u8 = if *b.add(2) == 0 && i >= 0 && i < c_int::from(*b.add(1)) / 2 { b.add(8 + 16 * i as usize).cast_mut() } else { ptr::null_mut() };
}
#[no_mangle]
pub unsafe extern "C" fn inet6_rth_init(b: *mut u8, len: u32, kind: c_int, n: c_int) -> *mut u8 {
    let need = inet6_rth_space(kind, n);
    if need == 0 || len < need {
        return ptr::null_mut();
    }
    ptr::write_bytes(b, 0, len as usize);
    *b.add(1) = (2 * n) as u8;
    b
}
#[no_mangle]
pub unsafe extern "C" fn inet6_rth_add(b: *mut u8, a: *const [u8; 16]) -> c_int {
    if *b.add(2) != 0 || c_int::from(*b.add(1)) < 2 * c_int::from(*b.add(3)) + 2 {
        return -1;
    }
    *b.add(8 + 16 * usize::from(*b.add(3))).cast::<[u8; 16]>() = *a;
    *b.add(3) += 1;
    0
}
#[no_mangle]
pub unsafe extern "C" fn inet6_rth_reverse(from: *const u8, to: *mut u8) -> c_int {
    if *from.add(2) != 0 {
        return -1;
    }
    let n = usize::from(*from.add(1)) / 2;
    ptr::copy(from, to, 8);
    let addrs: Vec<[u8; 16]> = (0..n).map(|i| *from.add(8 + 16 * i).cast::<[u8; 16]>()).collect();
    for (i, a) in addrs.iter().rev().enumerate() {
        *to.add(8 + 16 * i).cast::<[u8; 16]>() = *a;
    }
    *to.add(3) = n as u8;
    0
}

// --- multicast source filters ----------------------------------------------------------------------------------------------------

/// The level of setsockopt for an address's family.
unsafe fn level(a: *const u16) -> usize {
    if *a == 10 { 41 } else { 0 }
}
#[no_mangle]
pub unsafe extern "C" fn setsourcefilter(s: c_int, ifc: u32, group: *const u8, glen: u32, mode: u32, n: u32, list: *const [u8; 128]) -> c_int {
    // struct group_filter: interface, group (128 bytes at 8), mode, count, sources
    let mut b = alloc::vec![0u64; 18 + 16 * n as usize];
    let p = b.as_mut_ptr().cast::<u8>();
    *p.cast::<u32>() = ifc;
    ptr::copy_nonoverlapping(group, p.add(8), glen.min(128) as usize);
    *p.add(136).cast::<[u32; 2]>() = [mode, n];
    ptr::copy_nonoverlapping(list, p.add(144).cast(), n as usize);
    ret_i(sc5(54, s as usize, level(group.cast()), 48, p as usize, 144 + 128 * n as usize))
}
#[no_mangle]
pub unsafe extern "C" fn getsourcefilter(s: c_int, ifc: u32, group: *const u8, glen: u32, mode: *mut u32, n: *mut u32, list: *mut [u8; 128]) -> c_int {
    let room = *n as usize;
    let mut b = alloc::vec![0u64; 18 + 16 * room];
    let p = b.as_mut_ptr().cast::<u8>();
    *p.cast::<u32>() = ifc;
    ptr::copy_nonoverlapping(group, p.add(8), glen.min(128) as usize);
    *p.add(140).cast::<u32>() = *n;
    let mut len = 144 + 128 * *n;
    let r = ret_i(sc5(55, s as usize, level(group.cast()), 48, p as usize, ptr::addr_of_mut!(len) as usize));
    if r == 0 {
        let [m, have] = *p.add(136).cast::<[u32; 2]>();
        (*mode, *n) = (m, have);
        ptr::copy_nonoverlapping(p.add(144).cast(), list, room.min(have as usize));
    }
    r
}
#[no_mangle]
pub unsafe extern "C" fn setipv4sourcefilter(s: c_int, ifc: u32, group: u32, mode: u32, n: u32, list: *const u32) -> c_int {
    let mut b = alloc::vec![group, ifc, mode, n];
    b.extend_from_slice(core::slice::from_raw_parts(list, if n == 0 { 0 } else { n as usize }));
    ret_i(sc5(54, s as usize, 0, 41, b.as_ptr() as usize, 4 * b.len()))
}
#[no_mangle]
pub unsafe extern "C" fn getipv4sourcefilter(s: c_int, ifc: u32, group: u32, mode: *mut u32, n: *mut u32, list: *mut u32) -> c_int {
    let mut b = alloc::vec![0u32; 4 + *n as usize];
    b[..4].copy_from_slice(&[group, ifc, 0, *n]);
    let mut len = 4 * b.len() as u32;
    let r = ret_i(sc5(55, s as usize, 0, 41, b.as_mut_ptr() as usize, ptr::addr_of_mut!(len) as usize));
    if r == 0 {
        ptr::copy_nonoverlapping(b[4..].as_ptr(), list, b[3].min(*n) as usize);
        (*mode, *n) = (b[2], b[3]);
    }
    r
}

// --- names of errors ------------------------------------------------------------------------------------------------------------------

/// Every errno's name, from 1; the two gaps have none.
static NAMES: &str = "EPERM ENOENT ESRCH EINTR EIO ENXIO E2BIG ENOEXEC EBADF ECHILD EAGAIN ENOMEM EACCES EFAULT ENOTBLK EBUSY EEXIST EXDEV ENODEV ENOTDIR EISDIR EINVAL ENFILE EMFILE ENOTTY ETXTBSY EFBIG ENOSPC ESPIPE EROFS EMLINK EPIPE EDOM ERANGE EDEADLK ENAMETOOLONG ENOLCK ENOSYS ENOTEMPTY ELOOP - ENOMSG EIDRM ECHRNG EL2NSYNC EL3HLT EL3RST ELNRNG EUNATCH ENOCSI EL2HLT EBADE EBADR EXFULL ENOANO EBADRQC EBADSLT - EBFONT ENOSTR ENODATA ETIME ENOSR ENONET ENOPKG EREMOTE ENOLINK EADV ESRMNT ECOMM EPROTO EMULTIHOP EDOTDOT EBADMSG EOVERFLOW ENOTUNIQ EBADFD EREMCHG ELIBACC ELIBBAD ELIBSCN ELIBMAX ELIBEXEC EILSEQ ERESTART ESTRPIPE EUSERS ENOTSOCK EDESTADDRREQ EMSGSIZE EPROTOTYPE ENOPROTOOPT EPROTONOSUPPORT ESOCKTNOSUPPORT EOPNOTSUPP EPFNOSUPPORT EAFNOSUPPORT EADDRINUSE EADDRNOTAVAIL ENETDOWN ENETUNREACH ENETRESET ECONNABORTED ECONNRESET ENOBUFS EISCONN ENOTCONN ESHUTDOWN ETOOMANYREFS ETIMEDOUT ECONNREFUSED EHOSTDOWN EHOSTUNREACH EALREADY EINPROGRESS ESTALE EUCLEAN ENOTNAM ENAVAIL EISNAM EREMOTEIO EDQUOT ENOMEDIUM EMEDIUMTYPE ECANCELED ENOKEY EKEYEXPIRED EKEYREVOKED EKEYREJECTED EOWNERDEAD ENOTRECOVERABLE ERFKILL EHWPOISON";
#[no_mangle]
pub unsafe extern "C" fn strerrorname_np(e: c_int) -> *const c_char {
    if e == 0 {
        return b"0\0".as_ptr();
    }
    static mut LIST: Vec<Vec<u8>> = Vec::new();
    static LOCK: fl::lock::Lock = fl::lock::Lock::new();
    LOCK.lock();
    let l = &mut *ptr::addr_of_mut!(LIST);
    if l.is_empty() {
        l.extend(NAMES.split(' ').map(|n| [n.as_bytes(), b"\0"].concat()));
    }
    let r = usize::try_from(e).ok().and_then(|e| l.get(e.wrapping_sub(1))).filter(|n| n[0] == b'E').map_or(ptr::null(), |n| n.as_ptr());
    LOCK.unlock();
    r
}

// --- spawning, the newer parts --------------------------------------------------------------------------

type Args = *const *const i8;
/// posix_spawn, but with a descriptor of the child instead of its number.
#[no_mangle]
pub unsafe extern "C" fn pidfd_spawn(fd: *mut c_int, path: *const i8, fa: *const fl::process::FileActions, a: *const fl::process::SpawnAttr, argv: Args, envp: Args) -> c_int {
    fl::process::spawn(ptr::null_mut(), fd, path, fa, a, argv, envp, false)
}
#[no_mangle]
pub unsafe extern "C" fn pidfd_spawnp(fd: *mut c_int, file: *const i8, fa: *const fl::process::FileActions, a: *const fl::process::SpawnAttr, argv: Args, envp: Args) -> c_int {
    fl::process::spawn(ptr::null_mut(), fd, file, fa, a, argv, envp, true)
}
c! {
    posix_spawn_file_actions_addclosefrom_np(fa: *mut fl::process::FileActions, fd: c_int) -> c_int = fl::process::add_closefrom(fa, fd);
    posix_spawn_file_actions_addtcsetpgrp_np(fa: *mut fl::process::FileActions, fd: c_int) -> c_int = fl::process::add_tcsetpgrp(fa, fd);
}
