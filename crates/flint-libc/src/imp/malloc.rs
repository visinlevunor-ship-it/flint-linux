//! malloc, free, calloc, realloc, posix_memalign.
//!
//! Small blocks (up to 16 KiB) come from 64 KiB spans, one size class per span, with no
//! per-block header: `free` finds a block's span by rounding its address down to 64 KiB.
//! A span that empties is returned to the kernel (one per class is kept for reuse), so a
//! program's heap shrinks when it frees memory. Larger blocks are their own mapping, with a
//! header in the same 64 KiB-aligned position. One lock guards everything.

use crate::imp::{errno, lock::Lock, sys};
use core::ptr;

const SPAN: usize = 64 * 1024;
const HDR: usize = 64; // span header size (keeps blocks 16- and 64-byte aligned)
const MAX_SMALL: usize = 16 * 1024;
const NCLASS: usize = 8 + 4 * 7;
const KIND_SMALL: u32 = 0x5a11_0001;
const KIND_LARGE: u32 = 0x5a11_0002;

#[repr(C)]
struct Span {
    kind: u32,
    class: u32,
    used: u32,
    capacity: u32,
    free: *mut Free,
    bump: usize, // next never-used block, as an offset from the span
    next: *mut Span,
    prev: *mut Span,
    large_map: usize, // for large blocks: the whole mapping
}

struct Free {
    next: *mut Free,
}

struct Class {
    partial: *mut Span, // spans with room
    spare: *mut Span,   // one empty span kept for reuse
}

static LOCK: Lock = Lock::new();
const EMPTY: Class = Class { partial: ptr::null_mut(), spare: ptr::null_mut() };
static mut CLASSES: [Class; NCLASS] = [EMPTY; NCLASS];

/// Size classes: 16..128 in steps of 16, then four steps per doubling up to 16 KiB.
/// What the heap holds: pages for small blocks and how many of their bytes are in use, large blocks
/// and their bytes, and the most there ever was of these two.
#[derive(Clone, Copy)]
pub struct Totals {
    pub small_pages: usize,
    pub small_used: usize,
    pub small_free_blocks: usize,
    pub large: usize,
    pub large_bytes: usize,
    pub most_large: usize,
    pub most_large_bytes: usize,
    pub spare: usize,
}
static mut TOTALS: Totals = Totals { small_pages: 0, small_used: 0, small_free_blocks: 0, large: 0, large_bytes: 0, most_large: 0, most_large_bytes: 0, spare: 0 };
/// glibc's M_PERTURB: fill new blocks with the opposite of this byte, and freed ones with it.
pub static mut PERTURB: u8 = 0;

pub fn totals() -> Totals {
    let _g = LOCK.guard();
    // SAFETY: under the lock.
    unsafe {
        let mut t = TOTALS;
        for class in (*ptr::addr_of!(CLASSES)).iter() {
            t.spare += if class.spare.is_null() { 0 } else { SPAN };
            let mut s = class.partial;
            while !s.is_null() {
                t.small_free_blocks += ((*s).capacity - (*s).used) as usize;
                s = (*s).next;
            }
        }
        t
    }
}
/// Give back to the kernel what is only kept in reserve. True if there was anything.
pub fn trim() -> bool {
    let _g = LOCK.guard();
    let mut any = false;
    // SAFETY: under the lock; a spare span has no blocks in use.
    unsafe {
        for c in &mut *ptr::addr_of_mut!(CLASSES) {
            if !c.spare.is_null() {
                sys::sc2(sys::MUNMAP, c.spare as usize, SPAN);
                c.spare = ptr::null_mut();
                TOTALS.small_pages -= SPAN;
                any = true;
            }
        }
    }
    any
}

fn class_size(c: usize) -> usize {
    if c < 8 {
        (c + 1) * 16
    } else {
        let k = c - 8; // 0.. : doubling d = k / 4, step s = k % 4
        let base = 128usize << (k / 4);
        base + (base / 4) * (k % 4 + 1)
    }
}

fn class_of(n: usize) -> usize {
    if n <= 128 {
        return if n == 0 { 0 } else { (n - 1) / 16 };
    }
    // find the doubling: 128 < n <= 16384
    let mut base = 128usize;
    let mut d = 0;
    while n > base * 2 {
        base *= 2;
        d += 1;
    }
    let step = base / 4;
    let s = (n - base).div_ceil(step) - 1; // 0..=3
    8 + d * 4 + s
}

unsafe fn map_aligned(size: usize) -> *mut u8 {
    let total = size + SPAN;
    let p = sys::sc6(sys::MMAP, 0, total, 3, 0x22, usize::MAX, 0);
    if p < 0 {
        return ptr::null_mut();
    }
    let p = p as usize;
    let a = (p + SPAN - 1) & !(SPAN - 1);
    if a > p {
        sys::sc2(sys::MUNMAP, p, a - p);
    }
    let end = a + size;
    if p + total > end {
        sys::sc2(sys::MUNMAP, end, p + total - end);
    }
    a as *mut u8
}

unsafe fn unlink(head: *mut *mut Span, s: *mut Span) {
    if !(*s).prev.is_null() {
        (*(*s).prev).next = (*s).next;
    } else if *head == s {
        *head = (*s).next;
    }
    if !(*s).next.is_null() {
        (*(*s).next).prev = (*s).prev;
    }
    (*s).next = ptr::null_mut();
    (*s).prev = ptr::null_mut();
}

unsafe fn push(head: *mut *mut Span, s: *mut Span) {
    (*s).prev = ptr::null_mut();
    (*s).next = *head;
    if !(*head).is_null() {
        (**head).prev = s;
    }
    *head = s;
}

unsafe fn alloc_small(c: usize) -> *mut u8 {
    let cl = &mut (*ptr::addr_of_mut!(CLASSES))[c];
    let mut s = cl.partial;
    if s.is_null() {
        if !cl.spare.is_null() {
            s = cl.spare;
            cl.spare = ptr::null_mut();
        } else {
            let m = map_aligned(SPAN);
            if m.is_null() {
                return ptr::null_mut();
            }
            s = m as *mut Span;
            TOTALS.small_pages += SPAN;
            let size = class_size(c);
            *s = Span {
                kind: KIND_SMALL,
                class: c as u32,
                used: 0,
                capacity: ((SPAN - HDR) / size) as u32,
                free: ptr::null_mut(),
                bump: HDR,
                next: ptr::null_mut(),
                prev: ptr::null_mut(),
                large_map: 0,
            };
        }
        push(&mut cl.partial, s);
    }
    let b: *mut u8 = if !(*s).free.is_null() {
        let f = (*s).free;
        (*s).free = (*f).next;
        f as *mut u8
    } else {
        let b = (s as usize + (*s).bump) as *mut u8;
        (*s).bump += class_size(c);
        b
    };
    (*s).used += 1;
    TOTALS.small_used += class_size(c);
    if (*s).used == (*s).capacity {
        unlink(&mut cl.partial, s);
    }
    b
}

unsafe fn free_small(s: *mut Span, p: *mut u8) {
    let c = (*s).class as usize;
    let size = class_size(c);
    // the block's start (p may point inside it, after posix_memalign)
    let b = s as usize + HDR + (p as usize - s as usize - HDR) / size * size;
    let cl = &mut (*ptr::addr_of_mut!(CLASSES))[c];
    let was_full = (*s).used == (*s).capacity;
    let f = b as *mut Free;
    (*f).next = (*s).free;
    (*s).free = f;
    (*s).used -= 1;
    TOTALS.small_used -= size;
    if was_full {
        push(&mut cl.partial, s);
    }
    if (*s).used == 0 {
        unlink(&mut cl.partial, s);
        if cl.spare.is_null() {
            // keep it, reset so it hands out fresh (zero) blocks from the start again
            (*s).free = ptr::null_mut();
            (*s).bump = HDR;
            sys::sc3(sys::MADVISE, s as usize + 4096, SPAN - 4096, 4 /* MADV_DONTNEED */);
            cl.spare = s;
        } else {
            sys::sc2(sys::MUNMAP, s as usize, SPAN);
            TOTALS.small_pages -= SPAN;
        }
    }
}

unsafe fn alloc_large(n: usize, align: usize) -> *mut u8 {
    let off = (HDR).max(align);
    let Some(total) = n.checked_add(off).map(|t| (t + 4095) & !4095) else { return ptr::null_mut() };
    let m = map_aligned(total);
    if m.is_null() {
        return ptr::null_mut();
    }
    let s = m as *mut Span;
    (*s).kind = KIND_LARGE;
    (*s).large_map = total;
    {
        let _g = LOCK.guard();
        TOTALS.large += 1;
        TOTALS.large_bytes += total;
        TOTALS.most_large = TOTALS.most_large.max(TOTALS.large);
        TOTALS.most_large_bytes = TOTALS.most_large_bytes.max(TOTALS.large_bytes);
    }
    m.add(off)
}

/// Blocks aligned to 64 KiB or more begin where a header would be, so they are kept in a list. (No
/// other block has an address like that.)
struct Aligned {
    at: usize,
    size: usize,
    next: *mut Aligned,
}
static mut ALIGNED: *mut Aligned = ptr::null_mut();
unsafe fn alloc_aligned(n: usize, align: usize) -> *mut u8 {
    let Some(size) = n.max(1).checked_add(4095).map(|s| s & !4095) else { return ptr::null_mut() };
    let Some(total) = size.checked_add(align) else { return ptr::null_mut() };
    let note = imalloc(core::mem::size_of::<Aligned>()).cast::<Aligned>();
    let m = sys::sc6(sys::MMAP, 0, total, 3, 0x22, usize::MAX, 0);
    if note.is_null() || m < 0 {
        ifree(note.cast());
        return ptr::null_mut();
    }
    let (m, at) = (m as usize, (m as usize + align - 1) & !(align - 1));
    if at > m {
        sys::sc2(sys::MUNMAP, m, at - m);
    }
    if m + total > at + size {
        sys::sc2(sys::MUNMAP, at + size, m + total - at - size);
    }
    let _g = LOCK.guard();
    *note = Aligned { at, size, next: ALIGNED };
    ALIGNED = note;
    TOTALS.large += 1;
    TOTALS.large_bytes += size;
    at as *mut u8
}
/// The size of such a block; with `take` it is removed from the list.
unsafe fn aligned(p: *mut u8, take: bool) -> Option<usize> {
    let mut found = ptr::null_mut();
    let size;
    {
        let _g = LOCK.guard();
        let mut slot = ptr::addr_of_mut!(ALIGNED);
        while !(*slot).is_null() && (**slot).at != p as usize {
            slot = ptr::addr_of_mut!((**slot).next);
        }
        let a = *slot;
        size = a.as_ref()?.size;
        if take {
            *slot = (*a).next;
            found = a;
            TOTALS.large -= 1;
            TOTALS.large_bytes -= size;
        }
    }
    ifree(found.cast());
    Some(size)
}

unsafe fn span_of(p: *mut u8) -> *mut Span {
    (p as usize & !(SPAN - 1)) as *mut Span
}

/// Usable size of a live block.
unsafe fn usable(p: *mut u8) -> usize {
    if p as usize % SPAN == 0 {
        return aligned(p, false).unwrap_or(0);
    }
    let s = span_of(p);
    if (*s).kind == KIND_LARGE {
        s as usize + (*s).large_map - p as usize
    } else {
        let size = class_size((*s).class as usize);
        let b = s as usize + HDR + (p as usize - s as usize - HDR) / size * size;
        b + size - p as usize
    }
}

/// malloc for the C library's own use: never interposed by a program's malloc (flint-glibc's
/// loader keeps its data here; the program's own allocator may not be ready yet).
pub unsafe fn imalloc(n: usize) -> *mut u8 {
    let p = if n <= MAX_SMALL {
        let _g = LOCK.guard();
        alloc_small(class_of(n))
    } else {
        alloc_large(n, 16)
    };
    if p.is_null() {
        errno::set(errno::ENOMEM);
    } else if PERTURB != 0 {
        ptr::write_bytes(p, !PERTURB, n);
    }
    p
}

#[no_mangle]
pub unsafe extern "C" fn malloc(n: usize) -> *mut u8 {
    imalloc(n)
}

/// The malloc a program frees with `free`: for memory the C library hands out (getcwd(NULL),
/// realpath). A glibc program may bring its own allocator (Firefox does); flint-glibc's
/// loader points this at whichever malloc the program uses.
pub static mut USER_MALLOC: unsafe extern "C" fn(usize) -> *mut u8 = malloc;

pub unsafe fn umalloc(n: usize) -> *mut u8 {
    USER_MALLOC(n)
}

#[no_mangle]
pub unsafe extern "C" fn free(p: *mut u8) {
    ifree(p)
}

pub unsafe fn ifree(p: *mut u8) {
    if p.is_null() {
        return;
    }
    if p as usize % SPAN == 0 {
        match aligned(p, true) {
            Some(size) => sys::sc2(sys::MUNMAP, p as usize, size),
            None => crate::imp::start::abort(),
        };
        return;
    }
    let s = span_of(p);
    if PERTURB != 0 && matches!((*s).kind, KIND_SMALL | KIND_LARGE) {
        ptr::write_bytes(p, PERTURB, usable(p));
    }
    match (*s).kind {
        KIND_SMALL => {
            let _g = LOCK.guard();
            free_small(s, p)
        }
        KIND_LARGE => {
            let bytes = (*s).large_map;
            sys::sc2(sys::MUNMAP, s as usize, bytes);
            let _g = LOCK.guard();
            TOTALS.large -= 1;
            TOTALS.large_bytes -= bytes;
        }
        _ => crate::imp::start::abort(), // not ours: heap corruption or a bad pointer
    }
}

#[no_mangle]
pub unsafe extern "C" fn calloc(n: usize, size: usize) -> *mut u8 {
    icalloc(n, size)
}

pub unsafe fn icalloc(n: usize, size: usize) -> *mut u8 {
    let Some(total) = n.checked_mul(size) else {
        errno::set(errno::ENOMEM);
        return ptr::null_mut();
    };
    let p = imalloc(total);
    if !p.is_null() && (total <= MAX_SMALL || PERTURB != 0) {
        // large blocks are fresh mappings, already zero
        ptr::write_bytes(p, 0, total);
    }
    p
}

#[no_mangle]
pub unsafe extern "C" fn realloc(p: *mut u8, n: usize) -> *mut u8 {
    irealloc(p, n)
}

pub unsafe fn irealloc(p: *mut u8, n: usize) -> *mut u8 {
    if p.is_null() {
        return imalloc(n);
    }
    // realloc(p, 0) shrinks to an empty block and returns it, as musl does: programs check
    // for NULL to mean out of memory (Xorg's reallocarray of zero elements, say)
    let have = usable(p);
    // stays in place when it still fits and does not waste more than half the block
    let large = p as usize % SPAN != 0 && (*span_of(p)).kind == KIND_LARGE;
    if n <= have && (large && n > MAX_SMALL || n * 2 > have || have <= 16) {
        return p;
    }
    let q = imalloc(n);
    if q.is_null() {
        return q;
    }
    ptr::copy_nonoverlapping(p, q, have.min(n));
    ifree(p);
    q
}

#[no_mangle]
pub unsafe extern "C" fn posix_memalign(out: *mut *mut u8, align: usize, n: usize) -> i32 {
    if !align.is_power_of_two() || align < 8 {
        return errno::EINVAL;
    }
    let p = if align <= 16 {
        imalloc(n)
    } else if align >= SPAN {
        alloc_aligned(n, align)
    } else if n + align <= MAX_SMALL {
        // a block big enough to hold an aligned run of n bytes; free() finds its start
        let b = imalloc(n + align);
        if b.is_null() {
            b
        } else {
            ((b as usize + align - 1) & !(align - 1)) as *mut u8
        }
    } else {
        alloc_large(n, align)
    };
    if p.is_null() {
        return errno::ENOMEM;
    }
    *out = p;
    0
}

#[no_mangle]
pub unsafe extern "C" fn aligned_alloc(align: usize, n: usize) -> *mut u8 {
    let mut p = ptr::null_mut();
    if posix_memalign(&mut p, align, n) != 0 {
        return ptr::null_mut();
    }
    p
}

#[no_mangle]
pub unsafe extern "C" fn malloc_usable_size(p: *mut u8) -> usize {
    if p.is_null() {
        0
    } else {
        usable(p)
    }
}

/// fork takes the heap lock first, so no other thread is half-way through changing the
/// heap when the child's copy is made.
pub fn lock_for_fork() {
    LOCK.lock();
}

pub fn unlock_after_fork(child: bool) {
    if child {
        LOCK.reset();
    } else {
        LOCK.unlock();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn realloc_keeps_contents_and_handles_zero() {
        unsafe {
            let p = malloc(40);
            assert!(!p.is_null());
            for i in 0..40 {
                *p.add(i) = i as u8;
            }
            let q = realloc(p, 20_000); // small to large
            assert!(!q.is_null());
            assert!((0..40).all(|i| *q.add(i) == i as u8));
            let r = realloc(q, 10); // large to small
            assert!((0..10).all(|i| *r.add(i) == i as u8));
            // zero bytes: a valid (empty) block, not NULL, which callers take for no memory
            let z = realloc(r, 0);
            assert!(!z.is_null());
            free(z);
            let big = malloc(100_000);
            let z = realloc(big, 0);
            assert!(!z.is_null());
            free(z);
        }
    }
}
