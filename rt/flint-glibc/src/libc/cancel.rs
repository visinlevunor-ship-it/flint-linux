//! Ending threads early: pthread_cancel, and the way out it shares with pthread_exit. Cleanup
//! handlers run, and with a C++ runtime in the program so do the destructors of every frame.

use crate::fl;
use crate::fl::tls::{self, Thread};
use core::ffi::c_void;
use core::ptr;
use core::sync::atomic::{AtomicBool, Ordering::SeqCst};

type c_int = i32;
type P = *mut c_void;

const DISABLED: u32 = 1;
const ASYNC: u32 = 2;
const PENDING: u32 = 4;
const LEAVING: u32 = 8;
const SIGCANCEL: c_int = 32;
const CANCELED: P = usize::MAX as P;

extern "C" {
    static __flint_cp_begin: u8;
    static __flint_cp_end: u8;
    static __flint_cp_cancel: u8;
    fn longjmp(b: *mut u8, v: c_int) -> !;
    fn dlopen(f: *const u8, m: c_int) -> P;
    fn dlsym(h: P, n: *const u8) -> P;
}

pub unsafe fn init() {
    fl::sys::CANCELLED = Some(cancelled);
    fl::thread::LEAVE_HOOK = Some(leave);
}
unsafe fn me() -> *mut Thread {
    tls::current()
}
unsafe fn cancelled() -> ! {
    leave(CANCELED)
}
/// End this thread if that has been asked for.
pub unsafe fn point() {
    if fl::sys::wanted() {
        cancelled();
    }
}

// --- the way out ----------------------------------------------------------------------------------

unsafe fn leave(result: P) -> ! {
    let t = me();
    (*t).cancel.fetch_or(LEAVING, SeqCst);
    (*t).result = result;
    unwind()
}
type Stop = unsafe extern "C" fn(c_int, c_int, u64, P, P, P) -> c_int;
type Forced = unsafe extern "C" fn(P, Stop, P) -> c_int;
type FrameAddress = unsafe extern "C" fn(P) -> usize;
static mut FRAME_ADDRESS: Option<FrameAddress> = None;

/// The C++ runtime's unwinder, if there is one.
unsafe fn unwinder() -> Option<Forced> {
    static mut FORCED: Option<Forced> = None;
    if FORCED.is_none() {
        let lib = dlopen(b"libgcc_s.so.1\0".as_ptr(), 2);
        if lib.is_null() {
            return None;
        }
        let (f, a) = (dlsym(lib, b"_Unwind_ForcedUnwind\0".as_ptr()), dlsym(lib, b"_Unwind_GetCFA\0".as_ptr()));
        if f.is_null() || a.is_null() {
            return None;
        }
        FRAME_ADDRESS = Some(core::mem::transmute::<P, FrameAddress>(a));
        FORCED = Some(core::mem::transmute::<P, Forced>(f));
    }
    FORCED
}
unsafe extern "C" fn drop_exception(_reason: c_int, _e: P) {}
unsafe fn unwind() -> ! {
    if let Some(f) = unwinder() {
        // struct _Unwind_Exception: class, cleanup function, two words; aligned to 16
        let e = (ptr::addr_of_mut!((*me()).exception) as usize).next_multiple_of(16) as *mut [usize; 4];
        *e = [0, drop_exception as *const () as usize, 0, 0];
        f(e.cast(), stop, ptr::null_mut());
    }
    end()
}
/// Called for every frame on the way: jump to a cleanup handler once its frame is reached.
unsafe extern "C" fn stop(_version: c_int, actions: c_int, _class: u64, _e: P, context: P, _arg: P) -> c_int {
    const END_OF_STACK: c_int = 16;
    let b = (*me()).cleanup;
    if actions & END_OF_STACK != 0 {
        end();
    }
    if b != 0 && FRAME_ADDRESS.is_some_and(|f| b < f(context)) {
        longjmp(b as *mut u8, 1);
    }
    0
}
/// No frames left to look at: what handlers there still are, then the end.
unsafe fn end() -> ! {
    let t = me();
    if (*t).cleanup != 0 {
        // It comes back through __pthread_unwind_next.
        longjmp((*t).cleanup as *mut u8, 1);
    }
    while (*t).old_cleanup != 0 {
        let c = (*t).old_cleanup as *mut Old;
        (*t).old_cleanup = (*c).prev;
        ((*c).routine)((*c).arg);
    }
    fl::thread::finish((*t).result)
}

// --- asking ------------------------------------------------------------------------------------------

/// Where a thread interrupted in asynchronous mode goes on. Its registers can be anywhere, so
/// frames are not looked at; cleanup handlers still run.
unsafe extern "C" fn asynchronous() -> ! {
    let t = me();
    (*t).cancel.fetch_or(LEAVING, SeqCst);
    (*t).result = CANCELED;
    end()
}
unsafe extern "C" fn on_signal(_sig: c_int, _info: P, context: P) {
    let t = me();
    let flags = (*t).cancel.load(SeqCst);
    if flags & (PENDING | DISABLED | LEAVING) != PENDING {
        return;
    }
    // ucontext_t: the registers from 40 on, rsp the 16th and rip the 17th
    let regs = context.cast::<usize>().add(5);
    let ip = *regs.add(16);
    if (ptr::addr_of!(__flint_cp_begin) as usize..ptr::addr_of!(__flint_cp_end) as usize).contains(&ip) {
        *regs.add(16) = ptr::addr_of!(__flint_cp_cancel) as usize;
    } else if flags & ASYNC != 0 {
        *regs.add(16) = asynchronous as *const () as usize;
        // Below the red zone, aligned as at a function's start.
        *regs.add(15) = ((*regs.add(15) - 128) & !15) - 8;
    }
    // Otherwise it waits for the next cancellation point.
}
#[no_mangle]
pub unsafe extern "C" fn pthread_cancel(th: usize) -> c_int {
    static READY: AtomicBool = AtomicBool::new(false);
    if !READY.swap(true, SeqCst) {
        let mut a = core::mem::zeroed::<fl::types::sigaction>();
        a.handler = on_signal as *const () as usize;
        a.flags = 0x1800_0004; // SA_SIGINFO, SA_ONSTACK, SA_RESTART
        fl::signal::sigaction_any(SIGCANCEL, &a, ptr::null_mut());
    }
    let t = th as *mut Thread;
    let tid = (*t).tid.load(SeqCst);
    if tid == 0 || (*t).cancel.fetch_or(PENDING, SeqCst) & PENDING != 0 {
        return 0;
    }
    if t == me() {
        if (*t).cancel.load(SeqCst) & ASYNC != 0 {
            point();
        }
        return 0;
    }
    let r = fl::sys::sc3(234, fl::sys::sc0(39) as usize, tid as usize, SIGCANCEL as usize);
    if r == 0 || r == -3 { 0 } else { -r as c_int }
}
#[no_mangle]
pub unsafe extern "C" fn pthread_testcancel() {
    point();
}
unsafe fn change(bit: u32, on: c_int, old: *mut c_int) -> c_int {
    if !(0..=1).contains(&on) {
        return 22;
    }
    let c = &(*me()).cancel;
    let was = if on == 1 { c.fetch_or(bit, SeqCst) } else { c.fetch_and(!bit, SeqCst) };
    if !old.is_null() {
        *old = c_int::from(was & bit != 0);
    }
    if c.load(SeqCst) & ASYNC != 0 {
        point();
    }
    0
}
#[no_mangle]
pub unsafe extern "C" fn pthread_setcancelstate(s: c_int, old: *mut c_int) -> c_int {
    change(DISABLED, s, old)
}
#[no_mangle]
pub unsafe extern "C" fn pthread_setcanceltype(s: c_int, old: *mut c_int) -> c_int {
    change(ASYNC, s, old)
}

// --- cleanup handlers: pthread_cleanup_push and pop ------------------------------------------------------

/// __pthread_unwind_buf_t: where to jump (72 bytes), then the buffer before this one and, for the
/// _defer variant, the cancellation type to go back to.
#[repr(C)]
pub struct Buffer {
    jump: [usize; 9],
    prev: usize,
    kind: usize,
    pad: [usize; 2],
}
#[no_mangle]
pub unsafe extern "C" fn __pthread_register_cancel(b: *mut Buffer) {
    (*b).prev = (*me()).cleanup;
    (*me()).cleanup = b as usize;
}
#[no_mangle]
pub unsafe extern "C" fn __pthread_unregister_cancel(b: *mut Buffer) {
    (*me()).cleanup = (*b).prev;
}
#[no_mangle]
pub unsafe extern "C" fn __pthread_register_cancel_defer(b: *mut Buffer) {
    __pthread_register_cancel(b);
    (*b).kind = ((*me()).cancel.fetch_and(!ASYNC, SeqCst) & ASYNC) as usize;
}
#[no_mangle]
pub unsafe extern "C" fn __pthread_unregister_cancel_restore(b: *mut Buffer) {
    __pthread_unregister_cancel(b);
    if (*b).kind != 0 {
        (*me()).cancel.fetch_or(ASYNC, SeqCst);
        point();
    }
}
/// A handler is done: on to the next.
#[no_mangle]
pub unsafe extern "C" fn __pthread_unwind_next(b: *mut Buffer) -> ! {
    (*me()).cleanup = (*b).prev;
    unwind()
}
/// What programs compiled with -fexceptions call from the frame itself.
#[no_mangle]
pub unsafe extern "C" fn __pthread_cleanup_routine(f: *mut Frame) {
    if (*f).run != 0 {
        ((*f).routine)((*f).arg);
    }
}
#[repr(C)]
pub struct Frame {
    routine: unsafe extern "C" fn(P),
    arg: P,
    run: c_int,
    kind: c_int,
}
/// struct _pthread_cleanup_buffer, from before that.
#[repr(C)]
pub struct Old {
    routine: unsafe extern "C" fn(P),
    arg: P,
    kind: c_int,
    prev: usize,
}
#[no_mangle]
pub unsafe extern "C" fn _pthread_cleanup_push(b: *mut Old, f: unsafe extern "C" fn(P), arg: P) {
    *b = Old { routine: f, arg, kind: 0, prev: (*me()).old_cleanup };
    (*me()).old_cleanup = b as usize;
}
#[no_mangle]
pub unsafe extern "C" fn _pthread_cleanup_pop(b: *mut Old, run: c_int) {
    (*me()).old_cleanup = (*b).prev;
    if run != 0 {
        ((*b).routine)((*b).arg);
    }
}
#[no_mangle]
pub unsafe extern "C" fn _pthread_cleanup_push_defer(b: *mut Old, f: unsafe extern "C" fn(P), arg: P) {
    _pthread_cleanup_push(b, f, arg);
    (*b).kind = ((*me()).cancel.fetch_and(!ASYNC, SeqCst) & ASYNC) as c_int;
}
#[no_mangle]
pub unsafe extern "C" fn _pthread_cleanup_pop_restore(b: *mut Old, run: c_int) {
    let kind = (*b).kind;
    _pthread_cleanup_pop(b, run);
    if kind != 0 {
        (*me()).cancel.fetch_or(ASYNC, SeqCst);
        point();
    }
}
