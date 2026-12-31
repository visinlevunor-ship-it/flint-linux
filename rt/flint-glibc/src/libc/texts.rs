//! The texts for errors and signals, word for word glibc's: some programs look for them.

use super::gettext;
use core::ffi::c_void;
use core::ptr;

type c_char = u8;
type c_int = i32;

#[repr(transparent)]
pub struct Texts<const N: usize>([*const c_char; N]);
// SAFETY: constants.
unsafe impl<const N: usize> Sync for Texts<N> {}

#[no_mangle]
pub static _sys_errlist: Texts<135> = Texts([
    b"Success\0".as_ptr(), b"Operation not permitted\0".as_ptr(), b"No such file or directory\0".as_ptr(), b"No such process\0".as_ptr(),
    b"Interrupted system call\0".as_ptr(), b"Input/output error\0".as_ptr(), b"No such device or address\0".as_ptr(),
    b"Argument list too long\0".as_ptr(), b"Exec format error\0".as_ptr(), b"Bad file descriptor\0".as_ptr(), b"No child processes\0".as_ptr(),
    b"Resource temporarily unavailable\0".as_ptr(), b"Cannot allocate memory\0".as_ptr(), b"Permission denied\0".as_ptr(), b"Bad address\0".as_ptr(),
    b"Block device required\0".as_ptr(), b"Device or resource busy\0".as_ptr(), b"File exists\0".as_ptr(), b"Invalid cross-device link\0".as_ptr(),
    b"No such device\0".as_ptr(), b"Not a directory\0".as_ptr(), b"Is a directory\0".as_ptr(), b"Invalid argument\0".as_ptr(),
    b"Too many open files in system\0".as_ptr(), b"Too many open files\0".as_ptr(), b"Inappropriate ioctl for device\0".as_ptr(),
    b"Text file busy\0".as_ptr(), b"File too large\0".as_ptr(), b"No space left on device\0".as_ptr(), b"Illegal seek\0".as_ptr(),
    b"Read-only file system\0".as_ptr(), b"Too many links\0".as_ptr(), b"Broken pipe\0".as_ptr(), b"Numerical argument out of domain\0".as_ptr(),
    b"Numerical result out of range\0".as_ptr(), b"Resource deadlock avoided\0".as_ptr(), b"File name too long\0".as_ptr(),
    b"No locks available\0".as_ptr(), b"Function not implemented\0".as_ptr(), b"Directory not empty\0".as_ptr(),
    b"Too many levels of symbolic links\0".as_ptr(), ptr::null(), b"No message of desired type\0".as_ptr(), b"Identifier removed\0".as_ptr(),
    b"Channel number out of range\0".as_ptr(), b"Level 2 not synchronized\0".as_ptr(), b"Level 3 halted\0".as_ptr(), b"Level 3 reset\0".as_ptr(),
    b"Link number out of range\0".as_ptr(), b"Protocol driver not attached\0".as_ptr(), b"No CSI structure available\0".as_ptr(),
    b"Level 2 halted\0".as_ptr(), b"Invalid exchange\0".as_ptr(), b"Invalid request descriptor\0".as_ptr(), b"Exchange full\0".as_ptr(),
    b"No anode\0".as_ptr(), b"Invalid request code\0".as_ptr(), b"Invalid slot\0".as_ptr(), ptr::null(), b"Bad font file format\0".as_ptr(),
    b"Device not a stream\0".as_ptr(), b"No data available\0".as_ptr(), b"Timer expired\0".as_ptr(), b"Out of streams resources\0".as_ptr(),
    b"Machine is not on the network\0".as_ptr(), b"Package not installed\0".as_ptr(), b"Object is remote\0".as_ptr(),
    b"Link has been severed\0".as_ptr(), b"Advertise error\0".as_ptr(), b"Srmount error\0".as_ptr(), b"Communication error on send\0".as_ptr(),
    b"Protocol error\0".as_ptr(), b"Multihop attempted\0".as_ptr(), b"RFS specific error\0".as_ptr(), b"Bad message\0".as_ptr(),
    b"Value too large for defined data type\0".as_ptr(), b"Name not unique on network\0".as_ptr(), b"File descriptor in bad state\0".as_ptr(),
    b"Remote address changed\0".as_ptr(), b"Can not access a needed shared library\0".as_ptr(), b"Accessing a corrupted shared library\0".as_ptr(),
    b".lib section in a.out corrupted\0".as_ptr(), b"Attempting to link in too many shared libraries\0".as_ptr(),
    b"Cannot exec a shared library directly\0".as_ptr(), b"Invalid or incomplete multibyte or wide character\0".as_ptr(),
    b"Interrupted system call should be restarted\0".as_ptr(), b"Streams pipe error\0".as_ptr(), b"Too many users\0".as_ptr(),
    b"Socket operation on non-socket\0".as_ptr(), b"Destination address required\0".as_ptr(), b"Message too long\0".as_ptr(),
    b"Protocol wrong type for socket\0".as_ptr(), b"Protocol not available\0".as_ptr(), b"Protocol not supported\0".as_ptr(),
    b"Socket type not supported\0".as_ptr(), b"Operation not supported\0".as_ptr(), b"Protocol family not supported\0".as_ptr(),
    b"Address family not supported by protocol\0".as_ptr(), b"Address already in use\0".as_ptr(), b"Cannot assign requested address\0".as_ptr(),
    b"Network is down\0".as_ptr(), b"Network is unreachable\0".as_ptr(), b"Network dropped connection on reset\0".as_ptr(),
    b"Software caused connection abort\0".as_ptr(), b"Connection reset by peer\0".as_ptr(), b"No buffer space available\0".as_ptr(),
    b"Transport endpoint is already connected\0".as_ptr(), b"Transport endpoint is not connected\0".as_ptr(),
    b"Cannot send after transport endpoint shutdown\0".as_ptr(), b"Too many references: cannot splice\0".as_ptr(), b"Connection timed out\0".as_ptr(),
    b"Connection refused\0".as_ptr(), b"Host is down\0".as_ptr(), b"No route to host\0".as_ptr(), b"Operation already in progress\0".as_ptr(),
    b"Operation now in progress\0".as_ptr(), b"Stale file handle\0".as_ptr(), b"Structure needs cleaning\0".as_ptr(),
    b"Not a XENIX named type file\0".as_ptr(), b"No XENIX semaphores available\0".as_ptr(), b"Is a named type file\0".as_ptr(),
    b"Remote I/O error\0".as_ptr(), b"Disk quota exceeded\0".as_ptr(), b"No medium found\0".as_ptr(), b"Wrong medium type\0".as_ptr(),
    b"Operation canceled\0".as_ptr(), b"Required key not available\0".as_ptr(), b"Key has expired\0".as_ptr(), b"Key has been revoked\0".as_ptr(),
    b"Key was rejected by service\0".as_ptr(), b"Owner died\0".as_ptr(), b"State not recoverable\0".as_ptr(),
    b"Operation not possible due to RF-kill\0".as_ptr(), b"Memory page has hardware error\0".as_ptr(), ptr::null(),
]);
#[no_mangle]
pub static _sys_nerr: c_int = 135;
#[no_mangle]
pub static _sys_siglist: Texts<65> = Texts([
    ptr::null(), b"Hangup\0".as_ptr(), b"Interrupt\0".as_ptr(), b"Quit\0".as_ptr(), b"Illegal instruction\0".as_ptr(),
    b"Trace/breakpoint trap\0".as_ptr(), b"Aborted\0".as_ptr(), b"Bus error\0".as_ptr(), b"Floating point exception\0".as_ptr(), b"Killed\0".as_ptr(),
    b"User defined signal 1\0".as_ptr(), b"Segmentation fault\0".as_ptr(), b"User defined signal 2\0".as_ptr(), b"Broken pipe\0".as_ptr(),
    b"Alarm clock\0".as_ptr(), b"Terminated\0".as_ptr(), b"Stack fault\0".as_ptr(), b"Child exited\0".as_ptr(), b"Continued\0".as_ptr(),
    b"Stopped (signal)\0".as_ptr(), b"Stopped\0".as_ptr(), b"Stopped (tty input)\0".as_ptr(), b"Stopped (tty output)\0".as_ptr(),
    b"Urgent I/O condition\0".as_ptr(), b"CPU time limit exceeded\0".as_ptr(), b"File size limit exceeded\0".as_ptr(),
    b"Virtual timer expired\0".as_ptr(), b"Profiling timer expired\0".as_ptr(), b"Window changed\0".as_ptr(), b"I/O possible\0".as_ptr(),
    b"Power failure\0".as_ptr(), b"Bad system call\0".as_ptr(),
    ptr::null(), ptr::null(), ptr::null(), ptr::null(), ptr::null(), ptr::null(), ptr::null(), ptr::null(), ptr::null(), ptr::null(), ptr::null(), ptr::null(), ptr::null(), ptr::null(), ptr::null(), ptr::null(), ptr::null(), ptr::null(), ptr::null(), ptr::null(), ptr::null(), ptr::null(), ptr::null(), ptr::null(), ptr::null(), ptr::null(), ptr::null(), ptr::null(), ptr::null(), ptr::null(), ptr::null(), ptr::null(), ptr::null(),
]);
#[no_mangle]
pub static sys_sigabbrev: Texts<65> = Texts([
    ptr::null(), b"HUP\0".as_ptr(), b"INT\0".as_ptr(), b"QUIT\0".as_ptr(), b"ILL\0".as_ptr(), b"TRAP\0".as_ptr(), b"ABRT\0".as_ptr(),
    b"BUS\0".as_ptr(), b"FPE\0".as_ptr(), b"KILL\0".as_ptr(), b"USR1\0".as_ptr(), b"SEGV\0".as_ptr(), b"USR2\0".as_ptr(), b"PIPE\0".as_ptr(),
    b"ALRM\0".as_ptr(), b"TERM\0".as_ptr(), b"STKFLT\0".as_ptr(), b"CHLD\0".as_ptr(), b"CONT\0".as_ptr(), b"STOP\0".as_ptr(), b"TSTP\0".as_ptr(),
    b"TTIN\0".as_ptr(), b"TTOU\0".as_ptr(), b"URG\0".as_ptr(), b"XCPU\0".as_ptr(), b"XFSZ\0".as_ptr(), b"VTALRM\0".as_ptr(), b"PROF\0".as_ptr(),
    b"WINCH\0".as_ptr(), b"POLL\0".as_ptr(), b"PWR\0".as_ptr(), b"SYS\0".as_ptr(),
    ptr::null(), ptr::null(), ptr::null(), ptr::null(), ptr::null(), ptr::null(), ptr::null(), ptr::null(), ptr::null(), ptr::null(), ptr::null(), ptr::null(), ptr::null(), ptr::null(), ptr::null(), ptr::null(), ptr::null(), ptr::null(), ptr::null(), ptr::null(), ptr::null(), ptr::null(), ptr::null(), ptr::null(), ptr::null(), ptr::null(), ptr::null(), ptr::null(), ptr::null(), ptr::null(), ptr::null(), ptr::null(), ptr::null(),
]);

unsafe fn error(e: c_int) -> *const c_char {
    usize::try_from(e).ok().and_then(|i| _sys_errlist.0.get(i)).copied().unwrap_or(ptr::null())
}
unsafe fn signal(s: c_int, l: &Texts<65>) -> *const c_char {
    usize::try_from(s).ok().and_then(|i| l.0.get(i)).copied().unwrap_or(ptr::null())
}
/// In the user's language, if there are translations of glibc's texts
unsafe fn translated(t: *const c_char) -> *mut c_char {
    gettext::dcgettext(gettext::_libc_intl_domainname.as_ptr(), t, 5)
}
/// A text with a number in it, in memory of this thread's own
unsafe fn numbered(fmt: &[u8], n: c_int) -> *mut c_char {
    extern "C" {
        fn snprintf(b: *mut c_char, n: usize, f: *const c_char, ...) -> c_int;
    }
    let b = ptr::addr_of_mut!((*crate::fl::tls::current()).text).cast::<c_char>();
    snprintf(b, 64, translated(fmt.as_ptr()), n);
    b
}
#[no_mangle]
pub unsafe extern "C" fn strerror(e: c_int) -> *mut c_char {
    let t = error(e);
    if t.is_null() { numbered(b"Unknown error %d\0", e) } else { translated(t) }
}
#[no_mangle]
pub unsafe extern "C" fn strerror_l(e: c_int, _l: *mut c_void) -> *mut c_char {
    strerror(e)
}
/// GNU's: only a text that is not a constant is written to `buf`.
#[no_mangle]
pub unsafe extern "C" fn strerror_r(e: c_int, buf: *mut c_char, n: usize) -> *mut c_char {
    if error(e).is_null() {
        copy(strerror(e), buf, n);
        return buf;
    }
    strerror(e)
}
unsafe fn copy(t: *const c_char, buf: *mut c_char, n: usize) -> bool {
    let t = crate::fl::mem::cstr(t);
    if n > 0 {
        let k = t.len().min(n - 1);
        ptr::copy_nonoverlapping(t.as_ptr(), buf, k);
        *buf.add(k) = 0;
    }
    t.len() < n
}
/// POSIX's: 0, EINVAL or ERANGE
#[no_mangle]
pub unsafe extern "C" fn __xpg_strerror_r(e: c_int, buf: *mut c_char, n: usize) -> c_int {
    let fits = copy(strerror(e), buf, n);
    if error(e).is_null() {
        22
    } else if fits {
        0
    } else {
        34
    }
}
#[no_mangle]
pub unsafe extern "C" fn strerrordesc_np(e: c_int) -> *const c_char {
    error(e)
}
#[no_mangle]
pub unsafe extern "C" fn strsignal(s: c_int) -> *mut c_char {
    let t = signal(s, &_sys_siglist);
    if !t.is_null() {
        return translated(t);
    }
    // The first two real-time signals are the C library's own.
    if (34..=64).contains(&s) { numbered(b"Real-time signal %d\0", s - 34) } else { numbered(b"Unknown signal %d\0", s) }
}
#[no_mangle]
pub unsafe extern "C" fn sigdescr_np(s: c_int) -> *const c_char {
    signal(s, &_sys_siglist)
}
#[no_mangle]
pub unsafe extern "C" fn sigabbrev_np(s: c_int) -> *const c_char {
    signal(s, &sys_sigabbrev)
}

#[no_mangle]
pub unsafe extern "C" fn gai_strerror(e: c_int) -> *const c_char {
    let t: &[u8] = match e {
        0 => b"Success\0",
        -1 => b"Bad value for ai_flags\0",
        -2 => b"Name or service not known\0",
        -3 => b"Temporary failure in name resolution\0",
        -4 => b"Non-recoverable failure in name resolution\0",
        -5 => b"No address associated with hostname\0",
        -6 => b"ai_family not supported\0",
        -7 => b"ai_socktype not supported\0",
        -8 => b"Servname not supported for ai_socktype\0",
        -9 => b"Address family for hostname not supported\0",
        -10 => b"Memory allocation failure\0",
        -11 => b"System error\0",
        -12 => b"Result too large for supplied buffer\0",
        -100 => b"Processing request in progress\0",
        -101 => b"Request canceled\0",
        -102 => b"Request not canceled\0",
        -103 => b"All requests done\0",
        -104 => b"Interrupted by a signal\0",
        -105 => b"Parameter string not correctly encoded\0",
        _ => b"Unknown error\0",
    };
    translated(t.as_ptr())
}

/// Tell people about a signal: "WHO: Segmentation fault (Address not mapped to object [0x10])"
#[no_mangle]
pub unsafe extern "C" fn psiginfo(info: *const c_int, who: *const c_char) {
    extern "C" {
        fn snprintf(b: *mut c_char, n: usize, f: *const c_char, ...) -> c_int;
    }
    let (sig, code) = (*info, *info.add(2));
    let mut o = alloc::vec::Vec::new();
    if !who.is_null() && *who != 0 {
        o.extend_from_slice(crate::fl::mem::cstr(who));
        o.extend_from_slice(b": ");
    }
    let mut b = [0u8; 128];
    let name = signal(sig, &_sys_siglist);
    if name.is_null() && !(34..=64).contains(&sig) {
        o.extend_from_slice(alloc::format!("Unknown signal {sig}\n").as_bytes());
    } else {
        match sig {
            34 => o.extend_from_slice(b"SIGRTMIN"),
            35..=48 => o.extend_from_slice(alloc::format!("SIGRTMIN+{}", sig - 34).as_bytes()),
            49..=63 => o.extend_from_slice(alloc::format!("SIGRTMAX-{}", 64 - sig).as_bytes()),
            64 => o.extend_from_slice(b"SIGRTMAX"),
            _ => o.extend_from_slice(crate::fl::mem::cstr(strsignal(sig))),
        }
        o.extend_from_slice(b" (");
        let special: &[&str] = match sig {
            4 => &["Illegal opcode", "Illegal operand", "Illegal addressing mode", "Illegal trap", "Privileged opcode", "Privileged register", "Coprocessor error", "Internal stack error"],
            8 => &["Integer divide by zero", "Integer overflow", "Floating-point divide by zero", "Floating-point overflow", "Floating-point underflow", "Floating-poing inexact result", "Invalid floating-point operation", "Subscript out of range"],
            11 => &["Address not mapped to object", "Invalid permissions for mapped object"],
            7 => &["Invalid address alignment", "Nonexisting physical address", "Object-specific hardware error"],
            5 => &["Process breakpoint", "Process trace trap"],
            17 => &["Child has exited", "Child has terminated abnormally and did not create a core file", "Child has terminated abnormally and created a core file", "Traced child has trapped", "Child has stopped", "Stopped child has continued"],
            29 => &["Data input available", "Output buffers available", "Input message available", "I/O error", "High priority input available", "Device disconnected"],
            _ => &[],
        };
        let general = match code {
            0 => "Signal sent by kill()",
            -1 => "Signal sent by sigqueue()",
            -2 => "Signal generated by the expiration of a timer",
            -3 => "Signal generated by the arrival of a message on an empty message queue",
            -4 => "Signal generated by the completion of an asynchronous I/O request",
            -5 => "Signal generated by the completion of an I/O request",
            -6 => "Signal sent by tkill()",
            -60 => "Signal generated by the completion of an asynchronous name lookup request",
            0x80 => "Signal sent by the kernel",
            _ => "",
        };
        let what = usize::try_from(code - 1).ok().and_then(|i| special.get(i)).copied().unwrap_or(general);
        if what.is_empty() {
            o.extend_from_slice(alloc::format!("{code} ").as_bytes());
        } else {
            o.extend_from_slice(what.as_bytes());
            o.push(b' ');
        }
        let (pid, uid, status) = (i64::from(*info.add(4)), i64::from(*info.add(5)), *info.add(6));
        let n = match sig {
            4 | 7 | 8 | 11 => snprintf(b.as_mut_ptr(), 128, b"[%p])\n\0".as_ptr(), info.add(4).cast::<usize>().read()),
            17 => snprintf(b.as_mut_ptr(), 128, b"%ld %d %ld)\n\0".as_ptr(), pid, status, uid),
            29 => snprintf(b.as_mut_ptr(), 128, b"%ld)\n\0".as_ptr(), info.add(4).cast::<i64>().read()),
            _ => snprintf(b.as_mut_ptr(), 128, b"%ld %ld)\n\0".as_ptr(), pid, uid),
        };
        o.extend_from_slice(&b[..n.max(0) as usize]);
    }
    super::stdio::put_bytes(super::stdio::stderr_file(), &o);
}
