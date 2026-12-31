//! libthread_db: how a debugger (gdb) sees the threads of another program. These functions run in
//! the debugger, which brings the ps_* functions to read the program with. The program keeps
//! `_thread_db_flint` up to date for them.

use crate::fl;
use crate::fl::tls::Thread;
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::ffi::c_void;
use core::mem::{offset_of, zeroed};
use core::ptr;

type c_int = i32;
type P = *mut c_void;

// --- in the program ---------------------------------------------------------------------------------------

const VERSION: [u8; 16] = *b"flint-glibc 1.2\0";
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Shared {
    version: [u8; 16],
    /// Every thread but the main one
    threads: *const usize,
    count: usize,
    main: usize,
    keys: usize,
    /// Which events the debugger wants of every thread, and the latest thread with one
    mask: [u32; 2],
    last_event: usize,
}
#[no_mangle]
pub static mut _thread_db_flint: Shared = Shared { version: VERSION, threads: ptr::null(), count: 0, main: 0, keys: 0, mask: [0; 2], last_event: 0 };
/// The debugger stops the program here when there is an event.
#[no_mangle]
#[inline(never)]
pub extern "C" fn __nptl_create_event() {
    core::hint::black_box(());
}
#[no_mangle]
#[inline(never)]
pub extern "C" fn __nptl_death_event() {
    core::hint::black_box(());
}
pub unsafe fn update(threads: &[usize]) {
    let s = &mut *ptr::addr_of_mut!(_thread_db_flint);
    (s.threads, s.count) = (threads.as_ptr(), threads.len());
    s.main = fl::tls::main_thread() as usize;
    s.keys = fl::thread::keys_table();
}
const CREATE: u32 = 8;
const DEATH: u32 = 9;
/// Thread `t` begins or ends: tell the debugger, if it asked `who` (or everybody) to.
pub unsafe fn event(who: *mut Thread, t: *mut Thread, what: u32) {
    let s = &mut *ptr::addr_of_mut!(_thread_db_flint);
    if !(*who).report_events || (s.mask[0] | (*who).event_mask[0]) >> (what - 1) & 1 == 0 {
        return;
    }
    (*t).event = (what, t as usize);
    (*t).next_event = s.last_event;
    s.last_event = t as usize;
    if what == CREATE { __nptl_create_event() } else { __nptl_death_event() }
}
pub unsafe fn created(t: *mut Thread) {
    event(fl::tls::current(), t, CREATE);
}
pub unsafe fn dying(t: *mut Thread) {
    event(t, t, DEATH);
}

// --- in the debugger ---------------------------------------------------------------------------------------------

/// td_err_e
const OK: c_int = 0;
const ERR: c_int = 1;
const NOTHR: c_int = 2;
const NOLWP: c_int = 4;
const BADTH: c_int = 6;
const BADTA: c_int = 8;
const BADKEY: c_int = 9;
const NOMSG: c_int = 10;
const NOLIBTHREAD: c_int = 12;
const NOCAPAB: c_int = 14;
const TLSDEFER: c_int = 21;
const WRONG_VERSION: c_int = 22;

/// td_thragent_t
pub struct Agent {
    ph: P,
    /// Where the program's _thread_db_flint is
    shared: usize,
    tools: Tools,
}
/// td_thrhandle_t
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Handle {
    agent: *mut Agent,
    /// The thread block; 0 for the main thread before there are any others
    unique: usize,
}
/// The functions of the debugger
#[derive(Clone, Copy)]
struct Tools {
    read: unsafe extern "C" fn(P, usize, P, usize) -> c_int,
    write: Option<unsafe extern "C" fn(P, usize, *const c_void, usize) -> c_int>,
    lookup: unsafe extern "C" fn(P, *const u8, *const u8, *mut usize) -> c_int,
    pid: Option<unsafe extern "C" fn(P) -> c_int>,
    regs: [Option<unsafe extern "C" fn(P, c_int, P) -> c_int>; 4],
}
extern "C" {
    fn dlsym(h: P, n: *const u8) -> P;
}
unsafe fn tools() -> Option<Tools> {
    let f = |n: &[u8]| dlsym(ptr::null_mut(), n.as_ptr());
    let maybe = |n: &[u8]| Some(f(n)).filter(|p| !p.is_null());
    Some(Tools {
        read: core::mem::transmute::<P, _>(maybe(b"ps_pdread\0")?),
        write: maybe(b"ps_pdwrite\0").map(|p| core::mem::transmute(p)),
        lookup: core::mem::transmute::<P, _>(maybe(b"ps_pglobal_lookup\0")?),
        pid: maybe(b"ps_getpid\0").map(|p| core::mem::transmute(p)),
        regs: [&b"ps_lgetregs\0"[..], b"ps_lsetregs\0", b"ps_lgetfpregs\0", b"ps_lsetfpregs\0"].map(|n| maybe(n).map(|p| core::mem::transmute(p))),
    })
}
impl Agent {
    unsafe fn get<T: Copy>(&self, at: usize) -> Option<T> {
        let mut v: T = zeroed();
        ((self.tools.read)(self.ph, at, ptr::addr_of_mut!(v).cast(), size_of::<T>()) == 0).then_some(v)
    }
    unsafe fn put<T: Copy>(&self, at: usize, v: T) -> c_int {
        match self.tools.write {
            Some(w) if w(self.ph, at, ptr::addr_of!(v).cast(), size_of::<T>()) == 0 => OK,
            _ => ERR,
        }
    }
    unsafe fn shared(&self) -> Option<Shared> {
        self.get(self.shared)
    }
    /// The main thread first
    unsafe fn threads(&self) -> Option<Vec<usize>> {
        let s = self.shared()?;
        let mut v = alloc::vec![s.main];
        for i in 0..s.count.min(1 << 20) {
            v.push(self.get(s.threads.add(i) as usize)?);
        }
        Some(v)
    }
}
unsafe fn agent<'a>(a: *const Agent) -> Result<&'a Agent, c_int> {
    a.as_ref().ok_or(BADTA)
}
/// The agent and the thread block of a handle
unsafe fn open<'a>(h: *const Handle) -> Result<(&'a Agent, usize), c_int> {
    let h = h.as_ref().ok_or(BADTH)?;
    let a = agent(h.agent)?;
    let t = if h.unique == 0 { a.shared().ok_or(ERR)?.main } else { h.unique };
    if t == 0 { Err(NOTHR) } else { Ok((a, t)) }
}
macro_rules! field {
    ($a:expr, $t:expr, $f:ident) => {
        $a.get::<_>($t + offset_of!(Thread, $f)).ok_or(ERR)
    };
}
fn answer(r: Result<(), c_int>) -> c_int {
    r.err().unwrap_or(OK)
}
unsafe fn tid(a: &Agent, t: usize) -> Result<c_int, c_int> {
    a.get::<i32>(t + offset_of!(Thread, tid)).ok_or(ERR)
}

#[no_mangle]
pub extern "C" fn td_init() -> c_int {
    OK
}
#[no_mangle]
pub extern "C" fn td_log() -> c_int {
    NOCAPAB
}
struct Names([*const u8; 4]);
// SAFETY: constants.
unsafe impl Sync for Names {}
/// The names that will be looked up in the program
#[no_mangle]
pub extern "C" fn td_symbol_list() -> *const *const u8 {
    static NAMES: Names = Names([b"_thread_db_flint\0".as_ptr(), b"__nptl_create_event\0".as_ptr(), b"__nptl_death_event\0".as_ptr(), ptr::null()]);
    NAMES.0.as_ptr()
}
#[no_mangle]
pub unsafe extern "C" fn td_ta_new(ph: P, out: *mut *mut Agent) -> c_int {
    let Some(tools) = tools() else { return NOCAPAB };
    let mut shared = 0;
    if (tools.lookup)(ph, b"libc.so.6\0".as_ptr(), b"_thread_db_flint\0".as_ptr(), &mut shared) != 0 {
        return NOLIBTHREAD;
    }
    let a = Agent { ph, shared, tools };
    match a.shared() {
        None => return ERR,
        Some(s) if s.version != VERSION => return WRONG_VERSION,
        // Too early: the program has not begun yet.
        Some(s) if s.main == 0 => return NOLIBTHREAD,
        _ => {}
    }
    *out = Box::into_raw(Box::new(a));
    OK
}
#[no_mangle]
pub unsafe extern "C" fn td_ta_delete(a: *mut Agent) -> c_int {
    if a.is_null() {
        return BADTA;
    }
    drop(Box::from_raw(a));
    OK
}
#[no_mangle]
pub unsafe extern "C" fn td_ta_get_ph(a: *const Agent, ph: *mut P) -> c_int {
    answer(agent(a).map(|a| *ph = a.ph))
}
#[no_mangle]
pub unsafe extern "C" fn td_ta_get_nthreads(a: *const Agent, n: *mut c_int) -> c_int {
    answer(agent(a).and_then(|a| a.shared().ok_or(ERR)).map(|s| *n = s.count as c_int + 1))
}
#[no_mangle]
pub unsafe extern "C" fn td_ta_map_id2thr(a: *mut Agent, id: usize, h: *mut Handle) -> c_int {
    *h = Handle { agent: a, unique: id };
    td_thr_validate(h)
}
/// The thread that the kernel knows by this number
#[no_mangle]
pub unsafe extern "C" fn td_ta_map_lwp2thr(p: *mut Agent, lwp: c_int, h: *mut Handle) -> c_int {
    let find = || {
        let a = agent(p)?;
        for t in a.threads().ok_or(ERR)? {
            if tid(a, t)? == lwp {
                *h = Handle { agent: p, unique: t };
                return Ok(());
            }
        }
        // The main thread's own number is only in its block once somebody asked for it.
        if a.tools.pid.is_some_and(|f| f(a.ph) == lwp) {
            *h = Handle { agent: p, unique: a.shared().ok_or(ERR)?.main };
            return Ok(());
        }
        Err(NOLWP)
    };
    answer(find())
}
type Visit = unsafe extern "C" fn(*const Handle, P) -> c_int;
/// Show the debugger every thread that is in this state (0: any) and has at least this priority.
#[no_mangle]
pub unsafe extern "C" fn td_ta_thr_iter(p: *mut Agent, f: Visit, arg: P, state: c_int, pri: c_int, _mask: P, _flags: u32) -> c_int {
    let go = || {
        let a = agent(p)?;
        for t in a.threads().ok_or(ERR)? {
            let mut i: ThreadInfo = zeroed();
            let h = Handle { agent: p, unique: t };
            match td_thr_get_info(&h, &mut i) {
                OK => {}
                e => return Err(e),
            }
            if (state == 0 || state == i.state) && i.pri >= pri && f(&h, arg) != 0 {
                return Err(15); // TD_DBERR
            }
        }
        Ok(())
    };
    answer(go())
}
/// Show the debugger every key for thread-specific data, and its destructor.
#[no_mangle]
pub unsafe extern "C" fn td_ta_tsd_iter(p: *const Agent, f: unsafe extern "C" fn(u32, usize, P) -> c_int, arg: P) -> c_int {
    let go = || {
        let a = agent(p)?;
        let table = a.shared().ok_or(ERR)?.keys;
        for k in 0..fl::tls::KEYS_MAX {
            let slot: fl::thread::KeySlot = a.get(table + k * size_of::<fl::thread::KeySlot>()).ok_or(ERR)?;
            if slot.used() && f(k as u32, slot.destructor(), arg) != 0 {
                return Err(15);
            }
        }
        Ok(())
    };
    answer(go())
}

/// td_thrinfo_t
#[repr(C)]
pub struct ThreadInfo {
    agent: *mut Agent,
    user_flags: u32,
    tid: usize,
    tls: usize,
    start: usize,
    stack: usize,
    stack_size: i64,
    ro_area: usize,
    ro_size: c_int,
    state: c_int,
    suspended: u8,
    kind: c_int,
    pc: usize,
    sp: usize,
    flags: i16,
    pri: c_int,
    lwp: c_int,
    mask: [u64; 16],
    traced: u8,
    preempt: u8,
    pi_recursive: u8,
    pending: [u64; 16],
    events: [u32; 2],
}
const _: () = assert!(size_of::<ThreadInfo>() == 384 && offset_of!(ThreadInfo, mask) == 112);
#[no_mangle]
pub unsafe extern "C" fn td_thr_get_info(h: *const Handle, i: *mut ThreadInfo) -> c_int {
    let go = || {
        let (a, t) = open(h)?;
        let id = tid(a, t)?;
        let mut n: ThreadInfo = zeroed();
        (n.agent, n.tid, n.tls) = ((*h).agent, t, t);
        n.start = a.get(t + offset_of!(Thread, start)).ok_or(ERR)?;
        n.stack = 0;
        n.state = if id == 0 { 5 } else { 4 }; // a zombie, or active
        n.kind = 1; // the program's own
        n.lwp = if id == 0 || t == a.shared().ok_or(ERR)?.main && id < 0 { a.tools.pid.map_or(0, |f| f(a.ph)) } else { id };
        n.traced = u8::from(a.get::<bool>(t + offset_of!(Thread, report_events)).ok_or(ERR)?);
        n.events = field!(a, t, event_mask)?;
        *i = n;
        Ok(())
    };
    answer(go())
}
#[no_mangle]
pub unsafe extern "C" fn td_thr_validate(h: *const Handle) -> c_int {
    let go = || {
        let (a, t) = open(h)?;
        if a.threads().ok_or(ERR)?.contains(&t) { Ok(()) } else { Err(NOTHR) }
    };
    answer(go())
}
/// The registers of a thread: what is asked, from the debugger's own functions
unsafe fn registers(h: *const Handle, which: usize, r: P) -> c_int {
    let go = || {
        let (a, t) = open(h)?;
        let id = tid(a, t)?;
        if id == 0 {
            // It has ended: nothing to see, and nothing to change.
            if which == 0 {
                ptr::write_bytes(r.cast::<u8>(), 0, 27 * 8);
            }
            return if which % 2 == 0 { Ok(()) } else { Err(NOLWP) };
        }
        let f = a.tools.regs[which].ok_or(NOCAPAB)?;
        if f(a.ph, id, r) == 0 { Ok(()) } else { Err(ERR) }
    };
    answer(go())
}
#[no_mangle]
pub unsafe extern "C" fn td_thr_getgregs(h: *const Handle, r: P) -> c_int {
    registers(h, 0, r)
}
#[no_mangle]
pub unsafe extern "C" fn td_thr_setgregs(h: *const Handle, r: P) -> c_int {
    registers(h, 1, r)
}
#[no_mangle]
pub unsafe extern "C" fn td_thr_getfpregs(h: *const Handle, r: P) -> c_int {
    registers(h, 2, r)
}
#[no_mangle]
pub unsafe extern "C" fn td_thr_setfpregs(h: *const Handle, r: P) -> c_int {
    registers(h, 3, r)
}
/// The value a thread keeps under a key
#[no_mangle]
pub unsafe extern "C" fn td_thr_tsd(h: *const Handle, key: u32, out: *mut P) -> c_int {
    let go = || {
        let (a, t) = open(h)?;
        if key as usize >= fl::tls::KEYS_MAX {
            return Err(BADKEY);
        }
        let k = key as usize;
        let slot: fl::thread::KeySlot = a.get(a.shared().ok_or(ERR)?.keys + k * size_of::<fl::thread::KeySlot>()).ok_or(ERR)?;
        if !slot.used() {
            return Err(BADKEY);
        }
        let gen: u32 = a.get(t + offset_of!(Thread, key_gen) + 4 * k).ok_or(ERR)?;
        let v: usize = a.get(t + offset_of!(Thread, keys) + 8 * k).ok_or(ERR)?;
        *out = if slot.is_now(gen) { v as P } else { ptr::null_mut() };
        if (*out).is_null() { Err(17) } else { Ok(()) } // TD_NOTSD
    };
    answer(go())
}
/// Where a module's thread-local variables are in a thread
#[no_mangle]
pub unsafe extern "C" fn td_thr_tls_get_addr(h: *const Handle, map: usize, offset: usize, out: *mut usize) -> c_int {
    let go = || {
        let (a, _) = open(h)?;
        let id: usize = a.get(map + offset_of!(crate::loader::Dso, tls_id)).ok_or(ERR)?;
        let mut base = 0;
        match td_thr_tlsbase(h, id, &mut base) {
            OK => {}
            e => return Err(e),
        }
        *out = base + offset;
        Ok(())
    };
    answer(go())
}
#[no_mangle]
pub unsafe extern "C" fn td_thr_tlsbase(h: *const Handle, module: usize, out: *mut usize) -> c_int {
    let go = || {
        let (a, t) = open(h)?;
        // The program's table of modules is where this one's is, seen from _thread_db_flint.
        let here = |p: usize| p.wrapping_sub(ptr::addr_of!(_thread_db_flint) as usize).wrapping_add(a.shared);
        let n: usize = a.get(here(ptr::addr_of!(fl::tls::NMODULES) as usize)).ok_or(ERR)?;
        if module == 0 || module > n {
            return Err(if module == 0 { 23 } else { TLSDEFER }); // TD_NOTLS: it has none
        }
        let m: fl::tls::TlsModule = a.get(here(ptr::addr_of!(fl::tls::MODULES) as usize) + (module - 1) * size_of::<fl::tls::TlsModule>()).ok_or(ERR)?;
        *out = t - m.offset;
        Ok(())
    };
    answer(go())
}

// --- events ---------------------------------------------------------------------------------------------------------

/// td_notify_t: stop at this address
#[repr(C)]
pub struct Notify {
    kind: c_int,
    at: usize,
}
#[no_mangle]
pub unsafe extern "C" fn td_ta_event_addr(p: *const Agent, event: u32, n: *mut Notify) -> c_int {
    let go = || {
        let a = agent(p)?;
        let name: &[u8] = match event {
            CREATE => b"__nptl_create_event\0",
            DEATH => b"__nptl_death_event\0",
            _ => return Err(13), // TD_NOEVENT
        };
        let mut at = 0;
        if (a.tools.lookup)(a.ph, b"libc.so.6\0".as_ptr(), name.as_ptr(), &mut at) != 0 {
            return Err(ERR);
        }
        *n = Notify { kind: 0, at };
        Ok(())
    };
    answer(go())
}
/// Switch events on or off, in the mask at this address of the program.
unsafe fn change(a: &Agent, at: usize, set: *const [u32; 2], on: bool) -> Result<(), c_int> {
    let mut m: [u32; 2] = a.get(at).ok_or(ERR)?;
    for (m, s) in m.iter_mut().zip(*set) {
        *m = if on { *m | s } else { *m & !s };
    }
    match a.put(at, m) {
        OK => Ok(()),
        e => Err(e),
    }
}
#[no_mangle]
pub unsafe extern "C" fn td_ta_set_event(a: *const Agent, set: *const [u32; 2]) -> c_int {
    answer(agent(a).and_then(|a| change(a, a.shared + offset_of!(Shared, mask), set, true)))
}
#[no_mangle]
pub unsafe extern "C" fn td_ta_clear_event(a: *const Agent, set: *const [u32; 2]) -> c_int {
    answer(agent(a).and_then(|a| change(a, a.shared + offset_of!(Shared, mask), set, false)))
}
#[no_mangle]
pub unsafe extern "C" fn td_thr_set_event(h: *const Handle, set: *const [u32; 2]) -> c_int {
    answer(open(h).and_then(|(a, t)| change(a, t + offset_of!(Thread, event_mask), set, true)))
}
#[no_mangle]
pub unsafe extern "C" fn td_thr_clear_event(h: *const Handle, set: *const [u32; 2]) -> c_int {
    answer(open(h).and_then(|(a, t)| change(a, t + offset_of!(Thread, event_mask), set, false)))
}
#[no_mangle]
pub unsafe extern "C" fn td_thr_event_enable(h: *const Handle, on: c_int) -> c_int {
    match open(h) {
        Ok((a, t)) => a.put(t + offset_of!(Thread, report_events), on != 0),
        Err(e) => e,
    }
}
/// td_event_msg_t
#[repr(C)]
pub struct Message {
    event: u32,
    thread: *const Handle,
    data: usize,
}
unsafe fn take(a: &Agent, t: usize) -> Result<Option<(u32, usize)>, c_int> {
    let e: (u32, usize) = field!(a, t, event)?;
    if e.0 == 0 {
        return Ok(None);
    }
    match a.put(t + offset_of!(Thread, event), (0u32, 0usize)) {
        OK => Ok(Some(e)),
        e => Err(e),
    }
}
#[no_mangle]
pub unsafe extern "C" fn td_thr_event_getmsg(h: *const Handle, m: *mut Message) -> c_int {
    let go = || {
        let (a, t) = open(h)?;
        let (event, data) = take(a, t)?.ok_or(NOMSG)?;
        *m = Message { event, thread: h, data };
        Ok(())
    };
    answer(go())
}
#[no_mangle]
pub unsafe extern "C" fn td_ta_event_getmsg(p: *mut Agent, m: *mut Message) -> c_int {
    static mut WHO: Handle = Handle { agent: ptr::null_mut(), unique: 0 };
    let go = || {
        let a = agent(p)?;
        let list = a.shared + offset_of!(Shared, last_event);
        loop {
            let t: usize = a.get(list).ok_or(ERR)?;
            if t == 0 {
                return Err(NOMSG);
            }
            let next: usize = field!(a, t, next_event)?;
            if a.put(list, next) != OK {
                return Err(ERR);
            }
            if let Some((event, data)) = take(a, t)? {
                WHO = Handle { agent: p, unique: t };
                *m = Message { event, thread: ptr::addr_of!(WHO), data };
                return Ok(());
            }
        }
    };
    answer(go())
}

// --- what Linux never had ---------------------------------------------------------------------------------------------------

macro_rules! cannot {
    ($($name:ident($($t:ty),*);)*) => { $(
        /// As in glibc: this cannot be done.
        #[no_mangle]
        pub extern "C" fn $name($(_: $t),*) -> c_int {
            NOCAPAB
        }
    )* };
}
cannot! {
    td_ta_enable_stats(P, c_int);
    td_ta_get_stats(P, P);
    td_ta_reset_stats(P);
    td_ta_setconcurrency(P, c_int);
    td_thr_dbresume(P);
    td_thr_dbsuspend(P);
    td_thr_getxregs(P, P);
    td_thr_getxregsize(P, P);
    td_thr_setxregs(P, P);
    td_thr_setprio(P, c_int);
    td_thr_setsigpending(P, u8, P);
    td_thr_sigsetmask(P, P);
}
