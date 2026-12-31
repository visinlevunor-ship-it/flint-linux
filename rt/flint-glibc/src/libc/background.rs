//! Work done behind the program's back: POSIX asynchronous I/O and getaddrinfo_a. Requests wait
//! in one queue; up to 16 threads take them, those for one file strictly in order.

use super::more::{SigEvent, Ts};
use crate::fl;
use crate::fl::sys::{ret, sc2, sc3, sc4, sc5};
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::ffi::c_void;
use core::ptr;
use core::sync::atomic::{AtomicI32, AtomicU32, AtomicUsize, Ordering::SeqCst};

type c_int = i32;
type size_t = usize;
type P = *mut c_void;

const EINTR: c_int = 4;
const EAGAIN: c_int = 11;
const EINVAL: c_int = 22;
const EINPROGRESS: c_int = 115;
const ECANCELED: c_int = 125;

extern "C" {
    fn pthread_create(t: *mut u64, a: *const c_void, f: extern "C" fn(P) -> P, arg: P) -> c_int;
    fn pthread_detach(t: u64) -> c_int;
    fn getaddrinfo(n: *const u8, s: *const u8, h: *const c_void, r: *mut P) -> c_int;
}

/// glibc's struct aiocb.
#[repr(C)]
pub struct Aiocb {
    fd: c_int,
    opcode: c_int,
    prio: c_int,
    buf: P,
    n: size_t,
    event: SigEvent,
    next: P,
    abs_prio: c_int,
    policy: c_int,
    error: AtomicI32,
    result: isize,
    offset: i64,
    reserved: [u8; 32],
}
const _: () = assert!(size_of::<Aiocb>() == 168);
/// glibc's struct gaicb.
#[repr(C)]
pub struct Gaicb {
    name: *const u8,
    service: *const u8,
    request: *const c_void,
    result: P,
    error: AtomicI32,
    reserved: [c_int; 5],
}

#[derive(Clone, Copy, PartialEq)]
enum Job {
    Read(*mut Aiocb),
    Write(*mut Aiocb),
    Sync(*mut Aiocb, bool),
    Look(*mut Gaicb),
}
impl Job {
    /// Jobs with the same file wait for each other.
    unsafe fn file(self) -> Option<c_int> {
        match self {
            Job::Read(a) | Job::Write(a) | Job::Sync(a, _) => Some((*a).fd),
            Job::Look(_) => None,
        }
    }
    fn address(self) -> usize {
        match self {
            Job::Read(a) | Job::Write(a) | Job::Sync(a, _) => a as usize,
            Job::Look(g) => g as usize,
        }
    }
    unsafe fn finish(self, error: c_int, result: isize) {
        match self {
            Job::Read(a) | Job::Write(a) | Job::Sync(a, _) => {
                (*a).result = result;
                (*a).error.store(error, SeqCst);
            }
            Job::Look(g) => (*g).error.store(error, SeqCst),
        }
    }
}
/// The requests of one lio_listio or getaddrinfo_a call, and whom to tell when all are done.
struct Batch {
    left: AtomicUsize,
    event: Event,
}
/// What is left of a sigevent, safe to hand to another thread.
#[derive(Clone, Copy)]
struct Event {
    notify: c_int,
    signo: c_int,
    value: usize,
    function: usize,
}
impl Event {
    unsafe fn new(e: *const SigEvent) -> Event {
        if e.is_null() {
            return Event { notify: 1, signo: 0, value: 0, function: 0 };
        }
        Event { notify: (*e).notify, signo: (*e).signo, value: (*e).value, function: (*e).function }
    }
    unsafe fn tell(self) {
        match self.notify {
            0 if self.signo > 0 => {
                // siginfo: signal, errno, code (SI_ASYNCIO), then pid, uid and value
                let mut info = [0u8; 128];
                let pid = fl::sys::sc0(39) as i32;
                info[..4].copy_from_slice(&self.signo.to_ne_bytes());
                info[8..12].copy_from_slice(&(-4i32).to_ne_bytes());
                info[16..20].copy_from_slice(&pid.to_ne_bytes());
                info[20..24].copy_from_slice(&(fl::sys::sc0(102) as u32).to_ne_bytes());
                info[24..32].copy_from_slice(&self.value.to_ne_bytes());
                sc3(129, pid as usize, self.signo as usize, info.as_ptr() as usize);
            }
            2 => {
                let arg = alloc::boxed::Box::into_raw(alloc::boxed::Box::new((self.function, self.value)));
                let mut t = 0;
                if pthread_create(&mut t, ptr::null(), call, arg.cast()) == 0 {
                    pthread_detach(t);
                }
            }
            _ => {}
        }
    }
}
extern "C" fn call(p: P) -> P {
    // SAFETY: the pair `tell` made for this thread; the function is the program's.
    unsafe {
        let (f, v) = *alloc::boxed::Box::from_raw(p.cast::<(usize, usize)>());
        core::mem::transmute::<usize, extern "C" fn(usize)>(f)(v);
    }
    ptr::null_mut()
}

struct Request {
    job: Job,
    event: Event,
    batch: Option<Arc<Batch>>,
}
struct Queue {
    waiting: Vec<Request>,
    /// What each busy thread works on.
    running: Vec<Job>,
    threads: usize,
    idle: usize,
}
static LOCK: fl::lock::Lock = fl::lock::Lock::new();
static mut QUEUE: Queue = Queue { waiting: Vec::new(), running: Vec::new(), threads: 0, idle: 0 };
/// Counts up when something is queued, and when something is done.
static QUEUED: AtomicU32 = AtomicU32::new(0);
static DONE: AtomicU32 = AtomicU32::new(0);

/// Run with the queue locked.
unsafe fn queue<R>(f: impl FnOnce(&mut Queue) -> R) -> R {
    LOCK.lock();
    let r = f(&mut *ptr::addr_of_mut!(QUEUE));
    LOCK.unlock();
    r
}
/// Wait until `a` is no longer `v`: 0, or -ETIMEDOUT, -EINTR, ...
unsafe fn wait(a: &AtomicU32, v: u32, t: *const Ts) -> isize {
    crate::fl::sys::cp4(202, a.as_ptr() as usize, 128, v as usize, t as usize)
}
unsafe fn wake(a: &AtomicU32) {
    a.fetch_add(1, SeqCst);
    sc3(202, a.as_ptr() as usize, 129, i32::MAX as usize);
}

unsafe fn perform(j: Job) {
    let again = |f: &dyn Fn() -> isize| loop {
        let r = f();
        if r != -(EINTR as isize) {
            break r;
        }
    };
    let r = match j {
        Job::Read(a) => again(&|| sc4(17, (*a).fd as usize, (*a).buf as usize, (*a).n, (*a).offset as usize)),
        Job::Write(a) => again(&|| sc4(18, (*a).fd as usize, (*a).buf as usize, (*a).n, (*a).offset as usize)),
        Job::Sync(a, data) => again(&|| fl::sys::sc1(if data { 75 } else { 74 }, (*a).fd as usize)),
        Job::Look(g) => {
            let e = getaddrinfo((*g).name, (*g).service, (*g).request, &mut (*g).result);
            return j.finish(e, 0);
        }
    };
    // Pipes, sockets and terminals have no offset.
    let r = match j {
        Job::Read(a) if r == -29 => again(&|| sc3(0, (*a).fd as usize, (*a).buf as usize, (*a).n)),
        Job::Write(a) if r == -29 => again(&|| sc3(1, (*a).fd as usize, (*a).buf as usize, (*a).n)),
        _ => r,
    };
    if r < 0 { j.finish(-r as c_int, -1) } else { j.finish(0, r) }
}
unsafe fn completed(r: Request) {
    wake(&DONE);
    r.event.tell();
    if let Some(b) = r.batch {
        if b.left.fetch_sub(1, SeqCst) == 1 {
            b.event.tell();
        }
    }
}
extern "C" fn worker(_: P) -> P {
    // SAFETY: everything shared is behind the queue's lock; requests are the program's until done.
    unsafe {
        let all = u64::MAX;
        sc4(14, 0, ptr::addr_of!(all) as usize, 0, 8); // signals are for the program's threads
        loop {
            let seen = QUEUED.load(SeqCst);
            let next = queue(|q| {
                let i = (0..q.waiting.len()).find(|&i| {
                    let f = q.waiting[i].job.file();
                    f.is_none() || !q.running.iter().any(|r| r.file() == f)
                });
                let r = i.map(|i| q.waiting.remove(i));
                match &r {
                    Some(r) => q.running.push(r.job),
                    None => q.idle += 1,
                }
                r
            });
            let Some(r) = next else {
                let second = Ts { sec: 1, nsec: 0 };
                let w = wait(&QUEUED, seen, &second);
                let leave = queue(|q| {
                    q.idle -= 1;
                    let leave = w == -110 && q.waiting.is_empty();
                    q.threads -= usize::from(leave);
                    leave
                });
                if leave {
                    return ptr::null_mut();
                }
                continue;
            };
            perform(r.job);
            queue(|q| {
                if let Some(i) = q.running.iter().position(|j| j.address() == r.job.address()) {
                    q.running.swap_remove(i);
                }
            });
            // Another request for the same file may have been waiting for this one.
            wake(&QUEUED);
            completed(r);
        }
    }
}
/// Queue a request. False if there is no thread to do it.
unsafe fn submit(r: Request) -> bool {
    let start = queue(|q| {
        q.waiting.push(r);
        let start = q.idle < q.waiting.len() && q.threads < 16;
        q.threads += usize::from(start);
        start
    });
    wake(&QUEUED);
    if start {
        let mut t = 0;
        if pthread_create(&mut t, ptr::null(), worker, ptr::null_mut()) != 0 {
            return queue(|q| {
                q.threads -= 1;
                q.threads > 0
            });
        }
        pthread_detach(t);
    }
    true
}
/// Take back requests that have not started: how many, and whether some are under way.
unsafe fn cancel(which: &dyn Fn(Job) -> bool, code: c_int) -> (usize, bool) {
    let (gone, busy) = queue(|q| {
        let mut gone = Vec::new();
        let mut i = 0;
        while i < q.waiting.len() {
            if which(q.waiting[i].job) { gone.push(q.waiting.remove(i)) } else { i += 1 }
        }
        (gone, q.running.iter().any(|j| which(*j)))
    });
    let n = gone.len();
    for r in gone {
        r.job.finish(code, -1);
        completed(r);
    }
    (n, busy)
}
unsafe fn fail(e: c_int) -> c_int {
    fl::errno::set(e);
    -1
}
unsafe fn start(a: *mut Aiocb, job: Job, batch: Option<Arc<Batch>>) -> c_int {
    if !(0..=20).contains(&(*a).prio) {
        (*a).error.store(EINVAL, SeqCst);
        (*a).result = -1;
        return fail(EINVAL);
    }
    (*a).error.store(EINPROGRESS, SeqCst);
    let event = Event::new(&(*a).event);
    if submit(Request { job, event, batch }) { 0 } else { fail(EAGAIN) }
}
#[no_mangle]
pub unsafe extern "C" fn aio_read(a: *mut Aiocb) -> c_int {
    start(a, Job::Read(a), None)
}
#[no_mangle]
pub unsafe extern "C" fn aio_write(a: *mut Aiocb) -> c_int {
    start(a, Job::Write(a), None)
}
#[no_mangle]
pub unsafe extern "C" fn aio_fsync(op: c_int, a: *mut Aiocb) -> c_int {
    let data = op == 0o10000;
    if !data && op != 0o4010000 {
        return fail(EINVAL);
    }
    let flags = sc2(72, (*a).fd as usize, 3);
    if flags < 0 || flags & 3 == 0 {
        return fail(9);
    }
    start(a, Job::Sync(a, data), None)
}
#[no_mangle]
pub unsafe extern "C" fn aio_error(a: *const Aiocb) -> c_int {
    (*a).error.load(SeqCst)
}
#[no_mangle]
pub unsafe extern "C" fn aio_return(a: *mut Aiocb) -> isize {
    (*a).result
}
#[no_mangle]
pub unsafe extern "C" fn aio_cancel(fd: c_int, a: *mut Aiocb) -> c_int {
    if sc2(72, fd as usize, 3) < 0 {
        return fail(9);
    }
    if !a.is_null() && (*a).fd != fd {
        return fail(EINVAL);
    }
    let (n, busy) = cancel(&|j| j.file() == Some(fd) && (a.is_null() || j.address() == a as usize), ECANCELED);
    if busy { 1 } else if n > 0 { 0 } else { 2 }
}
/// Wait until one of `n` is done: `state` says whether an entry still runs (None: no entry).
unsafe fn suspend(n: usize, running: &dyn Fn(usize) -> Option<bool>, t: *const Ts) -> isize {
    let mut end = [0i64; 2];
    let clock = |t: &mut [i64; 2]| sc2(228, 1, t.as_mut_ptr() as usize);
    if !t.is_null() {
        clock(&mut end);
        end = [end[0] + (*t).sec, end[1] + (*t).nsec];
    }
    loop {
        let seen = DONE.load(SeqCst);
        let states: Vec<bool> = (0..n).filter_map(running).collect();
        if states.is_empty() || states.contains(&false) {
            return 0;
        }
        let left = if t.is_null() {
            None
        } else {
            let mut now = [0i64; 2];
            clock(&mut now);
            let ns = (i128::from(end[0]) - i128::from(now[0])) * 1_000_000_000 + i128::from(end[1] - now[1]);
            if ns <= 0 {
                return -110;
            }
            Some(Ts { sec: (ns / 1_000_000_000) as i64, nsec: (ns % 1_000_000_000) as i64 })
        };
        let r = wait(&DONE, seen, left.as_ref().map_or(ptr::null(), ptr::from_ref));
        if r == -(EINTR as isize) {
            return r;
        }
    }
}
#[no_mangle]
pub unsafe extern "C" fn aio_suspend(list: *const *const Aiocb, n: c_int, t: *const Ts) -> c_int {
    if n < 0 {
        return fail(EINVAL);
    }
    let running = |i: usize| {
        let a = *list.add(i);
        (!a.is_null()).then(|| (*a).error.load(SeqCst) == EINPROGRESS)
    };
    match suspend(n as usize, &running, t) {
        0 => 0,
        -110 => fail(EAGAIN),
        e => fail(-e as c_int),
    }
}
#[no_mangle]
pub unsafe extern "C" fn lio_listio(mode: c_int, list: *const *mut Aiocb, n: c_int, sig: *const SigEvent) -> c_int {
    if !(0..=1).contains(&mode) || n < 0 {
        return fail(EINVAL);
    }
    let all: Vec<*mut Aiocb> = (0..n as usize).map(|i| *list.add(i)).filter(|a| !a.is_null() && (**a).opcode != 2).collect();
    let event = Event::new(if mode == 0 { ptr::null() } else { sig });
    // One more than there are, so that it is not done before all are started.
    let batch = Arc::new(Batch { left: AtomicUsize::new(all.len() + 1), event });
    let mut bad = false;
    for &a in &all {
        let job = match (*a).opcode {
            0 => Job::Read(a),
            1 => Job::Write(a),
            _ => {
                (*a).error.store(EINVAL, SeqCst);
                (*a).result = -1;
                batch.left.fetch_sub(1, SeqCst);
                bad = true;
                continue;
            }
        };
        if start(a, job, Some(batch.clone())) != 0 {
            batch.left.fetch_sub(1, SeqCst);
            bad = true;
        }
    }
    if batch.left.fetch_sub(1, SeqCst) == 1 {
        batch.event.tell();
    }
    if mode == 0 {
        for &a in &all {
            let r = suspend(1, &|_| Some((*a).error.load(SeqCst) == EINPROGRESS), ptr::null());
            if r != 0 {
                return fail(-r as c_int);
            }
            bad |= (*a).error.load(SeqCst) != 0;
        }
    }
    if bad { fail(5) } else { 0 }
}
/// glibc's tuning knobs (threads and requests to expect) have nothing to tune here.
#[no_mangle]
pub extern "C" fn aio_init(_: *const c_void) {}

// --- getaddrinfo_a ---------------------------------------------------------------------------------

const EAI_INPROGRESS: c_int = -100;
const EAI_CANCELED: c_int = -101;
#[no_mangle]
pub unsafe extern "C" fn getaddrinfo_a(mode: c_int, list: *const *mut Gaicb, n: c_int, sig: *const SigEvent) -> c_int {
    if !(0..=1).contains(&mode) {
        fl::errno::set(EINVAL);
        return -11; // EAI_SYSTEM
    }
    let all: Vec<*mut Gaicb> = (0..n.max(0) as usize).map(|i| *list.add(i)).filter(|g| !g.is_null()).collect();
    let event = Event::new(if mode == 0 { ptr::null() } else { sig });
    let batch = Arc::new(Batch { left: AtomicUsize::new(all.len() + 1), event });
    for &g in &all {
        (*g).error.store(EAI_INPROGRESS, SeqCst);
        let none = Event::new(ptr::null());
        if !submit(Request { job: Job::Look(g), event: none, batch: Some(batch.clone()) }) {
            return -3; // EAI_AGAIN
        }
    }
    if batch.left.fetch_sub(1, SeqCst) == 1 {
        batch.event.tell();
    }
    if mode == 0 {
        for &g in &all {
            while suspend(1, &|_| Some((*g).error.load(SeqCst) == EAI_INPROGRESS), ptr::null()) != 0 {}
        }
    }
    0
}
#[no_mangle]
pub unsafe extern "C" fn gai_error(g: *const Gaicb) -> c_int {
    (*g).error.load(SeqCst)
}
#[no_mangle]
pub unsafe extern "C" fn gai_suspend(list: *const *const Gaicb, n: c_int, t: *const Ts) -> c_int {
    let running = |i: usize| {
        let g = *list.add(i);
        (!g.is_null()).then(|| (*g).error.load(SeqCst) == EAI_INPROGRESS)
    };
    let n = n.max(0) as usize;
    if (0..n).all(|i| running(i) != Some(true)) {
        return -103; // EAI_ALLDONE
    }
    match suspend(n, &running, t) {
        0 => 0,
        -110 => -3,
        _ => -104, // EAI_INTR
    }
}
#[no_mangle]
pub unsafe extern "C" fn gai_cancel(g: *mut Gaicb) -> c_int {
    let (n, busy) = cancel(&|j| if g.is_null() { matches!(j, Job::Look(_)) } else { j.address() == g as usize }, EAI_CANCELED);
    if busy { -102 } else if n > 0 { EAI_CANCELED } else { -103 }
}
#[no_mangle]
pub unsafe extern "C" fn mq_notify(q: c_int, e: *const SigEvent) -> c_int {
    if e.is_null() || (*e).notify != 2 {
        return fl::sys::ret_i(sc2(244, q as usize, e as usize));
    }
    // SIGEV_THREAD: the kernel sends 32 bytes of ours through a netlink socket when a message comes.
    let s = fl::sys::ret_i(sc3(41, 16, 0o2000003, 0));
    if s < 0 {
        return -1;
    }
    let cookie = alloc::boxed::Box::into_raw(alloc::boxed::Box::new((s, Event::new(e), [0u8; 32])));
    let mut k: SigEvent = ptr::read(e);
    k.signo = s;
    k.value = ptr::addr_of!((*cookie).2) as usize;
    let mut t = 0;
    if ret(sc2(244, q as usize, ptr::addr_of!(k) as usize)) < 0 || pthread_create(&mut t, (*e).attributes, notified, cookie.cast()) != 0 {
        fl::sys::sc1(3, s as usize);
        drop(alloc::boxed::Box::from_raw(cookie));
        return -1;
    }
    pthread_detach(t);
    0
}
extern "C" fn notified(p: P) -> P {
    // SAFETY: the cookie mq_notify made for this thread.
    unsafe {
        let (s, e, _) = *alloc::boxed::Box::from_raw(p.cast::<(c_int, Event, [u8; 32])>());
        let mut b = [0u8; 32];
        let n = loop {
            let n = sc5(45, s as usize, b.as_mut_ptr() as usize, 32, 0x100, 0);
            if n != -(EINTR as isize) {
                break n;
            }
        };
        fl::sys::sc1(3, s as usize);
        // The last byte: 1 for a message, 2 when the registration was taken back.
        if n == 32 && b[31] == 1 {
            core::mem::transmute::<usize, extern "C" fn(usize)>(e.function)(e.value);
        }
    }
    ptr::null_mut()
}
