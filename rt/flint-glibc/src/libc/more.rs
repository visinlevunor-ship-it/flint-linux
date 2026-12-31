//! More of glibc: the drand48 family, search trees and lists, C11 threads, <stdbit.h>, POSIX
//! message queues and timers, pseudo-terminals, argz/envz vectors, and the older signal,
//! number and file functions.

use crate::fl;
use crate::fl::sys::{ret, ret_i, sc1, sc2, sc3, sc4, sc5, sc6};
use core::ffi::c_void;
use core::ptr;

type c_char = u8;
type c_int = i32;
type c_long = i64;
type size_t = usize;
type P = *mut c_void;

const EINTR: c_int = 4;
const ENOMEM: c_int = 12;
const EINVAL: c_int = 22;
const ENOTTY: c_int = 25;
const ERANGE: c_int = 34;

extern "C" {
    fn malloc(n: size_t) -> *mut u8;
    fn realloc(p: *mut u8, n: size_t) -> *mut u8;
    fn free(p: *mut u8);
    fn strlen(s: *const c_char) -> size_t;
    fn strdup(s: *const c_char) -> *mut c_char;
    fn strcmp(a: *const c_char, b: *const c_char) -> c_int;
    fn strncmp(a: *const c_char, b: *const c_char, n: size_t) -> c_int;
    fn memcpy(d: *mut c_void, s: *const c_void, n: size_t) -> *mut c_void;
    fn memmove(d: *mut c_void, s: *const c_void, n: size_t) -> *mut c_void;
    fn getenv(n: *const c_char) -> *mut c_char;
    fn open(p: *const c_char, flags: c_int, ...) -> c_int;
    fn close(fd: c_int) -> c_int;
    fn dup2(a: c_int, b: c_int) -> c_int;
    fn fork() -> c_int;
    fn setsid() -> c_int;
    fn chdir(p: *const c_char) -> c_int;
    fn _exit(c: c_int) -> !;
    fn ioctl(fd: c_int, req: u64, ...) -> c_int;
    fn tcsetattr(fd: c_int, when: c_int, t: *const c_void) -> c_int;
    fn sigaction(sig: c_int, act: *const SigAction, old: *mut SigAction) -> c_int;
    fn sigprocmask(how: c_int, set: *const SigSet, old: *mut SigSet) -> c_int;
    fn sigsuspend(set: *const SigSet) -> c_int;
    fn raise(sig: c_int) -> c_int;
    fn snprintf(b: *mut c_char, n: size_t, f: *const c_char, ...) -> c_int;
    fn fprintf(f: *mut c_void, fmt: *const c_char, ...) -> c_int;
    fn strsignal(sig: c_int) -> *mut c_char;
    fn realpath(p: *const c_char, r: *mut c_char) -> *mut c_char;
    fn getuid() -> u32;
    fn getpwuid(u: u32) -> *mut *mut c_char;
    fn nanosleep(a: *const Ts, b: *mut Ts) -> c_int;
    fn clock_gettime(c: c_int, t: *mut Ts) -> c_int;
    fn clock_getres(c: c_int, t: *mut Ts) -> c_int;
    fn sched_yield() -> c_int;
    fn pthread_create(t: *mut u64, a: *const c_void, f: extern "C" fn(P) -> P, arg: P) -> c_int;
    fn pthread_join(t: u64, r: *mut P) -> c_int;
    fn pthread_detach(t: u64) -> c_int;
    fn pthread_self() -> u64;
    fn pthread_exit(r: P) -> !;
    fn pthread_once(o: P, f: extern "C" fn()) -> c_int;
    fn pthread_mutexattr_init(a: P) -> c_int;
    fn pthread_mutexattr_settype(a: P, t: c_int) -> c_int;
    fn pthread_mutex_init(m: P, a: *const c_void) -> c_int;
    fn pthread_mutex_lock(m: P) -> c_int;
    fn pthread_mutex_trylock(m: P) -> c_int;
    fn pthread_mutex_timedlock(m: P, t: *const Ts) -> c_int;
    fn pthread_mutex_unlock(m: P) -> c_int;
    fn pthread_mutex_destroy(m: P) -> c_int;
    fn pthread_cond_init(c: P, a: *const c_void) -> c_int;
    fn pthread_cond_signal(c: P) -> c_int;
    fn pthread_cond_broadcast(c: P) -> c_int;
    fn pthread_cond_wait(c: P, m: P) -> c_int;
    fn pthread_cond_timedwait(c: P, m: P, t: *const Ts) -> c_int;
    fn pthread_cond_destroy(c: P) -> c_int;
    fn pthread_key_create(k: *mut u32, d: Option<unsafe extern "C" fn(P)>) -> c_int;
    fn pthread_key_delete(k: u32) -> c_int;
    fn pthread_getspecific(k: u32) -> P;
    fn pthread_setspecific(k: u32, v: *const c_void) -> c_int;
    static stderr: *mut c_void;
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Ts {
    pub sec: i64,
    pub nsec: i64,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct SigSet([u64; 16]);
#[repr(C)]
#[derive(Clone, Copy)]
pub struct SigAction {
    handler: usize,
    mask: SigSet,
    flags: c_int,
    restorer: usize,
}

unsafe fn fail(e: c_int) -> c_int {
    fl::errno::set(e);
    -1
}
/// The arguments after the fixed ones.
unsafe fn extra(args: *mut core::ffi::VaList) -> super::printf::Va {
    super::printf::Va(args.cast())
}
unsafe fn bytes<'a>(s: *const c_char) -> &'a [u8] {
    core::slice::from_raw_parts(s, strlen(s))
}

// --- drand48 ---------------------------------------------------------------------------------

#[repr(C)]
pub struct Drand48 {
    x: [u16; 3],
    old: [u16; 3],
    c: u16,
    init: u16,
    a: u64,
}
static mut RAND48: Drand48 = Drand48 { x: [0; 3], old: [0; 3], c: 0, init: 0, a: 0 };

fn get48(x: &[u16; 3]) -> u64 {
    u64::from(x[0]) | u64::from(x[1]) << 16 | u64::from(x[2]) << 32
}
unsafe fn step48(x: *mut [u16; 3], d: *mut Drand48) -> u64 {
    if (*d).init == 0 {
        (*d).a = 0x5_deec_e66d;
        (*d).c = 0xb;
        (*d).init = 1;
    }
    let v = get48(&*x).wrapping_mul((*d).a).wrapping_add(u64::from((*d).c)) & 0xffff_ffff_ffff;
    *x = [v as u16, (v >> 16) as u16, (v >> 32) as u16];
    v
}
/// 48 random bits as a double in [0, 1).
fn unit48(v: u64) -> f64 {
    f64::from_bits(0x3ff << 52 | v << 4) - 1.0
}
fn long31(v: u64) -> c_long {
    (v >> 17) as c_long
}
fn long32(v: u64) -> c_long {
    c_long::from((v >> 16) as i32)
}

#[no_mangle]
pub unsafe extern "C" fn erand48_r(x: *mut [u16; 3], d: *mut Drand48, r: *mut f64) -> c_int {
    *r = unit48(step48(x, d));
    0
}
#[no_mangle]
pub unsafe extern "C" fn nrand48_r(x: *mut [u16; 3], d: *mut Drand48, r: *mut c_long) -> c_int {
    *r = long31(step48(x, d));
    0
}
#[no_mangle]
pub unsafe extern "C" fn jrand48_r(x: *mut [u16; 3], d: *mut Drand48, r: *mut c_long) -> c_int {
    *r = long32(step48(x, d));
    0
}
#[no_mangle]
pub unsafe extern "C" fn drand48_r(d: *mut Drand48, r: *mut f64) -> c_int {
    erand48_r(ptr::addr_of_mut!((*d).x), d, r)
}
#[no_mangle]
pub unsafe extern "C" fn lrand48_r(d: *mut Drand48, r: *mut c_long) -> c_int {
    nrand48_r(ptr::addr_of_mut!((*d).x), d, r)
}
#[no_mangle]
pub unsafe extern "C" fn mrand48_r(d: *mut Drand48, r: *mut c_long) -> c_int {
    jrand48_r(ptr::addr_of_mut!((*d).x), d, r)
}
#[no_mangle]
pub unsafe extern "C" fn srand48_r(seed: c_long, d: *mut Drand48) -> c_int {
    (*d).x = [0x330e, seed as u16, (seed >> 16) as u16];
    (*d).a = 0x5_deec_e66d;
    (*d).c = 0xb;
    (*d).init = 1;
    0
}
#[no_mangle]
pub unsafe extern "C" fn seed48_r(s: *const [u16; 3], d: *mut Drand48) -> c_int {
    (*d).old = (*d).x;
    (*d).x = *s;
    (*d).a = 0x5_deec_e66d;
    (*d).c = 0xb;
    (*d).init = 1;
    0
}
#[no_mangle]
pub unsafe extern "C" fn lcong48_r(p: *const [u16; 7], d: *mut Drand48) -> c_int {
    let p = *p;
    (*d).x = [p[0], p[1], p[2]];
    (*d).a = u64::from(p[5]) << 32 | u64::from(p[4]) << 16 | u64::from(p[3]);
    (*d).c = p[6];
    (*d).init = 1;
    0
}
#[no_mangle]
pub unsafe extern "C" fn drand48() -> f64 {
    let d = ptr::addr_of_mut!(RAND48);
    unit48(step48(ptr::addr_of_mut!((*d).x), d))
}
#[no_mangle]
pub unsafe extern "C" fn erand48(x: *mut [u16; 3]) -> f64 {
    unit48(step48(x, ptr::addr_of_mut!(RAND48)))
}
#[no_mangle]
pub unsafe extern "C" fn lrand48() -> c_long {
    let d = ptr::addr_of_mut!(RAND48);
    long31(step48(ptr::addr_of_mut!((*d).x), d))
}
#[no_mangle]
pub unsafe extern "C" fn nrand48(x: *mut [u16; 3]) -> c_long {
    long31(step48(x, ptr::addr_of_mut!(RAND48)))
}
#[no_mangle]
pub unsafe extern "C" fn mrand48() -> c_long {
    let d = ptr::addr_of_mut!(RAND48);
    long32(step48(ptr::addr_of_mut!((*d).x), d))
}
#[no_mangle]
pub unsafe extern "C" fn jrand48(x: *mut [u16; 3]) -> c_long {
    long32(step48(x, ptr::addr_of_mut!(RAND48)))
}
#[no_mangle]
pub unsafe extern "C" fn srand48(seed: c_long) {
    srand48_r(seed, ptr::addr_of_mut!(RAND48));
}
#[no_mangle]
pub unsafe extern "C" fn seed48(s: *const [u16; 3]) -> *mut u16 {
    seed48_r(s, ptr::addr_of_mut!(RAND48));
    ptr::addr_of_mut!(RAND48.old).cast()
}
#[no_mangle]
pub unsafe extern "C" fn lcong48(p: *const [u16; 7]) {
    lcong48_r(p, ptr::addr_of_mut!(RAND48));
}

// --- search trees (AVL) and lists -------------------------------------------------------------

type Cmp = unsafe extern "C" fn(*const c_void, *const c_void) -> c_int;

/// Callers see only `key`, the first field.
#[repr(C)]
pub struct Tree {
    key: *const c_void,
    kids: [*mut Tree; 2],
    height: i32,
}

unsafe fn height(t: *mut Tree) -> i32 {
    if t.is_null() { 0 } else { (*t).height }
}
unsafe fn measure(t: *mut Tree) {
    (*t).height = 1 + height((*t).kids[0]).max(height((*t).kids[1]));
}
/// Lift kid `d` of `*t` above it.
unsafe fn rotate(t: *mut *mut Tree, d: usize) {
    let (x, y) = (*t, (**t).kids[d]);
    (*x).kids[d] = (*y).kids[1 - d];
    (*y).kids[1 - d] = x;
    measure(x);
    measure(y);
    *t = y;
}
unsafe fn balance(t: *mut *mut Tree) {
    let n = *t;
    for d in 0..2 {
        if height((*n).kids[d]) > height((*n).kids[1 - d]) + 1 {
            let k = (*n).kids[d];
            if height((*k).kids[1 - d]) > height((*k).kids[d]) {
                rotate(ptr::addr_of_mut!((*n).kids[d]), 1 - d);
            }
            return rotate(t, d);
        }
    }
    measure(n);
}
/// The links from the root to where `key` is or would be. A balanced tree is never this deep.
struct Path {
    links: [*mut *mut Tree; 96],
    n: usize,
}
unsafe fn descend(key: *const c_void, root: *mut *mut Tree, cmp: Cmp) -> Path {
    let mut p = Path { links: [ptr::null_mut(); 96], n: 1 };
    p.links[0] = root;
    loop {
        let t = *p.links[p.n - 1];
        if t.is_null() {
            return p;
        }
        let c = cmp(key, (*t).key);
        if c == 0 {
            return p;
        }
        p.links[p.n] = ptr::addr_of_mut!((*t).kids[usize::from(c > 0)]);
        p.n += 1;
    }
}
#[no_mangle]
pub unsafe extern "C" fn tsearch(key: *const c_void, root: *mut *mut Tree, cmp: Cmp) -> *mut Tree {
    if root.is_null() {
        return ptr::null_mut();
    }
    let p = descend(key, root, cmp);
    let at = p.links[p.n - 1];
    if !(*at).is_null() {
        return *at;
    }
    let n = malloc(core::mem::size_of::<Tree>()).cast::<Tree>();
    if n.is_null() {
        return n;
    }
    n.write(Tree { key, kids: [ptr::null_mut(); 2], height: 1 });
    *at = n;
    for l in p.links[..p.n - 1].iter().rev() {
        balance(*l);
    }
    n
}
#[no_mangle]
pub unsafe extern "C" fn tfind(key: *const c_void, root: *const *mut Tree, cmp: Cmp) -> *mut Tree {
    if root.is_null() {
        return ptr::null_mut();
    }
    let p = descend(key, root.cast_mut(), cmp);
    *p.links[p.n - 1]
}
#[no_mangle]
pub unsafe extern "C" fn tdelete(key: *const c_void, root: *mut *mut Tree, cmp: Cmp) -> *mut Tree {
    if root.is_null() {
        return ptr::null_mut();
    }
    let mut p = descend(key, root, cmp);
    let at = p.n - 1;
    let gone = *p.links[at];
    if gone.is_null() {
        return gone;
    }
    // The parent; for the root, any other non-null pointer will do.
    let parent = if at == 0 { gone } else { *p.links[at - 1] };
    if (*gone).kids[0].is_null() {
        *p.links[at] = (*gone).kids[1];
        p.n = at;
    } else {
        // Put the largest smaller node in its place.
        p.links[p.n] = ptr::addr_of_mut!((*gone).kids[0]);
        p.n += 1;
        while !(**p.links[p.n - 1]).kids[1].is_null() {
            p.links[p.n] = ptr::addr_of_mut!((**p.links[p.n - 1]).kids[1]);
            p.n += 1;
        }
        let heir = *p.links[p.n - 1];
        *p.links[p.n - 1] = (*heir).kids[0];
        (*heir).kids = (*gone).kids;
        *p.links[at] = heir;
        p.links[at + 1] = ptr::addr_of_mut!((*heir).kids[0]);
        p.n -= 1;
    }
    free(gone.cast());
    for l in p.links[..p.n].iter().rev() {
        if !(**l).is_null() {
            balance(*l);
        }
    }
    parent
}
unsafe fn walk(t: *const Tree, depth: c_int, f: &mut dyn FnMut(*const Tree, c_int, c_int)) {
    if (*t).kids[0].is_null() && (*t).kids[1].is_null() {
        return f(t, 3, depth); // leaf
    }
    f(t, 0, depth); // preorder
    if !(*t).kids[0].is_null() {
        walk((*t).kids[0], depth + 1, f);
    }
    f(t, 1, depth); // postorder: between the two kids
    if !(*t).kids[1].is_null() {
        walk((*t).kids[1], depth + 1, f);
    }
    f(t, 2, depth); // endorder
}
#[no_mangle]
pub unsafe extern "C" fn twalk(root: *const Tree, f: Option<unsafe extern "C" fn(*const Tree, c_int, c_int)>) {
    if let (false, Some(f)) = (root.is_null(), f) {
        walk(root, 0, &mut |t, v, d| f(t, v, d));
    }
}
#[no_mangle]
pub unsafe extern "C" fn twalk_r(root: *const Tree, f: Option<unsafe extern "C" fn(*const Tree, c_int, P)>, arg: P) {
    if let (false, Some(f)) = (root.is_null(), f) {
        walk(root, 0, &mut |t, v, _| f(t, v, arg));
    }
}
#[no_mangle]
pub unsafe extern "C" fn tdestroy(root: *mut Tree, f: Option<unsafe extern "C" fn(P)>) {
    if root.is_null() {
        return;
    }
    for k in (*root).kids {
        tdestroy(k, f);
    }
    if let Some(f) = f {
        f((*root).key.cast_mut());
    }
    free(root.cast());
}
#[no_mangle]
pub unsafe extern "C" fn lfind(key: *const c_void, base: *const c_void, n: *mut size_t, size: size_t, cmp: Cmp) -> P {
    (0..*n).map(|i| base.cast::<u8>().add(i * size).cast::<c_void>()).find(|e| cmp(key, *e) == 0).map_or(ptr::null_mut(), |e| e.cast_mut())
}
#[no_mangle]
pub unsafe extern "C" fn lsearch(key: *const c_void, base: P, n: *mut size_t, size: size_t, cmp: Cmp) -> P {
    let e = lfind(key, base, n, size, cmp);
    if !e.is_null() {
        return e;
    }
    let end = base.cast::<u8>().add(*n * size).cast();
    *n += 1;
    memcpy(end, key, size)
}
#[no_mangle]
pub unsafe extern "C" fn insque(e: *mut [*mut c_void; 2], prev: *mut [*mut c_void; 2]) {
    if prev.is_null() {
        *e = [ptr::null_mut(); 2];
        return;
    }
    let next = (*prev)[0].cast::<[*mut c_void; 2]>();
    (*prev)[0] = e.cast();
    if !next.is_null() {
        (*next)[1] = e.cast();
    }
    *e = [next.cast(), prev.cast()];
}
#[no_mangle]
pub unsafe extern "C" fn remque(e: *mut [*mut c_void; 2]) {
    let [next, prev] = *e;
    if !next.is_null() {
        (*next.cast::<[*mut c_void; 2]>())[1] = prev;
    }
    if !prev.is_null() {
        (*prev.cast::<[*mut c_void; 2]>())[0] = next;
    }
}

// --- C11 threads --------------------------------------------------------------------------------

const ETIMEDOUT: c_int = 110;
const EBUSY: c_int = 16;

/// An errno value as thrd_success, thrd_busy, thrd_error, thrd_nomem or thrd_timedout.
fn thrd(e: c_int) -> c_int {
    match e {
        0 => 0,
        EBUSY => 1,
        ENOMEM => 3,
        ETIMEDOUT => 4,
        _ => 2,
    }
}
#[repr(C)]
struct Start {
    f: unsafe extern "C" fn(P) -> c_int,
    arg: P,
}
extern "C" fn thrd_main(p: P) -> P {
    // SAFETY: p is the Start thrd_create made for this thread alone.
    unsafe {
        let s = p.cast::<Start>().read();
        free(p.cast());
        (s.f)(s.arg) as isize as P
    }
}
#[no_mangle]
pub unsafe extern "C" fn thrd_create(t: *mut u64, f: unsafe extern "C" fn(P) -> c_int, arg: P) -> c_int {
    let s = malloc(core::mem::size_of::<Start>()).cast::<Start>();
    if s.is_null() {
        return 3;
    }
    s.write(Start { f, arg });
    let e = pthread_create(t, ptr::null(), thrd_main, s.cast());
    if e != 0 {
        free(s.cast());
    }
    thrd(if e == 11 { ENOMEM } else { e })
}
#[no_mangle]
pub unsafe extern "C" fn thrd_join(t: u64, r: *mut c_int) -> c_int {
    let mut v: P = ptr::null_mut();
    let e = pthread_join(t, &mut v);
    if !r.is_null() {
        *r = v as isize as c_int;
    }
    thrd(e)
}
#[no_mangle]
pub unsafe extern "C" fn thrd_exit(r: c_int) -> ! {
    pthread_exit(r as isize as P)
}
#[no_mangle]
pub unsafe extern "C" fn thrd_detach(t: u64) -> c_int {
    thrd(pthread_detach(t))
}
#[no_mangle]
pub unsafe extern "C" fn thrd_current() -> u64 {
    pthread_self()
}
#[no_mangle]
pub extern "C" fn thrd_equal(a: u64, b: u64) -> c_int {
    c_int::from(a == b)
}
#[no_mangle]
pub unsafe extern "C" fn thrd_yield() {
    sched_yield();
}
#[no_mangle]
pub unsafe extern "C" fn thrd_sleep(t: *const Ts, left: *mut Ts) -> c_int {
    if nanosleep(t, left) == 0 {
        0
    } else if fl::errno::get() == EINTR {
        -1
    } else {
        -2
    }
}
#[no_mangle]
pub unsafe extern "C" fn mtx_init(m: P, kind: c_int) -> c_int {
    if !(0..=3).contains(&kind) {
        return 2;
    }
    let mut a = [0u64; 2];
    let a = ptr::addr_of_mut!(a).cast();
    pthread_mutexattr_init(a);
    pthread_mutexattr_settype(a, kind & 1);
    thrd(pthread_mutex_init(m, a))
}
#[no_mangle]
pub unsafe extern "C" fn mtx_lock(m: P) -> c_int {
    thrd(pthread_mutex_lock(m))
}
#[no_mangle]
pub unsafe extern "C" fn mtx_trylock(m: P) -> c_int {
    thrd(pthread_mutex_trylock(m))
}
#[no_mangle]
pub unsafe extern "C" fn mtx_timedlock(m: P, t: *const Ts) -> c_int {
    thrd(pthread_mutex_timedlock(m, t))
}
#[no_mangle]
pub unsafe extern "C" fn mtx_unlock(m: P) -> c_int {
    thrd(pthread_mutex_unlock(m))
}
#[no_mangle]
pub unsafe extern "C" fn mtx_destroy(m: P) {
    pthread_mutex_destroy(m);
}
#[no_mangle]
pub unsafe extern "C" fn cnd_init(c: P) -> c_int {
    thrd(pthread_cond_init(c, ptr::null()))
}
#[no_mangle]
pub unsafe extern "C" fn cnd_signal(c: P) -> c_int {
    thrd(pthread_cond_signal(c))
}
#[no_mangle]
pub unsafe extern "C" fn cnd_broadcast(c: P) -> c_int {
    thrd(pthread_cond_broadcast(c))
}
#[no_mangle]
pub unsafe extern "C" fn cnd_wait(c: P, m: P) -> c_int {
    thrd(pthread_cond_wait(c, m))
}
#[no_mangle]
pub unsafe extern "C" fn cnd_timedwait(c: P, m: P, t: *const Ts) -> c_int {
    thrd(pthread_cond_timedwait(c, m, t))
}
#[no_mangle]
pub unsafe extern "C" fn cnd_destroy(c: P) {
    pthread_cond_destroy(c);
}
#[no_mangle]
pub unsafe extern "C" fn tss_create(k: *mut u32, d: Option<unsafe extern "C" fn(P)>) -> c_int {
    thrd(pthread_key_create(k, d))
}
#[no_mangle]
pub unsafe extern "C" fn tss_delete(k: u32) {
    pthread_key_delete(k);
}
#[no_mangle]
pub unsafe extern "C" fn tss_get(k: u32) -> P {
    pthread_getspecific(k)
}
#[no_mangle]
pub unsafe extern "C" fn tss_set(k: u32, v: P) -> c_int {
    thrd(pthread_setspecific(k, v))
}
#[no_mangle]
pub unsafe extern "C" fn call_once(o: P, f: extern "C" fn()) {
    pthread_once(o, f);
}

// --- <stdbit.h> -----------------------------------------------------------------------------------

/// The 14 functions for one type, in the order of the names given.
macro_rules! stdbit {
    ($t:ty: $lz:ident $lo:ident $tz:ident $to:ident $flz:ident $flo:ident $ftz:ident $fto:ident $cz:ident $co:ident $single:ident $width:ident $floor:ident $ceil:ident) => {
        #[no_mangle]
        pub extern "C" fn $lz(x: $t) -> u32 { x.leading_zeros() }
        #[no_mangle]
        pub extern "C" fn $lo(x: $t) -> u32 { x.leading_ones() }
        #[no_mangle]
        pub extern "C" fn $tz(x: $t) -> u32 { x.trailing_zeros() }
        #[no_mangle]
        pub extern "C" fn $to(x: $t) -> u32 { x.trailing_ones() }
        #[no_mangle]
        pub extern "C" fn $flz(x: $t) -> u32 { if x == <$t>::MAX { 0 } else { x.leading_ones() + 1 } }
        #[no_mangle]
        pub extern "C" fn $flo(x: $t) -> u32 { if x == 0 { 0 } else { x.leading_zeros() + 1 } }
        #[no_mangle]
        pub extern "C" fn $ftz(x: $t) -> u32 { if x == <$t>::MAX { 0 } else { x.trailing_ones() + 1 } }
        #[no_mangle]
        pub extern "C" fn $fto(x: $t) -> u32 { if x == 0 { 0 } else { x.trailing_zeros() + 1 } }
        #[no_mangle]
        pub extern "C" fn $cz(x: $t) -> u32 { x.count_zeros() }
        #[no_mangle]
        pub extern "C" fn $co(x: $t) -> u32 { x.count_ones() }
        #[no_mangle]
        pub extern "C" fn $single(x: $t) -> bool { x.is_power_of_two() }
        #[no_mangle]
        pub extern "C" fn $width(x: $t) -> u32 { <$t>::BITS - x.leading_zeros() }
        #[no_mangle]
        pub extern "C" fn $floor(x: $t) -> $t { if x == 0 { 0 } else { 1 << (<$t>::BITS - 1 - x.leading_zeros()) } }
        #[no_mangle]
        pub extern "C" fn $ceil(x: $t) -> $t { x.checked_next_power_of_two().unwrap_or(0) }
    };
}
stdbit!(u8: stdc_leading_zeros_uc stdc_leading_ones_uc stdc_trailing_zeros_uc stdc_trailing_ones_uc stdc_first_leading_zero_uc stdc_first_leading_one_uc stdc_first_trailing_zero_uc stdc_first_trailing_one_uc stdc_count_zeros_uc stdc_count_ones_uc stdc_has_single_bit_uc stdc_bit_width_uc stdc_bit_floor_uc stdc_bit_ceil_uc);
stdbit!(u16: stdc_leading_zeros_us stdc_leading_ones_us stdc_trailing_zeros_us stdc_trailing_ones_us stdc_first_leading_zero_us stdc_first_leading_one_us stdc_first_trailing_zero_us stdc_first_trailing_one_us stdc_count_zeros_us stdc_count_ones_us stdc_has_single_bit_us stdc_bit_width_us stdc_bit_floor_us stdc_bit_ceil_us);
stdbit!(u32: stdc_leading_zeros_ui stdc_leading_ones_ui stdc_trailing_zeros_ui stdc_trailing_ones_ui stdc_first_leading_zero_ui stdc_first_leading_one_ui stdc_first_trailing_zero_ui stdc_first_trailing_one_ui stdc_count_zeros_ui stdc_count_ones_ui stdc_has_single_bit_ui stdc_bit_width_ui stdc_bit_floor_ui stdc_bit_ceil_ui);
stdbit!(u64: stdc_leading_zeros_ul stdc_leading_ones_ul stdc_trailing_zeros_ul stdc_trailing_ones_ul stdc_first_leading_zero_ul stdc_first_leading_one_ul stdc_first_trailing_zero_ul stdc_first_trailing_one_ul stdc_count_zeros_ul stdc_count_ones_ul stdc_has_single_bit_ul stdc_bit_width_ul stdc_bit_floor_ul stdc_bit_ceil_ul);
stdbit!(u64: stdc_leading_zeros_ull stdc_leading_ones_ull stdc_trailing_zeros_ull stdc_trailing_ones_ull stdc_first_leading_zero_ull stdc_first_leading_one_ull stdc_first_trailing_zero_ull stdc_first_trailing_one_ull stdc_count_zeros_ull stdc_count_ones_ull stdc_has_single_bit_ull stdc_bit_width_ull stdc_bit_floor_ull stdc_bit_ceil_ull);

// --- message queues ----------------------------------------------------------------------------------

/// The kernel wants the name without its leading slash.
unsafe fn queue_name(n: *const c_char) -> Option<*const c_char> {
    if *n != b'/' {
        fl::errno::set(EINVAL);
        return None;
    }
    Some(n.add(1))
}
#[no_mangle]
pub unsafe extern "C" fn mq_open(n: *const c_char, flags: c_int, mut args: ...) -> c_int {
    let Some(n) = queue_name(n) else { return -1 };
    let (mode, attr) = if flags & 0o100 != 0 { {
        let mut va = extra(&mut args);
        (va.int() as u32, va.int() as *const c_void)
    } } else { (0, ptr::null()) };
    ret_i(sc4(240, n as usize, flags as usize, mode as usize, attr as usize))
}
#[no_mangle]
pub unsafe extern "C" fn mq_unlink(n: *const c_char) -> c_int {
    let Some(n) = queue_name(n) else { return -1 };
    let r = ret_i(sc1(241, n as usize));
    if r < 0 && fl::errno::get() == 1 {
        fl::errno::set(13); // the kernel's EPERM is POSIX's EACCES here
    }
    r
}
#[no_mangle]
pub unsafe extern "C" fn mq_close(q: c_int) -> c_int {
    close(q)
}
#[no_mangle]
pub unsafe extern "C" fn mq_timedsend(q: c_int, m: *const c_char, n: size_t, prio: u32, t: *const Ts) -> c_int {
    ret_i(crate::fl::sys::cp5(242, q as usize, m as usize, n, prio as usize, t as usize))
}
#[no_mangle]
pub unsafe extern "C" fn mq_send(q: c_int, m: *const c_char, n: size_t, prio: u32) -> c_int {
    mq_timedsend(q, m, n, prio, ptr::null())
}
#[no_mangle]
pub unsafe extern "C" fn mq_timedreceive(q: c_int, m: *mut c_char, n: size_t, prio: *mut u32, t: *const Ts) -> isize {
    ret(crate::fl::sys::cp5(243, q as usize, m as usize, n, prio as usize, t as usize))
}
#[no_mangle]
pub unsafe extern "C" fn mq_receive(q: c_int, m: *mut c_char, n: size_t, prio: *mut u32) -> isize {
    mq_timedreceive(q, m, n, prio, ptr::null())
}
#[no_mangle]
pub unsafe extern "C" fn mq_setattr(q: c_int, new: *const c_void, old: P) -> c_int {
    ret_i(sc3(245, q as usize, new as usize, old as usize))
}
#[no_mangle]
pub unsafe extern "C" fn msgsnd(q: c_int, m: *const c_void, n: size_t, f: c_int) -> c_int {
    ret_i(crate::fl::sys::cp4(69, q as usize, m as usize, n, f as usize))
}
#[no_mangle]
pub unsafe extern "C" fn msgrcv(q: c_int, m: P, n: size_t, t: c_long, f: c_int) -> isize {
    ret(crate::fl::sys::cp5(70, q as usize, m as usize, n, t as usize, f as usize))
}
#[no_mangle]
pub unsafe extern "C" fn msgctl(q: c_int, cmd: c_int, b: P) -> c_int {
    ret_i(sc3(71, q as usize, cmd as usize, b as usize))
}

// --- POSIX timers ------------------------------------------------------------------------------------

/// struct sigevent: value, signal, how to notify, then a thread id or a function.
#[repr(C)]
pub struct SigEvent {
    pub value: usize,
    pub signo: c_int,
    pub notify: c_int,
    pub function: usize,
    pub attributes: *const c_void,
    pad: [u64; 4],
}
const SIGEV_THREAD: c_int = 2;
const SIGEV_THREAD_ID: c_int = 4;
/// The signal the helper thread of a SIGEV_THREAD timer waits for; programs never see it.
const SIGTIMER: c_int = 32;

/// A SIGEV_THREAD timer: a helper thread that calls the function each time it expires.
struct ThreadTimer {
    id: c_int,
    tid: core::sync::atomic::AtomicI32,
    stop: core::sync::atomic::AtomicBool,
    function: unsafe extern "C" fn(usize),
    pub value: usize,
}
use core::sync::atomic::Ordering::SeqCst;

/// timer_t is the kernel's number, or a ThreadTimer's address with the top bit set.
unsafe fn thread_timer(t: usize) -> Option<*mut ThreadTimer> {
    (t >> 63 == 1).then(|| (t << 1) as *mut ThreadTimer)
}
unsafe fn timer_id(t: usize) -> usize {
    thread_timer(t).map_or(t, |p| (*p).id as usize)
}
extern "C" fn timer_main(p: P) -> P {
    // SAFETY: p stays valid until timer_delete has set `stop`; this thread frees it.
    unsafe {
        let t = p.cast::<ThreadTimer>();
        let set = 1u64 << (SIGTIMER - 1);
        (*t).tid.store(sc1(186, 0) as c_int, SeqCst);
        sc4(202, (*t).tid.as_ptr() as usize, 1 | 128, 1, 0); // wake timer_create
        loop {
            let mut info = [0u8; 128];
            let r = sc4(128, ptr::addr_of!(set) as usize, info.as_mut_ptr() as usize, 0, 8) as isize;
            if (*t).stop.load(SeqCst) {
                break;
            }
            if r == SIGTIMER as isize {
                ((*t).function)((*t).value);
            }
        }
        free(p.cast());
    }
    ptr::null_mut()
}
#[no_mangle]
pub unsafe extern "C" fn timer_create(clock: c_int, ev: *const SigEvent, out: *mut usize) -> c_int {
    if ev.is_null() || (*ev).notify != SIGEV_THREAD {
        let mut id: c_int = 0;
        let r = ret_i(sc3(222, clock as usize, ev as usize, ptr::addr_of_mut!(id) as usize));
        if r == 0 {
            *out = id as usize;
        }
        return r;
    }
    let t = malloc(core::mem::size_of::<ThreadTimer>()).cast::<ThreadTimer>();
    if t.is_null() {
        return fail(11);
    }
    t.write(ThreadTimer { id: 0, tid: 0.into(), stop: false.into(), function: core::mem::transmute::<usize, unsafe extern "C" fn(usize)>((*ev).function), value: (*ev).value });
    // Every signal is blocked in the helper, so none meant for the program lands there.
    let (all, mut old) = (u64::MAX, 0u64);
    sc4(14, 0, ptr::addr_of!(all) as usize, ptr::addr_of_mut!(old) as usize, 8);
    let mut th = 0;
    let e = pthread_create(&mut th, (*ev).attributes, timer_main, t.cast());
    sc4(14, 2, ptr::addr_of!(old) as usize, 0, 8);
    if e != 0 {
        free(t.cast());
        return fail(e);
    }
    pthread_detach(th);
    while (*t).tid.load(SeqCst) == 0 {
        sc4(202, (*t).tid.as_ptr() as usize, 128, 0, 0);
    }
    let kernel = SigEvent { value: 0, signo: SIGTIMER, notify: SIGEV_THREAD_ID, function: (*t).tid.load(SeqCst) as usize, attributes: ptr::null(), pad: [0; 4] };
    let r = ret_i(sc3(222, clock as usize, ptr::addr_of!(kernel) as usize, ptr::addr_of_mut!((*t).id) as usize));
    if r < 0 {
        stop_timer_thread(t);
        return r;
    }
    *out = (t as usize >> 1) | 1 << 63;
    0
}
unsafe fn stop_timer_thread(t: *mut ThreadTimer) {
    let tid = (*t).tid.load(SeqCst);
    (*t).stop.store(true, SeqCst);
    sc3(234, sc1(39, 0) as usize, tid as usize, SIGTIMER as usize);
}
#[no_mangle]
pub unsafe extern "C" fn timer_delete(t: usize) -> c_int {
    let r = ret_i(sc1(226, timer_id(t)));
    if let Some(p) = thread_timer(t) {
        stop_timer_thread(p);
    }
    r
}
#[no_mangle]
pub unsafe extern "C" fn timer_settime(t: usize, flags: c_int, new: *const c_void, old: P) -> c_int {
    ret_i(sc4(223, timer_id(t), flags as usize, new as usize, old as usize))
}
#[no_mangle]
pub unsafe extern "C" fn timer_gettime(t: usize, v: P) -> c_int {
    ret_i(sc2(224, timer_id(t), v as usize))
}
#[no_mangle]
pub unsafe extern "C" fn timer_getoverrun(t: usize) -> c_int {
    ret_i(sc1(225, timer_id(t)))
}
#[no_mangle]
pub unsafe extern "C" fn timespec_get(t: *mut Ts, base: c_int) -> c_int {
    // TIME_UTC, TIME_MONOTONIC, TIME_ACTIVE, TIME_THREAD_ACTIVE are the clock's number plus one.
    if (1..=4).contains(&base) && clock_gettime(base - 1, t) == 0 { base } else { 0 }
}
#[no_mangle]
pub unsafe extern "C" fn timespec_getres(t: *mut Ts, base: c_int) -> c_int {
    if (1..=4).contains(&base) && (t.is_null() || clock_getres(base - 1, t) == 0) { base } else { 0 }
}

// --- terminals ----------------------------------------------------------------------------------------

const TCSBRK: u64 = 0x5409;
#[no_mangle]
pub unsafe extern "C" fn tcdrain(fd: c_int) -> c_int {
    ret_i(crate::fl::sys::cp3(16, fd as usize, TCSBRK as usize, 1))
}
#[no_mangle]
pub unsafe extern "C" fn tcsendbreak(fd: c_int, duration: c_int) -> c_int {
    if duration <= 0 { ioctl(fd, TCSBRK, 0usize) } else { ioctl(fd, 0x5425, (duration as usize).div_ceil(100)) }
}
#[no_mangle]
pub unsafe extern "C" fn tcflow(fd: c_int, a: c_int) -> c_int {
    ioctl(fd, 0x540a, a as usize)
}
#[no_mangle]
pub unsafe extern "C" fn tcflush(fd: c_int, q: c_int) -> c_int {
    ioctl(fd, 0x540b, q as usize)
}
#[no_mangle]
pub unsafe extern "C" fn tcgetsid(fd: c_int) -> c_int {
    let mut s: c_int = 0;
    if ioctl(fd, 0x5429, ptr::addr_of_mut!(s)) < 0 { -1 } else { s }
}
#[no_mangle]
pub unsafe extern "C" fn cfmakeraw(t: *mut u32) {
    *t &= !0o2753; // IGNBRK BRKINT PARMRK ISTRIP INLCR IGNCR ICRNL IXON
    *t.add(1) &= !1; // OPOST
    *t.add(2) = *t.add(2) & !0o460 | 0o60; // CSIZE PARENB, then CS8
    *t.add(3) &= !0o100113; // ECHO ECHONL ICANON ISIG IEXTEN
    let cc = t.cast::<u8>().add(17);
    *cc.add(6) = 1; // VMIN
    *cc.add(5) = 0; // VTIME
}
#[no_mangle]
pub unsafe extern "C" fn posix_openpt(flags: c_int) -> c_int {
    open(b"/dev/ptmx\0".as_ptr(), flags)
}
#[no_mangle]
pub unsafe extern "C" fn getpt() -> c_int {
    posix_openpt(2)
}
#[no_mangle]
pub unsafe extern "C" fn grantpt(fd: c_int) -> c_int {
    // devpts makes the terminal with the right owner; only check that fd is a master.
    let mut n: u32 = 0;
    if ioctl(fd, 0x8004_5430, ptr::addr_of_mut!(n)) == 0 {
        return 0;
    }
    if fl::errno::get() == ENOTTY {
        fl::errno::set(EINVAL);
    }
    -1
}
#[no_mangle]
pub unsafe extern "C" fn unlockpt(fd: c_int) -> c_int {
    let zero: c_int = 0;
    let r = ioctl(fd, 0x4004_5431, ptr::addr_of!(zero));
    if r < 0 && fl::errno::get() == ENOTTY {
        fl::errno::set(EINVAL);
    }
    r
}
#[no_mangle]
pub unsafe extern "C" fn ptsname_r(fd: c_int, b: *mut c_char, n: size_t) -> c_int {
    if b.is_null() {
        fl::errno::set(EINVAL);
        return EINVAL;
    }
    let mut num: u32 = 0;
    if ioctl(fd, 0x8004_5430, ptr::addr_of_mut!(num)) < 0 {
        return fl::errno::get();
    }
    let mut t = [0u8; 24];
    let len = snprintf(t.as_mut_ptr(), t.len(), b"/dev/pts/%u\0".as_ptr(), num) as usize;
    if len >= n {
        fl::errno::set(ERANGE);
        return ERANGE;
    }
    ptr::copy_nonoverlapping(t.as_ptr(), b, len + 1);
    0
}
static mut PTS: [u8; 24] = [0; 24];
#[no_mangle]
pub unsafe extern "C" fn ptsname(fd: c_int) -> *mut c_char {
    let b = ptr::addr_of_mut!(PTS).cast::<u8>();
    if ptsname_r(fd, b, 24) == 0 { b } else { ptr::null_mut() }
}
#[no_mangle]
pub unsafe extern "C" fn openpty(m: *mut c_int, s: *mut c_int, name: *mut c_char, t: *const c_void, w: *const c_void) -> c_int {
    let a = posix_openpt(2 | 0o400);
    if a < 0 {
        return -1;
    }
    let mut n = [0u8; 24];
    let b = if grantpt(a) < 0 || unlockpt(a) < 0 || ptsname_r(a, n.as_mut_ptr(), n.len()) != 0 { -1 } else { open(n.as_ptr(), 2 | 0o400) };
    if b < 0 {
        let e = fl::errno::get();
        close(a);
        return fail(e);
    }
    if !t.is_null() {
        tcsetattr(b, 2, t);
    }
    if !w.is_null() {
        ioctl(b, 0x5414, w);
    }
    if !name.is_null() {
        ptr::copy_nonoverlapping(n.as_ptr(), name, strlen(n.as_ptr()) + 1);
    }
    (*m, *s) = (a, b);
    0
}
#[no_mangle]
pub unsafe extern "C" fn login_tty(fd: c_int) -> c_int {
    setsid();
    if ioctl(fd, 0x540e, 0usize) < 0 {
        return -1;
    }
    for i in 0..3 {
        dup2(fd, i);
    }
    if fd > 2 {
        close(fd);
    }
    0
}
#[no_mangle]
pub unsafe extern "C" fn forkpty(m: *mut c_int, name: *mut c_char, t: *const c_void, w: *const c_void) -> c_int {
    let (mut a, mut b) = (0, 0);
    if openpty(&mut a, &mut b, name, t, w) < 0 {
        return -1;
    }
    match fork() {
        -1 => {
            close(a);
            close(b);
            -1
        }
        0 => {
            close(a);
            if login_tty(b) != 0 {
                _exit(1);
            }
            0
        }
        pid => {
            *m = a;
            close(b);
            pid
        }
    }
}
static mut CTERMID: [u8; 9] = *b"/dev/tty\0";
#[no_mangle]
pub unsafe extern "C" fn ctermid(s: *mut c_char) -> *mut c_char {
    let from = ptr::addr_of_mut!(CTERMID).cast::<u8>();
    if s.is_null() {
        return from;
    }
    ptr::copy_nonoverlapping(from, s, 9);
    s
}
#[no_mangle]
pub unsafe extern "C" fn daemon(nochdir: c_int, noclose: c_int) -> c_int {
    match fork() {
        -1 => return -1,
        0 => {}
        _ => _exit(0),
    }
    if setsid() < 0 {
        return -1;
    }
    if nochdir == 0 {
        chdir(b"/\0".as_ptr());
    }
    if noclose == 0 {
        let fd = open(b"/dev/null\0".as_ptr(), 2);
        if fd < 0 {
            return -1;
        }
        for i in 0..3 {
            dup2(fd, i);
        }
        if fd > 2 {
            close(fd);
        }
    }
    0
}

// --- argz and envz: strings one after another, each with its NUL -----------------------------------------

#[no_mangle]
pub unsafe extern "C" fn argz_count(z: *const c_char, n: size_t) -> size_t {
    core::slice::from_raw_parts(z, if z.is_null() { 0 } else { n }).iter().filter(|c| **c == 0).count()
}
#[no_mangle]
pub unsafe extern "C" fn argz_next(z: *const c_char, n: size_t, e: *const c_char) -> *mut c_char {
    let next = if e.is_null() { z } else { e.add(strlen(e) + 1) };
    if n > 0 && next < z.add(n) { next.cast_mut() } else { ptr::null_mut() }
}
#[no_mangle]
pub unsafe extern "C" fn argz_extract(z: *const c_char, n: size_t, argv: *mut *mut c_char) {
    let (mut e, mut i) = (argz_next(z, n, ptr::null()), 0);
    while !e.is_null() {
        *argv.add(i) = e;
        i += 1;
        e = argz_next(z, n, e);
    }
    *argv.add(i) = ptr::null_mut();
}
#[no_mangle]
pub unsafe extern "C" fn argz_stringify(z: *mut c_char, n: size_t, sep: c_int) {
    for i in 0..n.saturating_sub(1) {
        if *z.add(i) == 0 {
            *z.add(i) = sep as u8;
        }
    }
}
#[no_mangle]
pub unsafe extern "C" fn argz_append(z: *mut *mut c_char, n: *mut size_t, b: *const c_char, len: size_t) -> c_int {
    let p = realloc(*z, (*n + len).max(1));
    if p.is_null() {
        return ENOMEM;
    }
    ptr::copy_nonoverlapping(b, p.add(*n), len);
    *z = p;
    *n += len;
    0
}
#[no_mangle]
pub unsafe extern "C" fn argz_add(z: *mut *mut c_char, n: *mut size_t, s: *const c_char) -> c_int {
    argz_append(z, n, s, strlen(s) + 1)
}
#[no_mangle]
pub unsafe extern "C" fn argz_add_sep(z: *mut *mut c_char, n: *mut size_t, s: *const c_char, sep: c_int) -> c_int {
    let len = strlen(s) + 1;
    if len == 1 {
        return 0;
    }
    let start = *n;
    let e = argz_append(z, n, s, len);
    if e != 0 {
        return e;
    }
    // Separators end a string; several in a row count as one, and the end of `s` as another.
    let mut to = start;
    for i in start..*n - 1 {
        let c = *(*z).add(i);
        if c != sep as u8 {
            *(*z).add(to) = c;
            to += 1;
        } else if to > 0 && *(*z).add(to - 1) != 0 {
            *(*z).add(to) = 0;
            to += 1;
        }
    }
    *(*z).add(to) = 0;
    to += 1;
    *n = to;
    0
}
#[no_mangle]
pub unsafe extern "C" fn argz_create_sep(s: *const c_char, sep: c_int, z: *mut *mut c_char, n: *mut size_t) -> c_int {
    (*z, *n) = (ptr::null_mut(), 0);
    let e = argz_add_sep(z, n, s, sep);
    if *n == 0 {
        free(*z);
        *z = ptr::null_mut();
    }
    e
}
#[no_mangle]
pub unsafe extern "C" fn argz_create(argv: *const *const c_char, z: *mut *mut c_char, n: *mut size_t) -> c_int {
    (*z, *n) = (ptr::null_mut(), 0);
    let mut i = 0;
    while !(*argv.add(i)).is_null() {
        if argz_add(z, n, *argv.add(i)) != 0 {
            free(*z);
            (*z, *n) = (ptr::null_mut(), 0);
            return ENOMEM;
        }
        i += 1;
    }
    0
}
#[no_mangle]
pub unsafe extern "C" fn argz_delete(z: *mut *mut c_char, n: *mut size_t, e: *mut c_char) {
    if e.is_null() {
        return;
    }
    let len = strlen(e) + 1;
    *n -= len;
    memmove(e.cast(), e.add(len).cast(), *n - e.offset_from(*z) as usize);
    if *n == 0 {
        free(*z);
        *z = ptr::null_mut();
    }
}
#[no_mangle]
pub unsafe extern "C" fn argz_insert(z: *mut *mut c_char, n: *mut size_t, before: *mut c_char, s: *const c_char) -> c_int {
    if before.is_null() {
        return argz_add(z, n, s);
    }
    if before < *z || before >= (*z).add(*n) {
        return EINVAL;
    }
    let mut at = before.offset_from(*z) as usize;
    while at > 0 && *(*z).add(at - 1) != 0 {
        at -= 1;
    }
    let len = strlen(s) + 1;
    let p = realloc(*z, *n + len);
    if p.is_null() {
        return ENOMEM;
    }
    memmove(p.add(at + len).cast(), p.add(at).cast(), *n - at);
    ptr::copy_nonoverlapping(s, p.add(at), len);
    *z = p;
    *n += len;
    0
}
#[no_mangle]
pub unsafe extern "C" fn argz_replace(z: *mut *mut c_char, n: *mut size_t, s: *const c_char, with: *const c_char, count: *mut u32) -> c_int {
    if s.is_null() || *s == 0 {
        return 0;
    }
    let (from, to) = (bytes(s), bytes(with));
    let old = core::slice::from_raw_parts(*z, if (*z).is_null() { 0 } else { *n });
    let mut out = alloc::vec::Vec::with_capacity(*n);
    let mut i = 0;
    let (mut hits, mut counted) = (0, false); // strings changed, and whether this one is counted
    while i < old.len() {
        if old[i..].starts_with(from) {
            out.extend_from_slice(to);
            i += from.len();
            hits += u32::from(!counted);
            counted = true;
        } else {
            counted &= old[i] != 0;
            out.push(old[i]);
            i += 1;
        }
    }
    if hits > 0 {
        let p = malloc(out.len().max(1));
        if p.is_null() {
            return ENOMEM;
        }
        ptr::copy_nonoverlapping(out.as_ptr(), p, out.len());
        free(*z);
        (*z, *n) = (p, out.len());
        if !count.is_null() {
            *count += hits;
        }
    }
    0
}
#[no_mangle]
pub unsafe extern "C" fn envz_entry(z: *const c_char, n: size_t, name: *const c_char) -> *mut c_char {
    let name = bytes(name).split(|c| *c == b'=').next().unwrap_or(b"");
    let mut e = argz_next(z, n, ptr::null());
    while !e.is_null() {
        if bytes(e).split(|c| *c == b'=').next() == Some(name) {
            return e;
        }
        e = argz_next(z, n, e);
    }
    e
}
#[no_mangle]
pub unsafe extern "C" fn envz_get(z: *const c_char, n: size_t, name: *const c_char) -> *mut c_char {
    let e = envz_entry(z, n, name);
    if e.is_null() {
        return e;
    }
    bytes(e).iter().position(|c| *c == b'=').map_or(ptr::null_mut(), |i| e.add(i + 1))
}
#[no_mangle]
pub unsafe extern "C" fn envz_remove(z: *mut *mut c_char, n: *mut size_t, name: *const c_char) {
    argz_delete(z, n, envz_entry(*z, *n, name));
}
#[no_mangle]
pub unsafe extern "C" fn envz_add(z: *mut *mut c_char, n: *mut size_t, name: *const c_char, value: *const c_char) -> c_int {
    envz_remove(z, n, name);
    if value.is_null() {
        return argz_add(z, n, name);
    }
    let mut e = bytes(name).to_vec();
    e.push(b'=');
    e.extend_from_slice(bytes(value));
    e.push(0);
    argz_append(z, n, e.as_ptr(), e.len())
}
#[no_mangle]
pub unsafe extern "C" fn envz_merge(z: *mut *mut c_char, n: *mut size_t, z2: *const c_char, n2: size_t, over: c_int) -> c_int {
    let mut e = argz_next(z2, n2, ptr::null());
    while !e.is_null() {
        let old = envz_entry(*z, *n, e);
        if old.is_null() || over != 0 {
            argz_delete(z, n, old);
            let r = argz_add(z, n, e);
            if r != 0 {
                return r;
            }
        }
        e = argz_next(z2, n2, e);
    }
    0
}
#[no_mangle]
pub unsafe extern "C" fn envz_strip(z: *mut *mut c_char, n: *mut size_t) {
    let mut e = argz_next(*z, *n, ptr::null());
    while !e.is_null() {
        if bytes(e).contains(&b'=') {
            e = argz_next(*z, *n, e);
        } else {
            let at = e.offset_from(*z) as usize;
            argz_delete(z, n, e);
            e = if at < *n { (*z).add(at) } else { ptr::null_mut() };
        }
    }
}

// --- signals, the older ways ---------------------------------------------------------------------------------

const SIG_ERR: usize = usize::MAX;
const SIG_HOLD: usize = 2;
const SA_RESTART: c_int = 0x1000_0000;
const SA_NODEFER: c_int = 0x4000_0000;
const SA_RESETHAND: c_int = 0x8000_0000u32 as c_int;

fn valid(sig: c_int) -> bool {
    (1..=64).contains(&sig)
}
fn only(sig: c_int) -> SigSet {
    let mut s = SigSet([0; 16]);
    s.0[0] = 1 << (sig - 1);
    s
}
unsafe fn install(sig: c_int, handler: usize, flags: c_int, mask: SigSet) -> usize {
    if handler == SIG_ERR || !valid(sig) {
        fl::errno::set(EINVAL);
        return SIG_ERR;
    }
    let new = SigAction { handler, mask, flags, restorer: 0 };
    let mut old = new;
    if sigaction(sig, &new, &mut old) < 0 { SIG_ERR } else { old.handler }
}
#[no_mangle]
pub unsafe extern "C" fn bsd_signal(sig: c_int, h: usize) -> usize {
    if !valid(sig) {
        return install(sig, h, 0, SigSet([0; 16]));
    }
    install(sig, h, SA_RESTART, only(sig))
}
#[no_mangle]
pub unsafe extern "C" fn ssignal(sig: c_int, h: usize) -> usize {
    bsd_signal(sig, h)
}
#[no_mangle]
pub unsafe extern "C" fn sysv_signal(sig: c_int, h: usize) -> usize {
    install(sig, h, SA_NODEFER | SA_RESETHAND, SigSet([0; 16]))
}
#[no_mangle]
pub unsafe extern "C" fn gsignal(sig: c_int) -> c_int {
    raise(sig)
}
unsafe fn change(how: c_int, sig: c_int) -> c_int {
    if !valid(sig) {
        return fail(EINVAL);
    }
    sigprocmask(how, &only(sig), ptr::null_mut())
}
#[no_mangle]
pub unsafe extern "C" fn sighold(sig: c_int) -> c_int {
    change(0, sig)
}
#[no_mangle]
pub unsafe extern "C" fn sigrelse(sig: c_int) -> c_int {
    change(1, sig)
}
#[no_mangle]
pub unsafe extern "C" fn sigignore(sig: c_int) -> c_int {
    if install(sig, 1, 0, SigSet([0; 16])) == SIG_ERR { -1 } else { 0 }
}
#[no_mangle]
pub unsafe extern "C" fn sigset(sig: c_int, h: usize) -> usize {
    if h == SIG_ERR || !valid(sig) {
        fl::errno::set(EINVAL);
        return SIG_ERR;
    }
    let mut mask = SigSet([0; 16]);
    if sigprocmask(if h == SIG_HOLD { 0 } else { 1 }, &only(sig), &mut mask) < 0 {
        return SIG_ERR;
    }
    let mut old = SigAction { handler: h, mask: SigSet([0; 16]), flags: 0, restorer: 0 };
    let new = old;
    if sigaction(sig, if h == SIG_HOLD { ptr::null() } else { &new }, &mut old) < 0 {
        return SIG_ERR;
    }
    if mask.0[0] >> (sig - 1) & 1 == 1 { SIG_HOLD } else { old.handler }
}
/// The low 32 signals as a mask, for the BSD functions.
unsafe fn bsd_mask(how: c_int, m: c_int) -> c_int {
    let (mut new, mut old) = (SigSet([0; 16]), SigSet([0; 16]));
    new.0[0] = u64::from(m as u32);
    sigprocmask(how, &new, &mut old);
    old.0[0] as c_int
}
#[no_mangle]
pub unsafe extern "C" fn sigblock(m: c_int) -> c_int {
    bsd_mask(0, m)
}
#[no_mangle]
pub unsafe extern "C" fn sigsetmask(m: c_int) -> c_int {
    bsd_mask(2, m)
}
#[no_mangle]
pub unsafe extern "C" fn siggetmask() -> c_int {
    bsd_mask(0, 0)
}
/// X/Open's sigpause: wait with `sig` let through.
#[no_mangle]
pub unsafe extern "C" fn __xpg_sigpause(sig: c_int) -> c_int {
    if !valid(sig) {
        return fail(EINVAL);
    }
    let mut s = SigSet([0; 16]);
    sigprocmask(0, ptr::null(), &mut s);
    s.0[0] &= !(1 << (sig - 1));
    sigsuspend(&s)
}
/// BSD's sigpause: wait with this mask.
#[no_mangle]
pub unsafe extern "C" fn sigpause(mask: c_int) -> c_int {
    let mut s = SigSet([0; 16]);
    s.0[0] = u64::from(mask as u32);
    sigsuspend(&s)
}

// --- numbers and text -------------------------------------------------------------------------------------------

const BASE64: &[u8; 64] = b"./0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
#[no_mangle]
pub unsafe extern "C" fn a64l(s: *const c_char) -> c_long {
    let mut r = 0u32;
    for (i, c) in bytes(s).iter().take(6).enumerate() {
        let Some(v) = BASE64.iter().position(|b| b == c) else { break };
        r |= (v as u32) << (6 * i);
    }
    c_long::from(r)
}
#[no_mangle]
pub unsafe extern "C" fn l64a(n: c_long) -> *mut c_char {
    static mut OUT: [u8; 7] = [0; 7];
    let out = ptr::addr_of_mut!(OUT).cast::<u8>();
    let (mut m, mut i) = (n as u32, 0);
    while m != 0 {
        *out.add(i) = BASE64[(m & 63) as usize];
        m >>= 6;
        i += 1;
    }
    *out.add(i) = 0;
    out
}
#[no_mangle]
pub unsafe extern "C" fn memfrob(s: *mut u8, n: size_t) -> *mut u8 {
    for i in 0..n {
        *s.add(i) ^= 42;
    }
    s
}
#[no_mangle]
pub unsafe extern "C" fn strfry(s: *mut c_char) -> *mut c_char {
    let n = strlen(s);
    let mut seed = 0u64;
    sc3(318, ptr::addr_of_mut!(seed) as usize, 8, 0);
    for i in (1..n).rev() {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ptr::swap(s.add(i), s.add((seed >> 33) as usize % (i + 1)));
    }
    s
}
#[no_mangle]
pub unsafe extern "C" fn getsubopt(opt: *mut *mut c_char, tokens: *const *const c_char, value: *mut *mut c_char) -> c_int {
    let start = *opt;
    if *start == 0 {
        return -1;
    }
    let text = bytes(start);
    let end = text.iter().position(|c| *c == b',').unwrap_or(text.len());
    let eq = text[..end].iter().position(|c| *c == b'=');
    let name = eq.unwrap_or(end);
    *opt = start.add(if *start.add(end) == 0 { end } else { end + 1 });
    let mut i = 0;
    while !(*tokens.add(i)).is_null() {
        let t = *tokens.add(i);
        if strncmp(start, t, name) == 0 && *t.add(name) == 0 {
            *value = eq.map_or(ptr::null_mut(), |e| start.add(e + 1));
            *start.add(end) = 0;
            return i as c_int;
        }
        i += 1;
    }
    *value = start;
    *start.add(end) = 0;
    -1
}
#[no_mangle]
pub unsafe extern "C" fn rpmatch(s: *const c_char) -> c_int {
    match *s {
        b'y' | b'Y' => 1,
        b'n' | b'N' => 0,
        _ => -1,
    }
}
#[no_mangle]
pub extern "C" fn htonl(x: u32) -> u32 {
    x.to_be()
}
#[no_mangle]
pub extern "C" fn ntohl(x: u32) -> u32 {
    x.to_be()
}
#[no_mangle]
pub extern "C" fn htons(x: u16) -> u16 {
    x.to_be()
}
#[no_mangle]
pub extern "C" fn ntohs(x: u16) -> u16 {
    x.to_be()
}
/// The network and host parts of an old class A, B or C address.
fn class_mask(a: u32) -> (u32, u32) {
    match a >> 24 {
        0..=127 => (24, 0x00ff_ffff),
        128..=191 => (16, 0xffff),
        _ => (8, 0xff),
    }
}
#[no_mangle]
pub extern "C" fn inet_lnaof(a: u32) -> u32 {
    let a = u32::from_be(a);
    a & class_mask(a).1
}
#[no_mangle]
pub extern "C" fn inet_netof(a: u32) -> u32 {
    let a = u32::from_be(a);
    a >> class_mask(a).0
}
#[no_mangle]
pub extern "C" fn inet_makeaddr(net: u32, host: u32) -> u32 {
    let a = match net {
        0..=127 => net << 24 | host & 0x00ff_ffff,
        128..=65535 => net << 16 | host & 0xffff,
        65536..=0xff_ffff => net << 8 | host & 0xff,
        _ => net | host,
    };
    a.to_be()
}

// --- processes, ids and limits ------------------------------------------------------------------------------------

#[no_mangle]
pub unsafe extern "C" fn seteuid(u: u32) -> c_int {
    if u == u32::MAX { fail(EINVAL) } else { ret_i(sc3(117, usize::MAX, u as usize, usize::MAX)) }
}
#[no_mangle]
pub unsafe extern "C" fn setegid(g: u32) -> c_int {
    if g == u32::MAX { fail(EINVAL) } else { ret_i(sc3(119, usize::MAX, g as usize, usize::MAX)) }
}
#[no_mangle]
pub unsafe extern "C" fn setpgrp() -> c_int {
    ret_i(sc2(109, 0, 0))
}
#[no_mangle]
pub unsafe extern "C" fn getdtablesize() -> c_int {
    let mut l = [0u64; 2];
    if ret_i(sc2(97, 7, l.as_mut_ptr() as usize)) < 0 { 256 } else { l[0].min(c_int::MAX as u64) as c_int }
}
#[no_mangle]
pub unsafe extern "C" fn getdomainname(b: *mut c_char, n: size_t) -> c_int {
    let mut u = [0u8; 65 * 6];
    if ret_i(sc1(63, u.as_mut_ptr() as usize)) < 0 {
        return -1;
    }
    let d = u.as_ptr().add(65 * 5);
    ptr::copy_nonoverlapping(d, b, (strlen(d) + 1).min(n));
    0
}
#[no_mangle]
pub unsafe extern "C" fn setdomainname(b: *const c_char, n: size_t) -> c_int {
    ret_i(sc2(171, b as usize, n))
}
/// Where the data segment ends, once brk or sbrk was called
#[no_mangle]
pub static mut __curbrk: P = ptr::null_mut();
#[no_mangle]
pub unsafe extern "C" fn brk(a: P) -> c_int {
    let now = sc1(12, a as usize) as usize;
    __curbrk = now as P;
    if now >= a as usize { 0 } else { fail(ENOMEM) }
}
#[no_mangle]
pub unsafe extern "C" fn sbrk(n: isize) -> P {
    let now = sc1(12, 0) as usize;
    __curbrk = now.wrapping_add_signed(n) as P;
    if n != 0 && sc1(12, now.wrapping_add_signed(n)) as usize != now.wrapping_add_signed(n) {
        __curbrk = now as P;
        fl::errno::set(ENOMEM);
        return usize::MAX as P;
    }
    now as P
}
#[no_mangle]
pub unsafe extern "C" fn ualarm(us: u32, again: u32) -> u32 {
    let new = [0i64, i64::from(again), 0, i64::from(us)];
    let mut old = [0i64; 4];
    if ret_i(sc3(38, 0, new.as_ptr() as usize, old.as_mut_ptr() as usize)) < 0 {
        return u32::MAX;
    }
    (old[2] * 1_000_000 + old[3]) as u32
}
#[no_mangle]
pub unsafe extern "C" fn ulimit(cmd: c_int, mut args: ...) -> c_long {
    let mut l = [0u64; 2];
    match cmd {
        1 => {
            // UL_GETFSIZE, in blocks of 512 bytes
            if ret_i(sc2(97, 1, l.as_mut_ptr() as usize)) < 0 {
                return -1;
            }
            if l[0] == u64::MAX { c_long::MAX } else { (l[0] / 512) as c_long }
        }
        2 => {
            let n = extra(&mut args).int() as c_long;
            let v = if n as u64 > u64::MAX / 512 { u64::MAX } else { n as u64 * 512 };
            l = [v, v];
            if ret_i(sc2(160, 1, l.as_ptr() as usize)) < 0 { -1 } else { n }
        }
        4 => c_long::from(getdtablesize()),
        _ => c_long::from(fail(EINVAL)),
    }
}
#[no_mangle]
pub unsafe extern "C" fn getlogin_r(b: *mut c_char, n: size_t) -> c_int {
    // Flint keeps no login records: the user this process belongs to.
    let p = getpwuid(getuid());
    if p.is_null() {
        fl::errno::set(6);
        return 6;
    }
    let len = strlen(*p) + 1;
    if len > n {
        fl::errno::set(ERANGE);
        return ERANGE;
    }
    ptr::copy_nonoverlapping(*p, b, len);
    0
}
#[no_mangle]
pub unsafe extern "C" fn getlogin() -> *mut c_char {
    static mut NAME: [u8; 33] = [0; 33];
    let b = ptr::addr_of_mut!(NAME).cast::<u8>();
    if getlogin_r(b, 33) == 0 { b } else { ptr::null_mut() }
}
#[no_mangle]
pub unsafe extern "C" fn cuserid(s: *mut c_char) -> *mut c_char {
    static mut NAME: [u8; 9] = [0; 9];
    let b = if s.is_null() { ptr::addr_of_mut!(NAME).cast::<u8>() } else { s };
    let p = getpwuid(fl::process::geteuid());
    *b = 0;
    if p.is_null() {
        return if s.is_null() { ptr::null_mut() } else { s };
    }
    let n = strlen(*p).min(8);
    ptr::copy_nonoverlapping(*p, b, n);
    *b.add(n) = 0;
    b
}
#[no_mangle]
pub unsafe extern "C" fn group_member(g: u32) -> c_int {
    let n = ret_i(sc2(115, 0, 0));
    let mut v = alloc::vec![0u32; n.max(0) as usize];
    let n = ret_i(sc2(115, v.len(), v.as_mut_ptr() as usize));
    c_int::from(v[..n.max(0) as usize].contains(&g))
}

// --- files ---------------------------------------------------------------------------------------------------------

#[no_mangle]
pub unsafe extern "C" fn canonicalize_file_name(p: *const c_char) -> *mut c_char {
    realpath(p, ptr::null_mut())
}
#[no_mangle]
pub unsafe extern "C" fn mkfifoat(d: c_int, p: *const c_char, mode: u32) -> c_int {
    ret_i(sc4(259, d as usize, p as usize, (mode | 0o10000) as usize, 0))
}
#[no_mangle]
pub unsafe extern "C" fn getdents64(fd: c_int, b: P, n: size_t) -> isize {
    ret(sc3(217, fd as usize, b as usize, n.min(c_int::MAX as usize)))
}
#[no_mangle]
pub unsafe extern "C" fn getdirentries(fd: c_int, b: P, n: size_t, base: *mut i64) -> isize {
    let at = ret(sc3(8, fd as usize, 0, 1));
    let r = getdents64(fd, b, n);
    if r >= 0 {
        *base = at as i64;
    }
    r
}
#[no_mangle]
pub unsafe extern "C" fn preadv2(fd: c_int, v: *const c_void, n: c_int, off: i64, flags: c_int) -> isize {
    ret(crate::fl::sys::cp6(327, fd as usize, v as usize, n as usize, off as usize, 0, flags as usize))
}
#[no_mangle]
pub unsafe extern "C" fn pwritev2(fd: c_int, v: *const c_void, n: c_int, off: i64, flags: c_int) -> isize {
    ret(crate::fl::sys::cp6(328, fd as usize, v as usize, n as usize, off as usize, 0, flags as usize))
}
#[no_mangle]
pub unsafe extern "C" fn closefrom(low: c_int) {
    sc3(436, low.max(0) as usize, u32::MAX as usize, 0);
}
#[no_mangle]
pub unsafe extern "C" fn execveat(d: c_int, p: *const c_char, argv: *const *const c_char, envp: *const *const c_char, flags: c_int) -> c_int {
    ret_i(sc5(322, d as usize, p as usize, argv as usize, envp as usize, flags as usize))
}
#[no_mangle]
pub unsafe extern "C" fn isfdtype(fd: c_int, kind: c_int) -> c_int {
    let mut st = [0u64; 18];
    // Like glibc's, this leaves errno alone.
    if sc2(5, fd as usize, st.as_mut_ptr() as usize) != 0 {
        return -1;
    }
    c_int::from(st[3] as u32 & 0o170000 == kind as u32)
}
#[no_mangle]
pub unsafe extern "C" fn sockatmark(fd: c_int) -> c_int {
    let mut v: c_int = 0;
    if ioctl(fd, 0x8905, ptr::addr_of_mut!(v)) < 0 { -1 } else { v }
}
#[no_mangle]
pub unsafe extern "C" fn arch_prctl(code: c_int, a: usize) -> c_int {
    ret_i(sc2(158, code as usize, a))
}
#[no_mangle]
pub unsafe extern "C" fn tgkill(g: c_int, t: c_int, sig: c_int) -> c_int {
    ret_i(sc3(234, g as usize, t as usize, sig as usize))
}
#[no_mangle]
pub unsafe extern "C" fn remap_file_pages(a: P, n: size_t, prot: c_int, off: size_t, flags: c_int) -> c_int {
    ret_i(sc5(216, a as usize, n, prot as usize, off, flags as usize))
}
#[no_mangle]
pub unsafe extern "C" fn modify_ldt(f: c_int, p: P, n: u64) -> c_int {
    ret_i(sc3(154, f as usize, p as usize, n as usize))
}
#[no_mangle]
pub unsafe extern "C" fn process_madvise(fd: c_int, v: *const c_void, n: size_t, advice: c_int, flags: u32) -> isize {
    ret(sc5(440, fd as usize, v as usize, n, advice as usize, flags as usize))
}
#[no_mangle]
pub unsafe extern "C" fn process_mrelease(fd: c_int, flags: u32) -> c_int {
    ret_i(sc2(448, fd as usize, flags as usize))
}
#[no_mangle]
pub unsafe extern "C" fn fsopen(fs: *const c_char, flags: u32) -> c_int {
    ret_i(sc2(430, fs as usize, flags as usize))
}
#[no_mangle]
pub unsafe extern "C" fn fsconfig(fd: c_int, cmd: u32, key: *const c_char, value: *const c_void, aux: c_int) -> c_int {
    ret_i(sc5(431, fd as usize, cmd as usize, key as usize, value as usize, aux as usize))
}
#[no_mangle]
pub unsafe extern "C" fn fsmount(fd: c_int, flags: u32, attr: u32) -> c_int {
    ret_i(sc3(432, fd as usize, flags as usize, attr as usize))
}
#[no_mangle]
pub unsafe extern "C" fn fspick(d: c_int, p: *const c_char, flags: u32) -> c_int {
    ret_i(sc3(433, d as usize, p as usize, flags as usize))
}
#[no_mangle]
pub unsafe extern "C" fn pkey_alloc(flags: u32, rights: u32) -> c_int {
    ret_i(sc2(330, flags as usize, rights as usize))
}
#[no_mangle]
pub unsafe extern "C" fn pkey_free(k: c_int) -> c_int {
    ret_i(sc1(331, k as usize))
}
#[no_mangle]
pub unsafe extern "C" fn pkey_mprotect(a: P, n: size_t, prot: c_int, k: c_int) -> c_int {
    ret_i(sc4(329, a as usize, n, prot as usize, k as usize))
}
#[no_mangle]
pub unsafe extern "C" fn ntp_adjtime(t: P) -> c_int {
    ret_i(sc1(159, t as usize))
}
#[no_mangle]
pub unsafe extern "C" fn adjtime(delta: *const [i64; 2], old: *mut [i64; 2]) -> c_int {
    // struct timex: modes at 0, offset at 8
    let mut t = [0u64; 26];
    if delta.is_null() {
        t[0] = 0xa001; // ADJ_OFFSET_SS_READ
    } else {
        let us = i128::from((*delta)[0]) * 1_000_000 + i128::from((*delta)[1]);
        if us.abs() > i128::from(i32::MAX - 2) {
            return fail(EINVAL);
        }
        t[0] = 0x8001; // ADJ_OFFSET_SINGLESHOT
        t[1] = us as i64 as u64;
    }
    if ntp_adjtime(t.as_mut_ptr().cast()) < 0 {
        return -1;
    }
    if !old.is_null() {
        let us = t[1] as i64;
        *old = [us / 1_000_000, us % 1_000_000];
    }
    0
}
#[no_mangle]
pub unsafe extern "C" fn tempnam(dir: *const c_char, prefix: *const c_char) -> *mut c_char {
    let usable = |d: *const c_char| !d.is_null() && *d != 0 && is_directory(d);
    let e = fl::errno::get();
    let env = getenv(b"TMPDIR\0".as_ptr());
    let dir = [env.cast_const(), dir, b"/tmp\0".as_ptr()].into_iter().find(|d| usable(*d)).unwrap_or(b"/tmp\0".as_ptr());
    fl::errno::set(e);
    let prefix = if prefix.is_null() { &b"file"[..] } else { &bytes(prefix)[..strlen(prefix).min(5)] };
    let mut name = bytes(dir).to_vec();
    while name.last() == Some(&b'/') {
        name.pop();
    }
    name.push(b'/');
    name.extend_from_slice(prefix);
    unused_name(&mut name).map_or(ptr::null_mut(), |()| strdup(name.as_ptr()))
}
unsafe fn is_directory(p: *const c_char) -> bool {
    let mut st = [0u64; 18];
    sc2(4, p as usize, st.as_mut_ptr() as usize) == 0 && st[3] as u32 & 0o170000 == 0o040000
}
/// Add six random characters and a NUL so that no such file exists.
unsafe fn unused_name(name: &mut alloc::vec::Vec<u8>) -> Option<()> {
    let len = name.len();
    for _ in 0..1000 {
        let mut r = [0u8; 6];
        sc3(318, r.as_mut_ptr() as usize, 6, 0);
        name.truncate(len);
        name.extend(r.iter().map(|b| BASE64[2 + usize::from(*b) % 62]));
        name.push(0);
        let mut st = [0u64; 18];
        if sc2(6, name.as_ptr() as usize, st.as_mut_ptr() as usize) as isize == -2 {
            return Some(());
        }
    }
    fl::errno::set(17);
    None
}
#[no_mangle]
pub unsafe extern "C" fn tmpnam_r(b: *mut c_char) -> *mut c_char {
    if b.is_null() {
        return b;
    }
    let mut n = b"/tmp/file".to_vec();
    if unused_name(&mut n).is_none() {
        return ptr::null_mut();
    }
    ptr::copy_nonoverlapping(n.as_ptr(), b, n.len());
    b
}
#[no_mangle]
pub unsafe extern "C" fn tmpnam(b: *mut c_char) -> *mut c_char {
    static mut NAME: [u8; 20] = [0; 20];
    tmpnam_r(if b.is_null() { ptr::addr_of_mut!(NAME).cast() } else { b })
}
#[no_mangle]
pub unsafe extern "C" fn psiginfo(info: *const c_int, s: *const c_char) {
    let sig = *info;
    if !s.is_null() && *s != 0 {
        fprintf(stderr, b"%s: \0".as_ptr(), s);
    }
    let name = strsignal(sig);
    let pid = *info.add(4);
    if strcmp(name, b"\0".as_ptr()) == 0 {
        fprintf(stderr, b"Unknown signal %d\n\0".as_ptr(), sig);
    } else {
        fprintf(stderr, b"%s (%d %d %d)\n\0".as_ptr(), name, *info.add(2), pid, *info.add(5));
    }
}
