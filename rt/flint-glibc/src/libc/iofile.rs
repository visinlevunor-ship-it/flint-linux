//! The inside of glibc's streams: the functions its FILE is made of, which programs could once call
//! (libio.h, gone since 2.28). They work on Flint's streams, and on a FILE that a program set up
//! itself with _IO_init.

use super::stdio::*;
use crate::fl;
use alloc::vec::Vec;
use core::ffi::c_void;
use core::ptr;

type c_char = u8;
type c_int = i32;
type off = i64;
type P = *mut c_void;

const F_USER_BUF: i32 = 0x0001;
const F_KEEP_FD: i32 = 0x0040;
const F_TIED: i32 = 0x0400;
const WEOF: u32 = u32::MAX;

// --- which function does what ------------------------------------------------------------------------------

/// struct _IO_jump_t: two empty places, then finish, overflow, underflow, uflow, pbackfail, xsputn,
/// xsgetn, seekoff, seekpos, setbuf, sync, doallocate, read, write, seek, close, stat, showmanyc, imbue
#[repr(C)]
pub struct Jumps([usize; 2], [*const c_void; 19]);
// SAFETY: a table of functions that never changes.
unsafe impl Sync for Jumps {}
macro_rules! jumps {
    ($($f:expr),*) => { Jumps([0; 2], [$($f as *const c_void),*]) };
}
#[no_mangle]
pub static _IO_file_jumps: Jumps = jumps!(
    _IO_file_finish, _IO_file_overflow, _IO_file_underflow, _IO_default_uflow, _IO_default_pbackfail, _IO_file_xsputn, _IO_default_xsgetn, _IO_file_seekoff, _IO_seekpos_plain,
    _IO_file_setbuf, _IO_file_sync, _IO_file_doallocate, _IO_file_read, _IO_file_write, _IO_file_seek, _IO_file_close, _IO_file_stat, showmanyc, imbue
);
#[no_mangle]
pub static _IO_wfile_jumps: Jumps = jumps!(
    _IO_file_finish, _IO_wfile_overflow, _IO_wfile_underflow, _IO_wdefault_uflow, _IO_wdefault_pbackfail, _IO_wfile_xsputn, _IO_wdefault_xsgetn, _IO_wfile_seekoff, _IO_seekpos_plain,
    _IO_file_setbuf, _IO_wfile_sync, _IO_file_doallocate, _IO_file_read, _IO_file_write, _IO_file_seek, _IO_file_close, _IO_file_stat, showmanyc, imbue
);
unsafe extern "C" fn _IO_seekpos_plain(f: *mut FILE, pos: off, mode: c_int) -> off {
    _IO_seekoff(f, pos, 0, mode)
}
extern "C" fn showmanyc(_: *mut FILE) -> c_int {
    -1
}
extern "C" fn imbue(_: *mut FILE, _: P) {}

// --- making and unmaking a stream ------------------------------------------------------------------------------

#[no_mangle]
pub unsafe extern "C" fn _IO_init(f: *mut FILE, flags: c_int) {
    f.write(blank(-1, flags & 0xffff, ptr::null_mut(), ptr::null_mut()));
}
#[no_mangle]
pub unsafe extern "C" fn _IO_file_init(f: *mut FILE) {
    (*f).flags |= F_NO_READS | F_NO_WRITES | F_TIED;
    (*f).fileno = -1;
    link(f);
}
#[no_mangle]
pub unsafe extern "C" fn _IO_link_in(f: *mut FILE) {
    link(f);
}
#[no_mangle]
pub unsafe extern "C" fn _IO_un_link(f: *mut FILE) {
    unlink(f);
}
#[no_mangle]
pub unsafe extern "C" fn _IO_file_open(f: *mut FILE, name: *const c_char, how: c_int, prot: c_int, rw: c_int, _: c_int) -> *mut FILE {
    let fd = fl::file::open(name.cast(), how, prot as _);
    if fd < 0 {
        return ptr::null_mut();
    }
    (*f).fileno = fd;
    let mask = F_NO_READS | F_NO_WRITES | F_APPENDING;
    (*f).flags = (*f).flags & !mask | rw & mask;
    if rw & (F_APPENDING | F_NO_READS) == F_APPENDING | F_NO_READS && raw_seek(f, 0, 2) < 0 && fl::errno::get() != 29 {
        fl::sys::sc1(3, fd as usize);
        return ptr::null_mut();
    }
    link(f);
    f
}
#[no_mangle]
pub unsafe extern "C" fn _IO_file_fopen(f: *mut FILE, name: *const c_char, mode: *const c_char, _: c_int) -> *mut FILE {
    if (*f).fileno >= 0 {
        return ptr::null_mut();
    }
    let Some((how, flags)) = parse_mode(fl::mem::cstr(mode)) else {
        fl::errno::set(22);
        return ptr::null_mut();
    };
    _IO_file_open(f, name, how, 0o666, flags, 0)
}
#[no_mangle]
pub unsafe extern "C" fn _IO_file_attach(f: *mut FILE, fd: c_int) -> *mut FILE {
    if (*f).fileno >= 0 {
        return ptr::null_mut();
    }
    (*f).fileno = fd;
    (*f).flags = (*f).flags & !(F_NO_READS | F_NO_WRITES) | F_KEEP_FD;
    let e = fl::errno::get();
    if raw_seek(f, 0, 1) < 0 && fl::errno::get() != 29 {
        return ptr::null_mut();
    }
    fl::errno::set(e);
    f
}
#[no_mangle]
pub unsafe extern "C" fn _IO_file_close(f: *mut FILE) -> c_int {
    fl::sys::ret_i(fl::sys::sc1(3, (*f).fileno as usize))
}
#[no_mangle]
pub unsafe extern "C" fn _IO_file_close_it(f: *mut FILE) -> c_int {
    if (*f).fileno < 0 {
        return EOF;
    }
    let a = if (*f).flags & F_CURRENTLY_PUTTING != 0 { flush_out(f) } else { 0 };
    _IO_unsave_markers(f);
    let b = if (*f).flags & F_KEEP_FD != 0 { 0 } else { _IO_file_close(f) };
    free_buffer(f);
    unlink(f);
    (*f).flags = (*f).flags & !(F_CURRENTLY_PUTTING | F_EOF | F_ERR) | F_NO_READS | F_NO_WRITES;
    (*f).fileno = -1;
    if a != 0 { a } else { b }
}
unsafe fn free_buffer(f: *mut FILE) {
    if (*own(f)).owns_buf {
        fl::malloc::ifree((*f).buf_base);
        (*own(f)).owns_buf = false;
    }
    (*f).buf_base = ptr::null_mut();
    (*f).buf_end = ptr::null_mut();
    empty(f);
}
/// Nothing read, nothing to write
unsafe fn empty(f: *mut FILE) {
    let b = (*f).buf_base;
    ((*f).read_base, (*f).read_ptr, (*f).read_end) = (b, b, b);
    ((*f).write_base, (*f).write_ptr, (*f).write_end) = (b, b, b);
}
#[no_mangle]
pub unsafe extern "C" fn _IO_default_finish(f: *mut FILE, _: c_int) {
    free_buffer(f);
    let mut m = (*f).markers.cast::<Marker>();
    while !m.is_null() {
        (*m).file = ptr::null_mut();
        m = (*m).next;
    }
    _IO_free_backup_area(f);
    unlink(f);
}
#[no_mangle]
pub unsafe extern "C" fn _IO_wdefault_finish(f: *mut FILE, d: c_int) {
    _IO_default_finish(f, d);
}
#[no_mangle]
pub unsafe extern "C" fn _IO_file_finish(f: *mut FILE, d: c_int) {
    if (*f).fileno >= 0 {
        if (*f).flags & F_CURRENTLY_PUTTING != 0 {
            flush_out(f);
        }
        if (*f).flags & F_KEEP_FD == 0 {
            _IO_file_close(f);
        }
    }
    _IO_default_finish(f, d);
}
/// Run a command and make the stream its pipe.
#[no_mangle]
pub unsafe extern "C" fn _IO_proc_open(f: *mut FILE, cmd: *const c_char, mode: *const c_char) -> *mut FILE {
    if (*f).fileno >= 0 {
        return ptr::null_mut();
    }
    let p = popen(cmd, mode);
    if p.is_null() {
        return p;
    }
    // Take over what popen made.
    (*f).fileno = (*p).fileno;
    (*own(f)).pid = (*own(p)).pid;
    let mask = F_NO_READS | F_NO_WRITES;
    (*f).flags = (*f).flags & !mask | (*p).flags & mask;
    (*own(p)).no_close = true;
    fclose(p);
    link(f);
    f
}
#[no_mangle]
pub unsafe extern "C" fn _IO_proc_close(f: *mut FILE) -> c_int {
    let pid = core::mem::take(&mut (*own(f)).pid);
    if pid == 0 || (*f).fileno < 0 || _IO_file_close(f) < 0 {
        return -1;
    }
    (*f).fileno = -1;
    let mut status = 0;
    loop {
        match fl::sys::sc4(61, pid as usize, ptr::addr_of_mut!(status) as usize, 0, 0) {
            -4 => {}
            r if r < 0 => return -1,
            _ => return status,
        }
    }
}

// --- all streams ---------------------------------------------------------------------------------------------------

#[no_mangle]
pub unsafe extern "C" fn _IO_iter_begin() -> *mut FILE {
    _IO_list_all
}
#[no_mangle]
pub extern "C" fn _IO_iter_end() -> *mut FILE {
    ptr::null_mut()
}
#[no_mangle]
pub unsafe extern "C" fn _IO_iter_next(i: *mut FILE) -> *mut FILE {
    (*i).chain
}
#[no_mangle]
pub extern "C" fn _IO_iter_file(i: *mut FILE) -> *mut FILE {
    i
}
#[no_mangle]
pub extern "C" fn _IO_list_lock() {
    LIST_LOCK.lock();
}
#[no_mangle]
pub extern "C" fn _IO_list_unlock() {
    LIST_LOCK.unlock();
}
#[no_mangle]
pub extern "C" fn _IO_list_resetlock() {
    LIST_LOCK.reset();
}

// --- buffers ------------------------------------------------------------------------------------------------------------

/// Use this memory as the buffer; `user`: it is not the stream's to free.
#[no_mangle]
pub unsafe extern "C" fn _IO_setb(f: *mut FILE, b: *mut u8, end: *mut u8, user: c_int) {
    if (*own(f)).owns_buf {
        fl::malloc::ifree((*f).buf_base);
        (*own(f)).owns_buf = false;
    }
    ((*f).buf_base, (*f).buf_end) = (b, end);
    (*f).flags = if user != 0 { (*f).flags | F_USER_BUF } else { (*f).flags & !F_USER_BUF };
}
#[no_mangle]
pub unsafe extern "C" fn _IO_doallocbuf(f: *mut FILE) {
    ensure_buf(f);
}
/// 1 for a buffer made, EOF for none
#[no_mangle]
pub unsafe extern "C" fn _IO_file_doallocate(f: *mut FILE) -> c_int {
    if !(*f).buf_base.is_null() {
        free_buffer(f);
    }
    if ensure_buf(f) { 1 } else { EOF }
}
#[no_mangle]
pub unsafe extern "C" fn _IO_default_doallocate(f: *mut FILE) -> c_int {
    _IO_file_doallocate(f)
}
// Wide characters are read from and written to the same buffer, as UTF-8: there is no second one.
#[no_mangle]
pub unsafe extern "C" fn _IO_wdefault_doallocate(f: *mut FILE) -> c_int {
    if ensure_buf(f) { 1 } else { EOF }
}
#[no_mangle]
pub unsafe extern "C" fn _IO_wdoallocbuf(f: *mut FILE) {
    ensure_buf(f);
}
#[no_mangle]
pub unsafe extern "C" fn _IO_wsetb(f: *mut FILE, _b: *mut u32, _end: *mut u32, _user: c_int) {
    ensure_buf(f);
}
#[no_mangle]
pub unsafe extern "C" fn _IO_file_setbuf(f: *mut FILE, b: *mut u8, n: isize) -> *mut FILE {
    if _IO_file_sync(f) != 0 {
        return ptr::null_mut();
    }
    if b.is_null() || n <= 0 {
        free_buffer(f);
        (*f).flags |= F_UNBUFFERED;
        let s = ptr::addr_of_mut!((*f).shortbuf).cast::<u8>();
        _IO_setb(f, s, s.add(1), 0);
    } else {
        (*f).flags &= !F_UNBUFFERED;
        _IO_setb(f, b, b.add(n as usize), 1);
    }
    empty(f);
    f
}
#[no_mangle]
pub unsafe extern "C" fn _IO_file_sync(f: *mut FILE) -> c_int {
    if (*f).flags & F_CURRENTLY_PUTTING != 0 && flush_out(f) != 0 {
        return EOF;
    }
    if (*f).flags & F_IN_BACKUP != 0 {
        leave_backup(f);
    }
    let unread = (*f).read_end as usize - (*f).read_ptr as usize;
    if unread > 0 {
        // A pipe cannot go back; what was read stays then.
        if raw_seek(f, -(unread as off), 1) >= 0 {
            (*f).read_end = (*f).read_ptr;
        } else if fl::errno::get() != 29 {
            return EOF;
        }
    }
    0
}
#[no_mangle]
pub unsafe extern "C" fn _IO_wfile_sync(f: *mut FILE) -> c_int {
    _IO_file_sync(f)
}
#[no_mangle]
pub unsafe extern "C" fn _IO_switch_to_get_mode(f: *mut FILE) -> c_int {
    if (*f).flags & F_CURRENTLY_PUTTING != 0 {
        if flush_out(f) != 0 {
            return EOF;
        }
        (*f).flags &= !F_CURRENTLY_PUTTING;
        empty(f);
    }
    0
}
#[no_mangle]
pub unsafe extern "C" fn _IO_switch_to_wget_mode(f: *mut FILE) -> c_int {
    _IO_switch_to_get_mode(f)
}

// --- the file itself --------------------------------------------------------------------------------------------------------

#[no_mangle]
pub unsafe extern "C" fn _IO_file_read(f: *mut FILE, b: *mut u8, n: isize) -> isize {
    raw_read(f, b, n as usize)
}
#[no_mangle]
pub unsafe extern "C" fn _IO_file_write(f: *mut FILE, b: *const u8, n: isize) -> isize {
    let w = raw_write(f, b, n as usize);
    if w < n {
        (*f).flags |= F_ERR;
    }
    w.max(0)
}
#[no_mangle]
pub unsafe extern "C" fn _IO_file_seek(f: *mut FILE, o: off, whence: c_int) -> off {
    raw_seek(f, o, whence)
}
#[no_mangle]
pub unsafe extern "C" fn _IO_file_stat(f: *mut FILE, st: P) -> c_int {
    fl::sys::ret_i(fl::sys::sc2(5, (*f).fileno as usize, st as usize))
}
/// Write this out (normally what is in the buffer), and empty the buffer.
#[no_mangle]
pub unsafe extern "C" fn _IO_do_write(f: *mut FILE, b: *const u8, n: usize) -> c_int {
    if n == 0 {
        return 0;
    }
    if raw_write(f, b, n) < n as isize {
        (*f).flags |= F_ERR;
        return EOF;
    }
    (*f).write_ptr = (*f).write_base;
    if (*f).flags & (F_LINE_BUF | F_UNBUFFERED) != 0 {
        (*f).write_end = (*f).write_ptr;
    }
    0
}
#[no_mangle]
pub unsafe extern "C" fn _IO_wdo_write(f: *mut FILE, b: *const u32, n: usize) -> c_int {
    let v = utf8(core::slice::from_raw_parts(b, n));
    _IO_do_write(f, v.as_ptr(), v.len())
}
fn utf8(s: &[u32]) -> Vec<u8> {
    let mut v = Vec::new();
    for c in s {
        let mut b = [0; 4];
        let n = super::locale::utf8_encode(*c, &mut b);
        v.extend_from_slice(&b[..n]);
    }
    v
}

/// Go somewhere (mode 0: only say where we are).
#[no_mangle]
pub unsafe extern "C" fn _IO_file_seekoff(f: *mut FILE, o: off, whence: c_int, mode: c_int) -> off {
    if mode != 0 && seek(f, o, whence) < 0 {
        return -1;
    }
    let l = (*f).flags & F_USER_LOCK;
    (*f).flags |= F_USER_LOCK;
    let r = ftello(f);
    (*f).flags = (*f).flags & !F_USER_LOCK | l;
    r
}
#[no_mangle]
pub unsafe extern "C" fn _IO_wfile_seekoff(f: *mut FILE, o: off, whence: c_int, mode: c_int) -> off {
    _IO_file_seekoff(f, o, whence, mode)
}
#[no_mangle]
pub unsafe extern "C" fn _IO_seekoff(f: *mut FILE, o: off, whence: c_int, mode: c_int) -> off {
    if !(0..=2).contains(&whence) {
        fl::errno::set(22);
        return -1;
    }
    let _l = locked(f);
    _IO_file_seekoff(f, o, whence, mode)
}
#[no_mangle]
pub unsafe extern "C" fn _IO_seekpos(f: *mut FILE, pos: off, mode: c_int) -> off {
    _IO_seekoff(f, pos, 0, mode)
}

// --- reading -------------------------------------------------------------------------------------------------------------------

#[no_mangle]
pub unsafe extern "C" fn _IO_file_underflow(f: *mut FILE) -> c_int {
    __underflow(f)
}
#[no_mangle]
pub unsafe extern "C" fn _IO_default_uflow(f: *mut FILE) -> c_int {
    __uflow(f)
}
#[no_mangle]
pub unsafe extern "C" fn _IO_peekc_locked(f: *mut FILE) -> c_int {
    let _l = locked(f);
    __underflow(f)
}
#[no_mangle]
pub unsafe extern "C" fn _IO_default_xsgetn(f: *mut FILE, b: *mut u8, n: usize) -> usize {
    get_bytes(f, b, n)
}
#[no_mangle]
pub unsafe extern "C" fn _IO_sgetn(f: *mut FILE, b: *mut u8, n: usize) -> usize {
    get_bytes(f, b, n)
}
/// Up to n characters and at most up to `delim`, which is kept (extract > 0), left (0) or dropped (< 0).
#[no_mangle]
pub unsafe extern "C" fn _IO_getline_info(f: *mut FILE, b: *mut u8, n: usize, delim: c_int, extract: c_int, eof: *mut c_int) -> usize {
    if !eof.is_null() {
        *eof = 0;
    }
    let mut i = 0;
    while i < n {
        let c = __underflow(f);
        if c == EOF {
            if !eof.is_null() {
                *eof = c;
            }
            break;
        }
        if c == delim {
            if extract != 0 {
                __uflow(f);
            }
            if extract > 0 {
                *b.add(i) = c as u8;
                i += 1;
            }
            break;
        }
        *b.add(i) = __uflow(f) as u8;
        i += 1;
    }
    i
}
#[no_mangle]
pub unsafe extern "C" fn _IO_getline(f: *mut FILE, b: *mut u8, n: usize, delim: c_int, extract: c_int) -> usize {
    _IO_getline_info(f, b, n, delim, extract, ptr::null_mut())
}
#[no_mangle]
pub unsafe extern "C" fn _IO_gets(b: *mut c_char) -> *mut c_char {
    let f = stdin_file();
    let _l = locked(f);
    let c = __uflow(f);
    if c == EOF {
        return ptr::null_mut();
    }
    let mut n = 0;
    if c != 10 {
        // An error from before does not count.
        let old = (*f).flags & F_ERR;
        (*f).flags &= !F_ERR;
        *b = c as u8;
        n = _IO_getline(f, b.add(1), i32::MAX as usize, 10, -1) + 1;
        if (*f).flags & F_ERR != 0 {
            return ptr::null_mut();
        }
        (*f).flags |= old;
    }
    *b.add(n) = 0;
    b
}
#[no_mangle]
pub unsafe extern "C" fn _IO_default_pbackfail(f: *mut FILE, c: c_int) -> c_int {
    if c == EOF { _IO_sungetc(f) } else { ungetc(c, f) }
}
#[no_mangle]
pub unsafe extern "C" fn _IO_sputbackc(f: *mut FILE, c: c_int) -> c_int {
    ungetc(c & 255, f)
}
/// One character back, whatever it was
#[no_mangle]
pub unsafe extern "C" fn _IO_sungetc(f: *mut FILE) -> c_int {
    if (*f).read_ptr <= (*f).read_base {
        return EOF;
    }
    (*f).read_ptr = (*f).read_ptr.sub(1);
    (*f).flags &= !F_EOF;
    (*(*f).read_ptr).into()
}

// --- writing -------------------------------------------------------------------------------------------------------------------------

#[no_mangle]
pub unsafe extern "C" fn _IO_file_overflow(f: *mut FILE, c: c_int) -> c_int {
    __overflow(f, c)
}
#[no_mangle]
pub unsafe extern "C" fn _IO_file_xsputn(f: *mut FILE, b: *const u8, n: usize) -> usize {
    if n == 0 { 0 } else { put_bytes(f, core::slice::from_raw_parts(b, n)) }
}
#[no_mangle]
pub unsafe extern "C" fn _IO_default_xsputn(f: *mut FILE, b: *const u8, n: usize) -> usize {
    _IO_file_xsputn(f, b, n)
}
/// The same character many times; how many were written
#[no_mangle]
pub unsafe extern "C" fn _IO_padn(f: *mut FILE, c: c_int, n: isize) -> isize {
    let b = [c as u8; 64];
    let mut done = 0;
    while done < n {
        let k = (n - done).min(64);
        let w = put_bytes(f, &b[..k as usize]) as isize;
        done += w;
        if w < k {
            break;
        }
    }
    done
}
/// The column after this text, if it started in column `start`
#[no_mangle]
pub unsafe extern "C" fn _IO_adjust_column(start: u32, line: *const u8, n: c_int) -> u32 {
    let l = if n > 0 { core::slice::from_raw_parts(line, n as usize) } else { &[] };
    l.iter().rposition(|c| *c == b'\n').map_or(start + n as u32, |i| (l.len() - i - 1) as u32)
}
#[no_mangle]
pub unsafe extern "C" fn _IO_adjust_wcolumn(start: u32, line: *const u32, n: c_int) -> u32 {
    let l = if n > 0 { core::slice::from_raw_parts(line, n as usize) } else { &[] };
    l.iter().rposition(|c| *c == 10).map_or(start + n as u32, |i| (l.len() - i - 1) as u32)
}

// --- wide characters --------------------------------------------------------------------------------------------------------------------

#[no_mangle]
pub unsafe extern "C" fn __wuflow(f: *mut FILE) -> u32 {
    fgetwc(f)
}
#[no_mangle]
pub unsafe extern "C" fn __wunderflow(f: *mut FILE) -> u32 {
    let c = fgetwc(f);
    if c != WEOF {
        ungetwc(c, f);
    }
    c
}
#[no_mangle]
pub unsafe extern "C" fn __woverflow(f: *mut FILE, c: u32) -> u32 {
    if c == WEOF { __overflow(f, EOF) as u32 } else { fputwc(c, f) }
}
#[no_mangle]
pub unsafe extern "C" fn _IO_wfile_overflow(f: *mut FILE, c: u32) -> u32 {
    __woverflow(f, c)
}
#[no_mangle]
pub unsafe extern "C" fn _IO_wfile_underflow(f: *mut FILE) -> u32 {
    __wunderflow(f)
}
#[no_mangle]
pub unsafe extern "C" fn _IO_wdefault_uflow(f: *mut FILE) -> u32 {
    fgetwc(f)
}
#[no_mangle]
pub unsafe extern "C" fn _IO_wdefault_xsgetn(f: *mut FILE, b: *mut u32, n: usize) -> usize {
    (0..n).take_while(|i| {
        let c = fgetwc(f);
        if c != WEOF {
            *b.add(*i) = c;
        }
        c != WEOF
    }).count()
}
#[no_mangle]
pub unsafe extern "C" fn _IO_wfile_xsputn(f: *mut FILE, b: *const u32, n: usize) -> usize {
    (0..n).take_while(|i| fputwc(*b.add(*i), f) != WEOF).count()
}
#[no_mangle]
pub unsafe extern "C" fn _IO_wdefault_xsputn(f: *mut FILE, b: *const u32, n: usize) -> usize {
    _IO_wfile_xsputn(f, b, n)
}
#[no_mangle]
pub unsafe extern "C" fn _IO_wdefault_pbackfail(f: *mut FILE, c: u32) -> u32 {
    if c == WEOF { _IO_sungetwc(f) } else { ungetwc(c, f) }
}
#[no_mangle]
pub unsafe extern "C" fn _IO_sputbackwc(f: *mut FILE, c: u32) -> u32 {
    let r = ungetwc(c, f);
    if r != WEOF {
        (*f).flags &= !F_EOF;
    }
    r
}
/// One character back: past all bytes of its UTF-8
#[no_mangle]
pub unsafe extern "C" fn _IO_sungetwc(f: *mut FILE) -> u32 {
    let mut p = (*f).read_ptr;
    loop {
        if p <= (*f).read_base {
            return WEOF;
        }
        p = p.sub(1);
        if *p & 0xc0 != 0x80 {
            break;
        }
    }
    (*f).read_ptr = p;
    __wunderflow(f)
}

// --- markers: places in the input to come back to ------------------------------------------------------------------------------------------

#[repr(C)]
pub struct Marker {
    next: *mut Marker,
    file: *mut FILE,
    /// From the start of the buffer; below 0, from the end of what is kept before it
    pos: c_int,
}
/// Where the stream is, counted the same way
unsafe fn here(f: *mut FILE) -> c_int {
    if (*f).flags & F_IN_BACKUP != 0 { -((*f).read_end as usize as isize - (*f).read_ptr as usize as isize) as c_int } else { ((*f).read_ptr as usize - (*f).read_base as usize) as c_int }
}
#[no_mangle]
pub unsafe extern "C" fn _IO_init_marker(m: *mut Marker, f: *mut FILE) {
    (*m).file = f;
    _IO_switch_to_get_mode(f);
    (*m).pos = here(f);
    (*m).next = (*f).markers.cast();
    (*f).markers = m.cast();
}
#[no_mangle]
pub unsafe extern "C" fn _IO_remove_marker(m: *mut Marker) {
    if (*m).file.is_null() {
        return;
    }
    let mut at = ptr::addr_of_mut!((*(*m).file).markers).cast::<*mut Marker>();
    while !(*at).is_null() {
        if *at == m {
            *at = (*m).next;
            return;
        }
        at = ptr::addr_of_mut!((**at).next);
    }
}
#[no_mangle]
pub unsafe extern "C" fn _IO_marker_difference(a: *const Marker, b: *const Marker) -> c_int {
    (*a).pos - (*b).pos
}
/// How far the marker is from where the stream is
#[no_mangle]
pub unsafe extern "C" fn _IO_marker_delta(m: *const Marker) -> c_int {
    if (*m).file.is_null() { -1 } else { (*m).pos - here((*m).file) }
}
#[no_mangle]
pub unsafe extern "C" fn _IO_seekmark(f: *mut FILE, m: *mut Marker, _delete: c_int) -> c_int {
    if (*m).file != f {
        return EOF;
    }
    if (*m).pos >= 0 {
        if (*f).flags & F_IN_BACKUP != 0 {
            leave_backup(f);
        }
        (*f).read_ptr = (*f).read_base.add((*m).pos as usize);
    } else {
        if (*f).flags & F_IN_BACKUP == 0 {
            enter_backup(f);
        }
        (*f).read_ptr = (*f).read_end.offset((*m).pos as isize);
    }
    0
}
/// The buffer is about to be filled again: keep what the markers point at.
pub unsafe fn save_for_markers(f: *mut FILE) {
    let len = (*f).read_end as usize - (*f).read_base as usize;
    let mut least = len as isize;
    let mut m = (*f).markers.cast::<Marker>();
    while !m.is_null() {
        least = least.min((*m).pos as isize);
        m = (*m).next;
    }
    let old = &mut (*own(f)).backup;
    let mut new = old.split_off(old.len().saturating_sub((-least).max(0) as usize).min(old.len()));
    let now = if len > 0 { core::slice::from_raw_parts((*f).read_base, len) } else { &[] };
    new.extend_from_slice(&now[least.max(0) as usize..]);
    *old = new;
    let mut m = (*f).markers.cast::<Marker>();
    while !m.is_null() {
        (*m).pos -= len as c_int;
        m = (*m).next;
    }
}
#[no_mangle]
pub unsafe extern "C" fn _IO_unsave_markers(f: *mut FILE) {
    (*f).markers = ptr::null_mut();
    _IO_free_backup_area(f);
}
#[no_mangle]
pub unsafe extern "C" fn _IO_free_backup_area(f: *mut FILE) {
    if (*f).flags & F_IN_BACKUP != 0 {
        leave_backup(f);
    }
    (*own(f)).backup = Vec::new();
}
#[no_mangle]
pub unsafe extern "C" fn _IO_free_wbackup_area(f: *mut FILE) {
    _IO_free_backup_area(f);
}
#[no_mangle]
pub unsafe extern "C" fn _IO_switch_to_wbackup_area(f: *mut FILE) {
    if (*f).flags & F_IN_BACKUP == 0 {
        enter_backup(f);
    }
}
#[no_mangle]
pub unsafe extern "C" fn _IO_switch_to_main_wget_area(f: *mut FILE) {
    if (*f).flags & F_IN_BACKUP != 0 {
        leave_backup(f);
    }
}
#[no_mangle]
pub unsafe extern "C" fn _IO_init_wmarker(m: *mut Marker, f: *mut FILE) {
    _IO_init_marker(m, f);
}
#[no_mangle]
pub unsafe extern "C" fn _IO_seekwmark(f: *mut FILE, m: *mut Marker, delete: c_int) -> c_int {
    _IO_seekmark(f, m, delete)
}
#[no_mangle]
pub unsafe extern "C" fn _IO_unsave_wmarkers(f: *mut FILE) {
    _IO_unsave_markers(f);
}
/// As _IO_marker_delta, but in characters
#[no_mangle]
pub unsafe extern "C" fn _IO_wmarker_delta(m: *const Marker) -> c_int {
    let f = (*m).file;
    if f.is_null() {
        return -1;
    }
    let (from, to) = ((*m).pos.min(here(f)), (*m).pos.max(here(f)));
    // The bytes between the two: some may be in front of the buffer.
    let (base, len) = if (*f).flags & F_IN_BACKUP != 0 { ((*own(f)).saved.0, (*own(f)).saved.2 as usize - (*own(f)).saved.0 as usize) } else { ((*f).read_base, (*f).read_end as usize - (*f).read_base as usize) };
    let back = &(*own(f)).backup;
    let n = (from..to).filter(|i| {
        let c = if *i < 0 { back.get((back.len() as isize + *i as isize) as usize).copied() } else { ((*i as usize) < len).then(|| *base.add(*i as usize)) };
        c.is_some_and(|c| c & 0xc0 != 0x80)
    }).count() as c_int;
    if (*m).pos < here(f) { -n } else { n }
}
/// The first of all markers, or `end` if there is none before it; counted from the start of the buffer
#[no_mangle]
pub unsafe extern "C" fn _IO_least_wmarker(f: *mut FILE, end: *const u8) -> isize {
    let mut least = (end as isize - (*f).read_base as isize) / 4;
    let mut m = (*f).markers.cast::<Marker>();
    while !m.is_null() {
        least = least.min((*m).pos as isize);
        m = (*m).next;
    }
    least
}

// --- streams that are only memory ---------------------------------------------------------------------------------------------------------------

/// Read and write `size` bytes at b (0: a text up to its NUL; negative: as far as memory goes). With
/// `start`, what is before it can be read already and writing goes on there.
#[no_mangle]
pub unsafe extern "C" fn _IO_str_init_static(f: *mut FILE, b: *mut u8, size: c_int, start: *mut u8) {
    let end = match size {
        0 => b.add(fl::mem::cstrlen(b)),
        n if n > 0 => b.add(n as usize),
        _ => usize::MAX as *mut u8,
    };
    (*own(f)).kind = Kind::Str;
    _IO_setb(f, b, end, 1);
    ((*f).write_base, (*f).read_base, (*f).read_ptr) = (b, b, b);
    if start.is_null() {
        ((*f).write_ptr, (*f).write_end, (*f).read_end) = (b, b, end);
    } else {
        ((*f).write_ptr, (*f).write_end, (*f).read_end) = (start, end, start);
    }
}
#[no_mangle]
pub unsafe extern "C" fn _IO_str_init_readonly(f: *mut FILE, b: *const u8, size: c_int) {
    _IO_str_init_static(f, b.cast_mut(), size, ptr::null_mut());
    (*f).flags |= F_NO_WRITES;
}
/// Make the buffer longer: only possible if it is the stream's own.
unsafe fn longer(f: *mut FILE, need: usize) -> bool {
    if (*f).flags & F_USER_BUF != 0 {
        return false;
    }
    let old = (*f).buf_base;
    let len = (*f).buf_end as usize - old as usize;
    let new = need.max(2 * len + 100);
    let b = fl::malloc::icalloc(1, new);
    if b.is_null() {
        return false;
    }
    if len > 0 {
        ptr::copy_nonoverlapping(old, b, len);
    }
    let moved = |p: *mut u8| b.add(p as usize - old as usize);
    ((*f).read_base, (*f).read_ptr, (*f).read_end) = (moved((*f).read_base), moved((*f).read_ptr), moved((*f).read_end));
    ((*f).write_base, (*f).write_ptr) = (b, moved((*f).write_ptr));
    _IO_setb(f, b, b.add(new), 0);
    (*own(f)).owns_buf = true;
    (*f).write_end = (*f).buf_end;
    true
}
#[no_mangle]
pub unsafe extern "C" fn _IO_str_overflow(f: *mut FILE, c: c_int) -> c_int {
    let flush = c == EOF;
    if (*f).flags & F_NO_WRITES != 0 {
        return if flush { 0 } else { EOF };
    }
    if (*f).flags & F_TIED != 0 && (*f).flags & F_CURRENTLY_PUTTING == 0 {
        (*f).flags |= F_CURRENTLY_PUTTING;
        (*f).write_ptr = (*f).read_ptr;
        (*f).read_ptr = (*f).read_end;
    }
    let pos = (*f).write_ptr as usize - (*f).write_base as usize;
    if pos >= (*f).buf_end as usize - (*f).buf_base as usize + usize::from(flush) && !longer(f, pos + 1) {
        return EOF;
    }
    if !flush {
        *(*f).write_ptr = c as u8;
        (*f).write_ptr = (*f).write_ptr.add(1);
    }
    if (*f).write_ptr > (*f).read_end {
        (*f).read_end = (*f).write_ptr;
    }
    c
}
#[no_mangle]
pub unsafe extern "C" fn _IO_str_underflow(f: *mut FILE) -> c_int {
    if (*f).write_ptr > (*f).read_end {
        (*f).read_end = (*f).write_ptr;
    }
    if (*f).flags & F_TIED != 0 && (*f).flags & F_CURRENTLY_PUTTING != 0 {
        (*f).flags &= !F_CURRENTLY_PUTTING;
        (*f).read_ptr = (*f).write_ptr;
        (*f).write_ptr = (*f).write_end;
    }
    if (*f).read_ptr < (*f).read_end { (*(*f).read_ptr).into() } else { EOF }
}
/// mode: 1 for reading, 2 for writing, 0 only says where we are
#[no_mangle]
pub unsafe extern "C" fn _IO_str_seekoff(f: *mut FILE, o: off, whence: c_int, mut mode: c_int) -> off {
    let putting = (*f).flags & F_CURRENTLY_PUTTING != 0;
    if mode == 0 && (*f).flags & F_TIED != 0 {
        mode = if putting { 2 } else { 1 };
    }
    let (read, write) = ((*f).read_ptr as off - (*f).read_base as off, (*f).write_ptr as off - (*f).write_base as off);
    if mode == 0 {
        return if putting { write } else { read };
    }
    let size = ((*f).write_ptr.max((*f).read_end)) as off - (*f).read_base as off;
    let mut r = -1;
    for (bit, at) in [(1, read), (2, write)] {
        if mode & bit == 0 {
            continue;
        }
        let base = match whence {
            0 => 0,
            1 => at,
            _ => size,
        };
        let Some(new) = base.checked_add(o).filter(|n| *n >= 0) else {
            fl::errno::set(22);
            return -1;
        };
        if new > (*f).buf_end as off - (*f).buf_base as off && !longer(f, new as usize) {
            return -1;
        }
        if bit == 1 {
            (*f).read_ptr = (*f).read_base.add(new as usize);
            (*f).read_end = (*f).read_base.add(size as usize);
        } else {
            (*f).write_ptr = (*f).write_base.add(new as usize);
        }
        r = new;
    }
    r
}
#[no_mangle]
pub unsafe extern "C" fn _IO_str_pbackfail(f: *mut FILE, c: c_int) -> c_int {
    if (*f).flags & F_NO_WRITES != 0 && c != EOF {
        return EOF;
    }
    _IO_default_pbackfail(f, c)
}
