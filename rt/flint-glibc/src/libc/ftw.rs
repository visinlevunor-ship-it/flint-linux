//! ftw and nftw: call a function for everything below a directory.

use crate::fl;
use crate::fl::sys::{sc1, sc2, sc3, sc4};
use alloc::vec::Vec;

type c_int = i32;
type Stat = [u64; 18];
type Old = unsafe extern "C" fn(*const u8, *const Stat, c_int) -> c_int;
type New = unsafe extern "C" fn(*const u8, *const Stat, c_int, *mut [c_int; 2]) -> c_int;

const PHYS: c_int = 1;
const MOUNT: c_int = 2;
const CHDIR: c_int = 4;
const DEPTH: c_int = 8;
const ACTION: c_int = 16;

const FILE: c_int = 0;
const DIR: c_int = 1;
const UNREADABLE: c_int = 2;
const NO_STAT: c_int = 3;
const LINK: c_int = 4;
const DIR_AFTER: c_int = 5;
const DANGLING: c_int = 6;

const AT_CWD: usize = -100isize as usize;
const EACCES: isize = -13;
const ENOENT: isize = -2;

struct Walk<'a> {
    call: &'a mut dyn FnMut(&[u8], &Stat, c_int, [c_int; 2]) -> c_int,
    flags: c_int,
    device: u64,
    /// Directories already seen, when links are followed.
    seen: Vec<(u64, u64)>,
    path: Vec<u8>,
}
/// Stop, with this result.
type Stop = Result<(), c_int>;

fn failed(e: isize) -> Stop {
    fl::errno::set(-e as c_int);
    Err(-1)
}
impl Walk<'_> {
    fn tell(&mut self, st: &Stat, kind: c_int, base: usize, level: c_int) -> Result<c_int, c_int> {
        self.path.push(0);
        let r = (self.call)(&self.path, st, kind, [base as c_int, level]);
        self.path.pop();
        if self.flags & ACTION != 0 {
            // 0 go on, 1 stop, 2 not into this directory, 3 no more of this one
            if r == 1 { Err(1) } else { Ok(r) }
        } else if r == 0 {
            Ok(0)
        } else {
            Err(r)
        }
    }
    /// What `path` is. With CHDIR the last part is looked up from the current directory.
    unsafe fn visit(&mut self, base: usize, level: c_int) -> Result<c_int, c_int> {
        let mut st: Stat = [0; 18];
        let from = if self.flags & CHDIR != 0 { base } else { 0 };
        self.path.push(0);
        let name = self.path.as_ptr().add(from) as usize;
        let link = 0x100;
        let mut r = sc4(262, AT_CWD, name, st.as_mut_ptr() as usize, if self.flags & PHYS != 0 { link } else { 0 });
        let mut dangling = false;
        if r == ENOENT && self.flags & PHYS == 0 {
            r = sc4(262, AT_CWD, name, st.as_mut_ptr() as usize, link);
            dangling = r == 0;
        }
        self.path.pop();
        if r < 0 {
            if r != EACCES && r != ENOENT || level == 0 {
                failed(r)?;
            }
            return self.tell(&st, NO_STAT, base, level);
        }
        let (dev, ino, mode) = (st[0], st[1], st[3] as u32 & 0o170000);
        if level == 0 {
            self.device = dev;
        }
        if self.flags & MOUNT != 0 && dev != self.device {
            return Ok(0);
        }
        if mode != 0o040000 {
            let kind = if mode != 0o120000 { FILE } else if dangling { DANGLING } else { LINK };
            return self.tell(&st, kind, base, level);
        }
        if self.flags & PHYS == 0 {
            if self.seen.contains(&(dev, ino)) {
                return Ok(0);
            }
            self.seen.push((dev, ino));
        }
        self.directory(&st, base, level)
    }
    unsafe fn directory(&mut self, st: &Stat, base: usize, level: c_int) -> Result<c_int, c_int> {
        let from = if self.flags & CHDIR != 0 { base } else { 0 };
        self.path.push(0);
        let fd = sc4(257, AT_CWD, self.path.as_ptr().add(from) as usize, 0o2200000, 0);
        self.path.pop();
        if fd < 0 {
            if fd == EACCES {
                return self.tell(st, UNREADABLE, base, level);
            }
            failed(fd)?;
        }
        let names = entries(fd as usize);
        let r = self.inside(st, base, level, fd as usize, names);
        sc1(fl::sys::CLOSE, fd as usize);
        r
    }
    unsafe fn inside(&mut self, st: &Stat, base: usize, level: c_int, fd: usize, names: Vec<Vec<u8>>) -> Result<c_int, c_int> {
        if self.flags & DEPTH == 0 {
            let r = self.tell(st, DIR, base, level)?;
            if self.flags & ACTION != 0 && r != 0 {
                return Ok(if r == 2 { 0 } else { r });
            }
        }
        let mut back = -1;
        if self.flags & CHDIR != 0 {
            back = sc4(257, AT_CWD, b".\0".as_ptr() as usize, 0o2200000, 0);
            let r = sc1(81, fd);
            if r < 0 {
                sc1(fl::sys::CLOSE, back as usize);
                failed(r)?;
            }
        }
        let len = self.path.len();
        if self.path.last() != Some(&b'/') {
            self.path.push(b'/');
        }
        let start = self.path.len();
        let mut result = Ok(0);
        for n in names {
            self.path.truncate(start);
            self.path.extend_from_slice(&n);
            result = self.visit(start, level + 1);
            match result {
                Ok(3) if self.flags & ACTION != 0 => {
                    result = Ok(0);
                    break;
                }
                Ok(_) => {}
                Err(_) => break,
            }
        }
        self.path.truncate(len);
        if back >= 0 {
            sc1(81, back as usize);
            sc1(fl::sys::CLOSE, back as usize);
        }
        result?;
        if self.flags & DEPTH != 0 { self.tell(st, DIR_AFTER, base, level) } else { Ok(0) }
    }
}
/// The names in a directory, in its own order, without . and ..
unsafe fn entries(fd: usize) -> Vec<Vec<u8>> {
    let mut v = Vec::new();
    let mut b = alloc::vec![0u64; 4096];
    loop {
        let n = sc3(217, fd, b.as_mut_ptr() as usize, b.len() * 8);
        if n <= 0 {
            return v;
        }
        let p = b.as_ptr().cast::<u8>();
        let mut at = 0;
        while at < n as usize {
            let size = usize::from(*p.add(at + 16).cast::<u16>());
            let name = fl::mem::cstr(p.add(at + 19));
            if name != b"." && name != b".." {
                v.push(name.to_vec());
            }
            at += size;
        }
    }
}
unsafe fn run(dir: *const u8, flags: c_int, call: &mut dyn FnMut(&[u8], &Stat, c_int, [c_int; 2]) -> c_int) -> c_int {
    let mut path = fl::mem::cstr(dir).to_vec();
    if path.is_empty() {
        fl::errno::set(2);
        return -1;
    }
    while path.len() > 1 && path.last() == Some(&b'/') {
        path.pop();
    }
    let base = path.iter().rposition(|c| *c == b'/').map_or(0, |i| if path.len() > 1 { i + 1 } else { 0 });
    let home = sc4(257, AT_CWD, b".\0".as_ptr() as usize, 0o2200000, 0);
    let mut w = Walk { call, flags, device: 0, seen: Vec::new(), path };
    if flags & CHDIR != 0 && base > 0 {
        let mut parent = w.path[..base].to_vec();
        parent.push(0);
        let r = sc1(80, parent.as_ptr() as usize);
        if r < 0 {
            fl::errno::set(-r as c_int);
            return -1;
        }
    }
    let r = w.visit(base, 0);
    if flags & CHDIR != 0 {
        sc1(81, home as usize);
    }
    if home >= 0 {
        sc2(fl::sys::CLOSE, home as usize, 0);
    }
    match r {
        Err(e) => e,
        Ok(_) => 0,
    }
}
// How many directories may be open at once (the third argument) does not matter: few are.
#[no_mangle]
pub unsafe extern "C" fn nftw(dir: *const u8, f: New, _fds: c_int, flags: c_int) -> c_int {
    if flags & !(PHYS | MOUNT | CHDIR | DEPTH | ACTION) != 0 {
        fl::errno::set(22);
        return -1;
    }
    run(dir, flags, &mut |p, st, kind, mut at| f(p.as_ptr(), st, kind, &mut at))
}
#[no_mangle]
pub unsafe extern "C" fn ftw(dir: *const u8, f: Old, _fds: c_int) -> c_int {
    // The older interface knows fewer kinds.
    run(dir, 0, &mut |p, st, kind, _| {
        let kind = match kind {
            LINK => FILE,
            DIR_AFTER => DIR,
            DANGLING => NO_STAT,
            k => k,
        };
        f(p.as_ptr(), st, kind)
    })
}
