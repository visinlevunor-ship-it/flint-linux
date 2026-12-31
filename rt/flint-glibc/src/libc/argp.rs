//! argp: glibc's parser for program arguments, which writes --help and --usage by itself.

use super::printf::{RawVa, Va};
use super::start;
use super::stdio::{self, FILE};
use super::util::{self, LongOpt};
use crate::fl;
use alloc::vec::Vec;
use core::cmp::Ordering;
use core::ffi::c_void;
use core::ptr;

type c_char = u8;
type c_int = i32;
type P = *mut c_void;

#[repr(C)]
pub struct Opt {
    name: *const c_char,
    key: c_int,
    arg: *const c_char,
    flags: c_int,
    doc: *const c_char,
    group: c_int,
}
type Parser = unsafe extern "C" fn(c_int, *mut c_char, *mut State) -> c_int;
#[repr(C)]
pub struct Argp {
    options: *const Opt,
    parser: Option<Parser>,
    args_doc: *const c_char,
    doc: *const c_char,
    children: *const Child,
    help_filter: Option<unsafe extern "C" fn(c_int, *const c_char, P) -> *mut c_char>,
    domain: *const c_char,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Child {
    argp: *const Argp,
    flags: c_int,
    header: *const c_char,
    group: c_int,
}
#[repr(C)]
pub struct State {
    root: *const Argp,
    argc: c_int,
    argv: *mut *mut c_char,
    next: c_int,
    flags: u32,
    arg_num: u32,
    quoted: c_int,
    input: P,
    child_inputs: *mut P,
    hook: P,
    name: *mut c_char,
    err_stream: *mut FILE,
    out_stream: *mut FILE,
    pstate: *mut Run,
}

// What an option is like
const ARG_OPTIONAL: c_int = 1;
const HIDDEN: c_int = 2;
const ALIAS: c_int = 4;
const DOC: c_int = 8;
const NO_USAGE: c_int = 16;

// How to parse
const PARSE_ARGV0: u32 = 1;
const NO_ERRS: u32 = 2;
const NO_ARGS: u32 = 4;
const IN_ORDER: u32 = 8;
const NO_HELP: u32 = 16;
const NO_EXIT: u32 = 32;
const LONG_ONLY: u32 = 64;

// Keys for the parser and the help filter
const KEY_ARG: c_int = 0;
const KEY_END: c_int = 0x100_0001;
const KEY_NO_ARGS: c_int = 0x100_0002;
const KEY_INIT: c_int = 0x100_0003;
const KEY_SUCCESS: c_int = 0x100_0004;
const KEY_ERROR: c_int = 0x100_0005;
const KEY_ARGS: c_int = 0x100_0006;
const KEY_FINI: c_int = 0x100_0007;
const HELP_PRE_DOC: c_int = 0x200_0001;
const HELP_POST_DOC: c_int = 0x200_0002;
const HELP_HEADER: c_int = 0x200_0003;
const HELP_EXTRA: c_int = 0x200_0004;
const HELP_DUP_NOTE: c_int = 0x200_0005;
const HELP_ARGS_DOC: c_int = 0x200_0006;

// Which help
const H_USAGE: u32 = 1;
const H_SHORT_USAGE: u32 = 2;
const H_SEE: u32 = 4;
const H_LONG: u32 = 8;
const H_PRE_DOC: u32 = 0x10;
const H_POST_DOC: u32 = 0x20;
const H_BUGS: u32 = 0x40;
const H_LONG_ONLY: u32 = 0x80;
const H_EXIT_ERR: u32 = 0x100;
const H_EXIT_OK: u32 = 0x200;
const H_STD_ERR: u32 = H_SEE | H_EXIT_ERR;
const H_STD_USAGE: u32 = H_SHORT_USAGE | H_SEE | H_EXIT_ERR;
const H_STD_HELP: u32 = H_SHORT_USAGE | H_LONG | H_EXIT_OK | H_PRE_DOC | H_POST_DOC | H_BUGS;

const UNKNOWN: c_int = 7; // E2BIG
const EINVAL: c_int = 22;

type Hook = Option<unsafe extern "C" fn(*mut FILE, *mut State)>;
#[no_mangle]
pub static mut argp_program_version: *const c_char = ptr::null();
#[no_mangle]
pub static mut argp_program_version_hook: Hook = None;
#[no_mangle]
pub static mut argp_program_bug_address: *const c_char = ptr::null();
#[no_mangle]
pub static mut argp_err_exit_status: c_int = 64;
static mut VERSION: *mut *const c_char = ptr::addr_of_mut!(argp_program_version);
static mut VERSION_HOOK: *mut Hook = ptr::addr_of_mut!(argp_program_version_hook);
static mut BUGS: *mut *const c_char = ptr::addr_of_mut!(argp_program_bug_address);
static mut ERR_EXIT: *mut c_int = ptr::addr_of_mut!(argp_err_exit_status);
/// Programs set these by defining them.
pub unsafe fn bind(scope: &[*mut crate::loader::Dso]) {
    if let Some(a) = start::program_copy(scope, &[b"argp_program_version"]) {
        VERSION = a as _;
    }
    if let Some(a) = start::program_copy(scope, &[b"argp_program_version_hook"]) {
        VERSION_HOOK = a as _;
    }
    if let Some(a) = start::program_copy(scope, &[b"argp_program_bug_address"]) {
        BUGS = a as _;
    }
    if let Some(a) = start::program_copy(scope, &[b"argp_err_exit_status"]) {
        ERR_EXIT = a as _;
    }
}

impl Opt {
    fn has(&self, f: c_int) -> bool {
        self.flags & f != 0
    }
    fn short(&self) -> Option<u8> {
        (!self.has(DOC) && (0x20..0x7f).contains(&self.key)).then_some(self.key as u8)
    }
    fn is_end(&self) -> bool {
        self.key == 0 && self.name.is_null() && self.doc.is_null() && self.group == 0
    }
    unsafe fn long(&self) -> Option<&'static [u8]> {
        (!self.name.is_null()).then(|| fl::mem::cstr(self.name))
    }
}
unsafe fn options(a: *const Argp) -> &'static [Opt] {
    let o = (*a).options;
    if o.is_null() {
        return &[];
    }
    let n = (0..).find(|i| (*o.add(*i)).is_end()).unwrap_or(0);
    core::slice::from_raw_parts(o, n)
}
unsafe fn children(a: *const Argp) -> &'static [Child] {
    let c = (*a).children;
    if c.is_null() {
        return &[];
    }
    let n = (0..).find(|i| (*c.add(*i)).argp.is_null()).unwrap_or(0);
    core::slice::from_raw_parts(c, n)
}
unsafe fn text(p: *const c_char) -> Option<&'static [u8]> {
    (!p.is_null()).then(|| fl::mem::cstr(p))
}
unsafe fn short_name() -> *mut c_char {
    *start::PROGNAME
}

// --- the options every program has ----------------------------------------------------------------------

struct Shared<T>(T);
// SAFETY: never changes.
unsafe impl<T> Sync for Shared<T> {}
const fn opt(name: &'static [u8], key: c_int, arg: &'static [u8], flags: c_int, doc: &'static [u8], group: c_int) -> Opt {
    Opt { name: name.as_ptr(), key, arg: if arg.is_empty() { ptr::null() } else { arg.as_ptr() }, flags, doc: doc.as_ptr(), group }
}
const LAST: Opt = Opt { name: ptr::null(), key: 0, arg: ptr::null(), flags: 0, doc: ptr::null(), group: 0 };
static DEFAULT_OPTIONS: Shared<[Opt; 5]> = Shared([
    opt(b"help\0", b'?' as c_int, b"", 0, b"Give this help list\0", -1),
    opt(b"usage\0", -3, b"", 0, b"Give a short usage message\0", 0),
    opt(b"program-name\0", -2, b"NAME\0", HIDDEN, b"Set the program name\0", 0),
    opt(b"HANG\0", -4, b"SECS\0", ARG_OPTIONAL | HIDDEN, b"Hang for SECS seconds (default 3600)\0", 0),
    LAST,
]);
static VERSION_OPTIONS: Shared<[Opt; 2]> = Shared([opt(b"version\0", b'V' as c_int, b"", 0, b"Print program version\0", -1), LAST]);
const fn plain(options: *const Opt, parser: Parser) -> Argp {
    Argp { options, parser: Some(parser), args_doc: ptr::null(), doc: ptr::null(), children: ptr::null(), help_filter: None, domain: ptr::null() }
}
static DEFAULT_ARGP: Shared<Argp> = Shared(plain(DEFAULT_OPTIONS.0.as_ptr(), default_parser));
static VERSION_ARGP: Shared<Argp> = Shared(plain(VERSION_OPTIONS.0.as_ptr(), version_parser));

unsafe extern "C" fn default_parser(key: c_int, arg: *mut c_char, s: *mut State) -> c_int {
    match key {
        63 => argp_state_help(s, (*s).out_stream, H_STD_HELP),
        -3 => argp_state_help(s, (*s).out_stream, H_USAGE | H_EXIT_OK),
        -2 => {
            *start::PROGNAME_FULL = arg;
            let a = fl::mem::cstr(arg);
            *start::PROGNAME = arg.add(a.iter().rposition(|c| *c == b'/').map_or(0, |i| i + 1));
            (*s).name = short_name();
            if (*s).flags & (PARSE_ARGV0 | NO_ERRS) == PARSE_ARGV0 {
                *(*s).argv = arg;
            }
        }
        -4 => {
            let n = text(arg).map_or(3600, |a| a.iter().take_while(|c| c.is_ascii_digit()).fold(0i64, |n, c| (10 * n + i64::from(c - b'0')).min(1 << 31)));
            for _ in 0..n {
                let t = [1i64, 0];
                fl::sys::sc2(35, t.as_ptr() as usize, 0);
            }
        }
        _ => return UNKNOWN,
    }
    0
}
unsafe extern "C" fn version_parser(key: c_int, _: *mut c_char, s: *mut State) -> c_int {
    if key != b'V' as c_int {
        return UNKNOWN;
    }
    if let Some(h) = *VERSION_HOOK {
        h((*s).out_stream, s);
    } else if let Some(v) = text(*VERSION) {
        stdio::put_bytes((*s).out_stream, &[v, b"\n"].concat());
    } else {
        complain(s, b"(PROGRAM ERROR) No version known!?");
    }
    if (*s).flags & NO_EXIT == 0 {
        start::exit(0);
    }
    0
}

// --- parsing ------------------------------------------------------------------------------------------------

/// One argp of the tree, on its own.
struct Group {
    argp: *const Argp,
    parser: Option<Parser>,
    /// Where its options end in the list of short ones
    short_end: usize,
    processed: u32,
    parent: Option<usize>,
    parent_index: usize,
    input: P,
    child_inputs: Vec<P>,
    hook: P,
}
pub struct Run {
    groups: Vec<Group>,
    short: Vec<u8>,
    long: Vec<LongOpt>,
    getopt: util::Getopt,
    /// Are there still options to come?
    trying: bool,
    state: State,
}
/// The group number is above the option's own key.
const GROUP_SHIFT: u32 = 24;

impl Run {
    unsafe fn add(&mut self, a: *const Argp, parent: Option<usize>, index: usize) {
        let mut me = parent;
        let mut at = index;
        if !(*a).options.is_null() || (*a).parser.is_some() {
            let mut real = 0;
            let o = options(a);
            for (i, x) in o.iter().enumerate() {
                if !x.has(ALIAS) {
                    real = i;
                }
                let r = &o[real];
                if r.has(DOC) {
                    continue;
                }
                if let Some(c) = x.short() {
                    self.short.push(c);
                    if !r.arg.is_null() {
                        self.short.push(b':');
                        if r.has(ARG_OPTIONAL) {
                            self.short.push(b':');
                        }
                    }
                }
                if let Some(n) = x.long() {
                    if !self.long.iter().any(|l| !l.name.is_null() && fl::mem::cstr(l.name) == n) {
                        let has_arg = if r.arg.is_null() { 0 } else { 1 + c_int::from(r.has(ARG_OPTIONAL)) };
                        let key = if x.key != 0 { x.key } else { r.key };
                        let val = key & ((1 << GROUP_SHIFT) - 1) | ((self.groups.len() as c_int + 1) << GROUP_SHIFT);
                        self.long.push(LongOpt { name: x.name, has_arg, flag: ptr::null_mut(), val });
                    }
                }
            }
            self.groups.push(Group { argp: a, parser: (*a).parser, short_end: self.short.len(), processed: 0, parent, parent_index: index, input: ptr::null_mut(), child_inputs: alloc::vec![ptr::null_mut(); children(a).len()], hook: ptr::null_mut() });
            me = Some(self.groups.len() - 1);
            at = 0;
        }
        for c in children(a) {
            self.add(c.argp, me, at);
            at += 1;
        }
    }
    unsafe fn call(&mut self, g: usize, key: c_int, arg: *mut c_char) -> c_int {
        let Some(f) = self.groups[g].parser else { return UNKNOWN };
        let s = &mut self.state;
        let g = &mut self.groups[g];
        (s.hook, s.input, s.arg_num) = (g.hook, g.input, g.processed);
        s.child_inputs = if g.child_inputs.is_empty() { ptr::null_mut() } else { g.child_inputs.as_mut_ptr() };
        let hook = ptr::addr_of_mut!(g.hook);
        let e = f(key, arg, s);
        *hook = s.hook;
        e
    }
    unsafe fn next(&mut self) -> Result<c_int, bool> {
        if self.state.quoted != 0 && self.state.next < self.state.quoted {
            self.state.quoted = 0;
        }
        let mut opt = -1;
        if self.trying && self.state.quoted == 0 {
            self.getopt.optind = self.state.next;
            self.getopt.optopt = -1;
            opt = self.getopt.next(self.state.argc, self.state.argv, self.short.as_ptr(), self.long.as_ptr(), self.state.flags & LONG_ONLY != 0);
            self.state.next = self.getopt.optind;
            if opt == -1 {
                self.trying = false;
                if self.state.next > 1 && fl::mem::cstr(*self.state.argv.add(self.state.next as usize - 1)) == b"--" {
                    self.state.quoted = self.state.next;
                }
            } else if opt == b'?' as c_int && self.getopt.optopt != -1 {
                return Err(false);
            }
        }
        if opt == -1 {
            if self.state.next >= self.state.argc || self.state.flags & NO_ARGS != 0 {
                return Err(true);
            }
            opt = 1;
            self.getopt.optarg = *self.state.argv.add(self.state.next as usize);
            self.state.next += 1;
        }
        let arg = self.getopt.optarg;
        let e = if opt == 1 { self.argument(arg) } else { self.option(opt, arg) };
        if e == UNKNOWN { Err(opt == 1) } else { Ok(e) }
    }
    unsafe fn argument(&mut self, arg: *mut c_char) -> c_int {
        self.state.next -= 1;
        let index = self.state.next;
        for g in 0..self.groups.len() {
            self.state.next += 1;
            let mut key = KEY_ARG;
            let mut e = self.call(g, key, arg);
            if e == UNKNOWN {
                self.state.next -= 1;
                key = KEY_ARGS;
                e = self.call(g, key, ptr::null_mut());
            }
            if e == UNKNOWN {
                continue;
            }
            if e == 0 {
                if key == KEY_ARGS {
                    self.state.next = self.state.argc;
                }
                if self.state.next > index {
                    self.groups[g].processed += (self.state.next - index) as u32;
                } else {
                    self.trying = true;
                }
            }
            return e;
        }
        UNKNOWN
    }
    unsafe fn option(&mut self, opt: c_int, arg: *mut c_char) -> c_int {
        let group = opt >> GROUP_SHIFT;
        let mut e = UNKNOWN;
        if group == 0 {
            if let Some(at) = self.short.iter().position(|c| c_int::from(*c) == opt) {
                if let Some(g) = self.groups.iter().position(|g| g.short_end > at) {
                    e = self.call(g, opt, arg);
                }
            }
        } else {
            e = self.call(group as usize - 1, opt << 8 >> 8, arg);
        }
        if e == UNKNOWN {
            const BAD: &[u8] = b"(PROGRAM ERROR) Option should have been recognized!?";
            let m = if group == 0 {
                [b"-", &[opt as u8][..], b": ", BAD].concat()
            } else {
                let l = self.long.iter().find(|l| l.val == opt).and_then(|l| text(l.name));
                [b"--", l.unwrap_or(b"???"), b": ", BAD].concat()
            };
            complain(&mut self.state, &m);
        }
        e
    }
    /// The rest of the parsing: tell everybody how it went.
    unsafe fn finish(&mut self, mut e: c_int, only_arg: bool, end: *mut c_int) -> c_int {
        let n = self.groups.len();
        if e == UNKNOWN && only_arg {
            e = 0;
        }
        if e == 0 {
            if self.state.next == self.state.argc {
                for g in 0..n {
                    if self.groups[g].processed == 0 && matches!(e, 0 | UNKNOWN) {
                        e = self.call(g, KEY_NO_ARGS, ptr::null_mut());
                    }
                }
                for g in (0..n).rev() {
                    if matches!(e, 0 | UNKNOWN) {
                        e = self.call(g, KEY_END, ptr::null_mut());
                    }
                }
                if e == UNKNOWN {
                    e = 0;
                }
                if !end.is_null() {
                    *end = self.state.next;
                }
            } else if !end.is_null() {
                *end = self.state.next;
            } else {
                if self.state.flags & NO_ERRS == 0 && !self.state.err_stream.is_null() {
                    let m = [text(*self.state.argv).unwrap_or(b""), b": Too many arguments\n"].concat();
                    stdio::put_bytes(self.state.err_stream, &m);
                }
                e = UNKNOWN;
            }
        }
        if e != 0 {
            if e == UNKNOWN {
                argp_state_help(&self.state, self.state.err_stream, H_STD_ERR);
            }
            for g in 0..n {
                self.call(g, KEY_ERROR, ptr::null_mut());
            }
        } else {
            for g in (0..n).rev() {
                if matches!(e, 0 | UNKNOWN) {
                    e = self.call(g, KEY_SUCCESS, ptr::null_mut());
                }
            }
            if e == UNKNOWN {
                e = 0;
            }
        }
        for g in (0..n).rev() {
            self.call(g, KEY_FINI, ptr::null_mut());
        }
        if e == UNKNOWN { EINVAL } else { e }
    }
}

#[no_mangle]
pub unsafe extern "C" fn argp_parse(argp: *const Argp, argc: c_int, argv: *mut *mut c_char, flags: u32, end: *mut c_int, input: P) -> c_int {
    let child = |argp| Child { argp, flags: 0, header: ptr::null(), group: 0 };
    let mut top = Vec::new();
    let all;
    let mut root = argp;
    if flags & NO_HELP == 0 {
        if !argp.is_null() {
            top.push(child(argp));
        }
        top.push(child(&DEFAULT_ARGP.0));
        if !(*VERSION).is_null() || (*VERSION_HOOK).is_some() {
            top.push(child(&VERSION_ARGP.0));
        }
        top.push(child(ptr::null()));
        all = Argp { options: ptr::null(), parser: None, args_doc: ptr::null(), doc: ptr::null(), children: top.as_ptr(), help_filter: None, domain: ptr::null() };
        root = &all;
    }
    let mut short = Vec::new();
    if flags & IN_ORDER != 0 {
        short.push(b'-');
    } else if flags & NO_ARGS != 0 {
        short.push(b'+');
    }
    let state = State { root, argc, argv, next: 0, flags, arg_num: 0, quoted: 0, input: ptr::null_mut(), child_inputs: ptr::null_mut(), hook: ptr::null_mut(), name: ptr::null_mut(), err_stream: stdio::stderr_file(), out_stream: stdio::stdout_file(), pstate: ptr::null_mut() };
    let mut run = alloc::boxed::Box::new(Run { groups: Vec::new(), short, long: Vec::new(), getopt: util::Getopt::new(), trying: true, state });
    if !root.is_null() {
        run.add(root, None, 0);
    }
    run.short.push(0);
    run.long.push(LongOpt { name: ptr::null(), has_arg: 0, flag: ptr::null_mut(), val: 0 });
    run.state.pstate = &mut *run;
    // Every group gets its input from the one above it. The program's own argp is the first.
    let mut e = 0;
    if let Some(g) = run.groups.first_mut() {
        g.input = input;
    }
    for i in 0..run.groups.len() {
        if let Some(p) = run.groups[i].parent {
            let k = run.groups[i].parent_index;
            run.groups[i].input = run.groups[p].child_inputs.get(k).copied().unwrap_or(ptr::null_mut());
        }
        let g = &mut run.groups[i];
        if g.parser.is_none() && !g.child_inputs.is_empty() {
            g.child_inputs[0] = g.input;
        }
        e = run.call(i, KEY_INIT, ptr::null_mut());
        if !matches!(e, 0 | UNKNOWN) {
            return e;
        }
    }
    if e == UNKNOWN {
        e = 0;
    }
    let s = &mut run.state;
    if flags & NO_ERRS != 0 {
        run.getopt.opterr = 0;
        if flags & PARSE_ARGV0 != 0 {
            // getopt always skips the first one.
            s.argv = s.argv.sub(1);
            s.argc += 1;
        }
    } else {
        run.getopt.opterr = 1;
    }
    s.name = match if s.argv == argv && argc > 0 { *argv } else { ptr::null_mut() } {
        p if p.is_null() => short_name(),
        p => p.add(fl::mem::cstr(p).iter().rposition(|c| *c == b'/').map_or(0, |i| i + 1)),
    };
    let mut only_arg = false;
    while e == 0 {
        e = match run.next() {
            Ok(e) => e,
            Err(a) => {
                only_arg = a;
                UNKNOWN
            }
        };
    }
    run.finish(e, only_arg, end)
}

/// Find the input for `argp` from the parser's state.
unsafe fn input_of(argp: *const Argp, s: *const State) -> P {
    if s.is_null() || (*s).pstate.is_null() {
        return ptr::null_mut();
    }
    (&(*(*s).pstate).groups).iter().find(|g| ptr::eq(g.argp, argp)).map_or(ptr::null_mut(), |g| g.input)
}
#[no_mangle]
pub unsafe extern "C" fn _argp_input(argp: *const Argp, s: *const State) -> P {
    input_of(argp, s)
}
#[no_mangle]
pub unsafe extern "C" fn __argp_input(argp: *const Argp, s: *const State) -> P {
    input_of(argp, s)
}

// --- text in columns -----------------------------------------------------------------------------------------

/// Text that breaks its lines between words. Lines start at `left`, and at `wrap` after a break.
struct Page {
    buf: Vec<u8>,
    /// Up to where the text has its line breaks, and the column there
    done: usize,
    col: isize,
    left: usize,
    wrap: usize,
    right: usize,
}
fn blank(c: Option<&u8>) -> bool {
    matches!(c, Some(b' ' | b'\t'))
}
impl Page {
    fn put(&mut self, s: &[u8]) {
        self.buf.extend_from_slice(s);
    }
    fn update(&mut self) {
        let mut at = self.done;
        while at < self.buf.len() {
            if self.col == 0 && self.left != 0 {
                self.buf.splice(at..at, core::iter::repeat_n(b' ', self.left));
                at += self.left;
                self.col = self.left as isize;
            }
            self.col = self.col.max(0);
            let col = self.col as usize;
            let len = self.buf.len() - at;
            let nl = match self.buf[at..].iter().position(|c| *c == b'\n') {
                None if col + len < self.right => {
                    self.col += len as isize;
                    break;
                }
                None => self.buf.len(),
                Some(n) if col + n < self.right => {
                    self.col = 0;
                    at += n + 1;
                    continue;
                }
                Some(n) => at + n,
            };
            // Too long: go back from the right edge to where the last word begins.
            let edge = at + self.right.saturating_sub(col);
            let mut p = edge as isize;
            while p >= at as isize && !blank(self.buf.get(p as usize)) {
                p -= 1;
            }
            let mut next = (p + 1) as usize;
            let cut;
            if next > at {
                while p >= at as isize && blank(self.buf.get(p as usize)) {
                    p -= 1;
                }
                cut = (p + 1) as usize;
            } else {
                // One word longer than the line: it gets a line of its own.
                let mut p = edge;
                while p < nl && !blank(self.buf.get(p)) {
                    p += 1;
                }
                if p >= nl {
                    self.col = 0;
                    at = nl + 1;
                    continue;
                }
                cut = p;
                while blank(self.buf.get(p)) {
                    p += 1;
                }
                next = p;
            }
            let next = next.min(self.buf.len());
            self.buf.splice(cut..next, core::iter::once(b'\n').chain(core::iter::repeat_n(b' ', self.wrap)));
            at = cut + 1 + self.wrap;
            // Not 0, or the left margin would be added.
            self.col = if self.wrap > 0 { self.wrap as isize } else { -1 };
        }
        self.done = self.buf.len();
    }
    fn point(&mut self) -> usize {
        self.update();
        self.col.max(0) as usize
    }
    fn set_left(&mut self, n: usize) -> usize {
        self.update();
        core::mem::replace(&mut self.left, n)
    }
    fn set_wrap(&mut self, n: usize) -> usize {
        self.update();
        core::mem::replace(&mut self.wrap, n)
    }
    /// A space, or a new line if `n` characters do not fit any more.
    fn space(&mut self, n: usize) {
        let c = if self.point() + n >= self.right { b"\n" } else { b" " };
        self.put(c);
    }
    fn indent(&mut self, col: usize) {
        let n = col.saturating_sub(self.point());
        self.buf.extend(core::iter::repeat_n(b' ', n));
    }
}

// --- the list of options -----------------------------------------------------------------------------------------

/// The user's taste, from $ARGP_HELP_FMT
struct Style {
    dup_args: usize,
    dup_note: usize,
    short_col: usize,
    long_col: usize,
    doc_col: usize,
    text_col: usize,
    header_col: usize,
    usage_indent: usize,
    right: usize,
}
impl Style {
    unsafe fn get(s: *const State) -> Style {
        let mut u = Style { dup_args: 0, dup_note: 1, short_col: 2, long_col: 6, doc_col: 2, text_col: 29, header_col: 1, usage_indent: 12, right: 79 };
        let v = fl::env::getenv(b"ARGP_HELP_FMT\0".as_ptr());
        if v.is_null() {
            return u;
        }
        let v = fl::mem::cstr(v);
        let mut i = 0;
        let skip = |i: &mut usize| while v.get(*i).is_some_and(|c| c.is_ascii_whitespace()) { *i += 1 };
        while i < v.len() {
            skip(&mut i);
            if !v.get(i).is_some_and(|c| c.is_ascii_alphabetic()) {
                if i < v.len() {
                    fail(s, &[b"Garbage in ARGP_HELP_FMT: ", &v[i..]].concat());
                }
                break;
            }
            let n = v[i..].iter().take_while(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_')).count();
            let full = &v[i..i + n];
            let mut name = full;
            i += n;
            skip(&mut i);
            let mut val = 0;
            let mut unspecified = false;
            if matches!(v.get(i), None | Some(b',')) {
                unspecified = true;
                if let Some(r) = name.strip_prefix(b"no-") {
                    name = r;
                } else {
                    val = 1;
                }
            } else {
                if v[i] == b'=' {
                    i += 1;
                    skip(&mut i);
                }
                if v.get(i).is_some_and(u8::is_ascii_digit) {
                    while let Some(d) = v.get(i).filter(|c| c.is_ascii_digit()) {
                        val = (10 * val + usize::from(d - b'0')).min(1 << 30);
                        i += 1;
                    }
                    skip(&mut i);
                }
            }
            let (field, boolean) = match name {
                b"dup-args" => (&mut u.dup_args, true),
                b"dup-args-note" => (&mut u.dup_note, true),
                b"short-opt-col" => (&mut u.short_col, false),
                b"long-opt-col" => (&mut u.long_col, false),
                b"doc-opt-col" => (&mut u.doc_col, false),
                b"opt-doc-col" => (&mut u.text_col, false),
                b"header-col" => (&mut u.header_col, false),
                b"usage-indent" => (&mut u.usage_indent, false),
                b"rmargin" => (&mut u.right, false),
                _ => {
                    fail(s, &[full, b": Unknown ARGP_HELP_FMT parameter"].concat());
                    if v.get(i) == Some(&b',') {
                        i += 1;
                    }
                    continue;
                }
            };
            if unspecified && !boolean {
                fail(s, &[name, b": ARGP_HELP_FMT parameter requires a value"].concat());
            } else {
                *field = val;
            }
            if v.get(i) == Some(&b',') {
                i += 1;
            }
        }
        // A column must leave room for text.
        let c = &u;
        if [c.short_col, c.long_col, c.doc_col, c.text_col, c.header_col, c.usage_indent].iter().any(|x| *x >= c.right) {
            fail(s, b"ARGP_HELP_FMT: rmargin value is less than or equal to another column");
            return Style { dup_args: 0, dup_note: 1, short_col: 2, long_col: 6, doc_col: 2, text_col: 29, header_col: 1, usage_indent: 12, right: 79 };
        }
        u
    }
}
unsafe fn fail(s: *const State, m: &[u8]) {
    failure(s, 0, 0, Some(m));
}

/// A child argp with a header or a group of its own: its options stay together.
struct Cluster {
    header: Option<&'static [u8]>,
    index: usize,
    group: c_int,
    parent: Option<usize>,
    argp: *const Argp,
    depth: usize,
}
struct Entry {
    opts: &'static [Opt],
    /// The short options that are really this one's, not another's with the same letter
    short: Vec<u8>,
    group: c_int,
    cluster: Option<usize>,
    argp: *const Argp,
    ord: usize,
}
struct List {
    entries: Vec<Entry>,
    clusters: Vec<Cluster>,
    taken: Vec<u8>,
}
fn group_order(a: c_int, b: c_int) -> Ordering {
    // 0, 1, 2, ... and then ..., -2, -1
    if (a < 0) == (b < 0) { a.cmp(&b) } else { b.cmp(&a) }
}
impl Entry {
    /// Visible long names
    unsafe fn long(&self) -> impl Iterator<Item = (&'static Opt, &'static [u8])> {
        self.opts.iter().filter(|o| !o.has(HIDDEN)).filter_map(|o| o.long().map(|n| (o, n)))
    }
    fn real(&self) -> &'static Opt {
        &self.opts[0]
    }
    /// Every short option that belongs to this entry, visible or not
    fn shorts(&self) -> Vec<&'static Opt> {
        let mut left = self.short.iter().peekable();
        self.opts.iter().filter(|o| o.short().is_some_and(|c| left.next_if(|x| **x == c).is_some())).collect()
    }
}
impl List {
    unsafe fn add(&mut self, a: *const Argp, cluster: Option<usize>) {
        let o = options(a);
        let mut group = 0;
        let mut i = 0;
        while i < o.len() {
            let x = &o[i];
            let n = 1 + o[i + 1..].iter().take_while(|x| x.has(ALIAS)).count();
            group = if x.group != 0 { x.group } else { group + c_int::from(x.name.is_null() && x.key == 0) };
            let mut short = Vec::new();
            for c in o[i..i + n].iter().filter_map(Opt::short) {
                if !self.taken.contains(&c) {
                    self.taken.push(c);
                    short.push(c);
                }
            }
            let ord = self.entries.len();
            self.entries.push(Entry { opts: &o[i..i + n], short, group, cluster, argp: a, ord });
            i += n;
        }
        for (i, c) in children(a).iter().enumerate() {
            let mut cl = cluster;
            if c.group != 0 || !c.header.is_null() {
                let depth = cluster.map_or(0, |p| self.clusters[p].depth + 1);
                self.clusters.push(Cluster { header: text(c.header), index: i, group: c.group, parent: cluster, argp: a, depth });
                cl = Some(self.clusters.len() - 1);
            }
            self.add(c.argp, cl);
        }
    }
    unsafe fn set_group(&mut self, name: &[u8], group: c_int) {
        for e in &mut self.entries {
            if e.long().any(|l| l.1 == name) {
                e.group = group;
                break;
            }
        }
    }
    fn base(&self, mut c: usize) -> usize {
        while let Some(p) = self.clusters[c].parent {
            c = p;
        }
        c
    }
    /// Is `a` inside `b`, or the same?
    fn inside(&self, mut a: Option<usize>, b: usize) -> bool {
        while let Some(c) = a {
            if c == b {
                return true;
            }
            a = self.clusters[c].parent;
        }
        false
    }
    fn cluster_order(&self, a: usize, b: usize) -> Ordering {
        let (ca, cb) = (&self.clusters[a], &self.clusters[b]);
        if a == b {
            return Ordering::Equal;
        }
        if ca.depth != cb.depth {
            // What is not in a sub-cluster comes first.
            let (deep, flat) = if ca.depth > cb.depth { (a, b) } else { (b, a) };
            let mut d = deep;
            while self.clusters[d].depth > self.clusters[flat].depth {
                d = self.clusters[d].parent.unwrap_or(d);
            }
            let r = self.cluster_order(d, flat);
            let r = if r == Ordering::Equal { Ordering::Greater } else { r };
            return if deep == a { r } else { r.reverse() };
        }
        if let (Some(p), Some(q)) = (ca.parent, cb.parent) {
            if p != q {
                return self.cluster_order(p, q);
            }
        }
        group_order(ca.group, cb.group).then(ca.index.cmp(&cb.index))
    }
    unsafe fn order(&self, a: &Entry, b: &Entry) -> Ordering {
        let group = |e: &Entry| e.cluster.map_or(e.group, |c| self.clusters[self.base(c)].group);
        let mut r = group_order(group(a), group(b)).then(a.cluster.is_some().cmp(&b.cluster.is_some()));
        if let (Some(x), Some(y)) = (a.cluster, b.cluster) {
            r = r.then(self.cluster_order(x, y));
        }
        r = r.then(group_order(a.group, b.group));
        if r != Ordering::Equal {
            return r;
        }
        // The name to sort by. Documentation goes last, unless it looks like an option.
        let key = |e: &Entry| {
            let mut long = e.long().next().map(|l| l.1);
            let mut doc = false;
            if e.real().has(DOC) {
                if let Some(n) = long {
                    let n = n.trim_ascii_start();
                    doc = n.first() != Some(&b'-');
                    long = Some(&n[n.iter().take_while(|c| !c.is_ascii_alphanumeric()).count()..]);
                }
            }
            let short = e.shorts().iter().find(|o| !o.has(HIDDEN)).map(|o| o.key as u8);
            (doc, short, long)
        };
        let ((da, sa, la), (db, sb, lb)) = (key(a), key(b));
        let first = |s: Option<u8>, l: Option<&[u8]>| s.or(l.map(|l| l.first().copied().unwrap_or(0))).unwrap_or(0);
        let (fa, fb) = (first(sa, la), first(sb, lb));
        let fold = |l: &[u8]| l.to_ascii_lowercase();
        let mut r = da.cmp(&db).then(fa.to_ascii_lowercase().cmp(&fb.to_ascii_lowercase()));
        // What has no short option comes first, in the order of the names.
        r = r.then(sa.is_some().cmp(&sb.is_some()));
        if let (Some(x), Some(y), None, None) = (la, lb, sa, sb) {
            r = r.then(fold(x).cmp(&fold(y)));
        }
        r.then(fb.cmp(&fa)).then(a.ord.cmp(&b.ord))
    }
    unsafe fn sort(&mut self) {
        let mut e = core::mem::take(&mut self.entries);
        e.sort_by(|a, b| self.order(a, b));
        self.entries = e;
    }
}

struct Help {
    page: Page,
    style: Style,
    list: List,
    state: *const State,
    /// The entry before, whether groups are kept apart by an empty line, and whether the argument
    /// of an option was only shown once
    before: Option<usize>,
    apart: bool,
    dropped: bool,
}
/// Text that the program may change with its help filter; the text it returns is from malloc.
unsafe fn filter(doc: Option<&[u8]>, raw: *const c_char, key: c_int, argp: *const Argp, s: *const State) -> Option<Vec<u8>> {
    if let Some(f) = (!argp.is_null()).then(|| (*argp).help_filter).flatten() {
        let own;
        let p = match doc {
            None => ptr::null(),
            Some(_) if !raw.is_null() => raw,
            Some(d) => {
                own = [d, b"\0"].concat();
                own.as_ptr()
            }
        };
        let r = f(key, p, input_of(argp, s));
        if r.is_null() {
            return None;
        }
        let v = fl::mem::cstr(r).to_vec();
        if !ptr::eq(r, p) {
            super::umem::free(r.cast());
        }
        return Some(v);
    }
    doc.map(<[u8]>::to_vec)
}
impl Help {
    unsafe fn header(&mut self, h: *const c_char, argp: *const Argp) {
        if let Some(t) = filter(text(h), h, HELP_HEADER, argp, self.state) {
            if !t.is_empty() {
                if self.before.is_some() {
                    self.page.put(b"\n");
                }
                let c = self.style.header_col;
                self.page.indent(c);
                self.page.set_left(c);
                self.page.set_wrap(c);
                self.page.put(&t);
                self.page.set_left(0);
                self.page.put(b"\n");
            }
            self.apart = true;
        }
    }
    unsafe fn comma(&mut self, first: &mut bool, i: usize, col: usize) {
        if *first {
            let group = self.list.entries[i].group;
            if self.apart && self.before.is_some_and(|b| self.list.entries[b].group != group) {
                self.page.put(b"\n");
            }
            if let Some(c) = self.list.entries[i].cluster {
                let cl = &self.list.clusters[c];
                if let Some(h) = cl.header.filter(|h| !h.is_empty()) {
                    let new = match self.before {
                        None => true,
                        Some(b) => !self.list.inside(self.list.entries[b].cluster, c),
                    };
                    if new {
                        let argp = cl.argp;
                        let old = self.page.wrap;
                        self.header(h.as_ptr(), argp);
                        self.page.set_wrap(old);
                    }
                }
            }
            *first = false;
        } else {
            self.page.put(b", ");
        }
        self.page.indent(col);
    }
    unsafe fn arg(&mut self, o: &Opt, before: &[u8]) {
        if let Some(a) = text(o.arg) {
            let t = if o.has(ARG_OPTIONAL) { [b"[", before.trim_ascii(), a, b"]"].concat() } else { [before, a].concat() };
            self.page.put(&t);
        }
    }
    unsafe fn entry(&mut self, i: usize) {
        let real = self.list.entries[i].real();
        let argp = self.list.entries[i].argp;
        let (old_left, old_wrap) = (self.page.set_left(0), self.page.wrap);
        let long: Vec<_> = self.list.entries[i].long().collect();
        let mut first = true;
        self.page.set_wrap(self.style.short_col);
        for o in self.list.entries[i].shorts() {
            if o.has(HIDDEN) {
                continue;
            }
            self.comma(&mut first, i, self.style.short_col);
            self.page.put(&[b'-', o.key as u8]);
            if real.has(DOC) || long.is_empty() || self.style.dup_args != 0 {
                self.arg(real, b" ");
            } else if !real.arg.is_null() {
                self.dropped = true;
            }
        }
        if real.has(DOC) {
            self.page.set_wrap(self.style.doc_col);
            for (_, n) in long.iter().filter(|l| !l.1.is_empty()) {
                self.comma(&mut first, i, self.style.doc_col);
                self.page.put(n);
            }
        } else {
            self.page.set_wrap(self.style.long_col);
            for (_, n) in &long {
                self.comma(&mut first, i, self.style.long_col);
                self.page.put(&[b"--", *n].concat());
                self.arg(real, b"=");
            }
        }
        self.page.set_left(0);
        let mut shown = true;
        if first {
            // No option at all: the header of a group.
            if real.short().is_none() && real.name.is_null() {
                self.header(real.doc, argp);
            } else {
                shown = false;
            }
        } else {
            if let Some(t) = filter(text(real.doc), real.doc, real.key, argp, self.state).filter(|t| !t.is_empty()) {
                let col = self.page.point();
                let at = self.style.text_col;
                self.page.set_left(at);
                self.page.set_wrap(at);
                if col > at + 3 {
                    self.page.put(b"\n");
                } else if col >= at {
                    self.page.put(b"   ");
                } else {
                    self.page.indent(at);
                }
                self.page.put(&t);
            }
            self.page.set_left(0);
            self.page.put(b"\n");
        }
        if shown {
            self.before = Some(i);
        }
        self.page.set_left(old_left);
        self.page.set_wrap(old_wrap);
    }
    /// The options in brackets, for --usage
    unsafe fn brackets(&mut self) {
        let mut alone = Vec::new();
        let mut with = Vec::new();
        let mut long = Vec::new();
        for e in &self.list.entries {
            let real = e.real();
            for o in e.shorts() {
                let a = if o.arg.is_null() { real.arg } else { o.arg };
                let flags = o.flags | real.flags;
                if o.has(HIDDEN) || flags & NO_USAGE != 0 {
                    continue;
                }
                match text(a) {
                    None => alone.push(o.key as u8),
                    Some(a) => with.push((o.key as u8, a, flags & ARG_OPTIONAL != 0)),
                }
            }
            for (o, n) in e.long() {
                let a = if o.arg.is_null() { real.arg } else { o.arg };
                let flags = o.flags | real.flags;
                if flags & NO_USAGE != 0 {
                    continue;
                }
                long.push(match text(a) {
                    None => [b" [--", n, b"]"].concat(),
                    Some(a) if flags & ARG_OPTIONAL != 0 => [b" [--", n, b"[=", a, b"]]"].concat(),
                    Some(a) => [b" [--", n, b"=", a, b"]"].concat(),
                });
            }
        }
        if !alone.is_empty() {
            self.page.put(&[b" [-", &alone[..], b"]"].concat());
        }
        for (c, a, optional) in with {
            if optional {
                self.page.put(&[b" [-", &[c][..], b"[", a, b"]]"].concat());
            } else {
                // Not to be broken at the space inside.
                self.page.space(6 + a.len());
                self.page.put(&[b"[-", &[c][..], b" ", a, b"]"].concat());
            }
        }
        for l in long {
            self.page.put(&l);
        }
    }
    /// One way to call the program: each args_doc may have several, one per line. `levels` says
    /// which line of each is next. True if there are more.
    unsafe fn arguments(&mut self, a: *const Argp, levels: &mut [usize], at: &mut usize, mut advance: bool) -> bool {
        let mine = *at;
        let doc = filter(text((*a).args_doc), (*a).args_doc, HELP_ARGS_DOC, a, self.state);
        let (mut several, mut more) = (false, false);
        if let Some(d) = &doc {
            let mut line = &d[..];
            if d.contains(&b'\n') {
                several = true;
                line = d.splitn(levels[mine] + 1, |c| *c == b'\n').last().unwrap_or(b"");
                *at += 1;
            }
            let n = line.iter().position(|c| *c == b'\n');
            more = n.is_some();
            let line = &line[..n.unwrap_or(line.len())];
            self.page.space(1 + line.len());
            self.page.put(line);
        }
        for c in children(a) {
            advance = !self.arguments(c.argp, levels, at, advance);
        }
        if advance && several {
            if more {
                levels[mine] += 1;
                advance = false;
            } else {
                levels[mine] = 0;
            }
        }
        !advance
    }
    /// The program's description: what comes before "\v", or after it. True if there was any.
    unsafe fn doc(&mut self, a: *const Argp, post: bool, blank_before: bool, only_first: bool) -> bool {
        let part = text((*a).doc).and_then(|d| match d.iter().position(|c| *c == 0x0b) {
            Some(i) => Some(if post { &d[i + 1..] } else { &d[..i] }),
            None => (!post).then_some(d),
        });
        let mut any = false;
        let mut show = |h: &mut Help, t: Option<Vec<u8>>, before: bool| {
            if let Some(t) = t {
                if before {
                    h.page.put(b"\n");
                }
                h.page.put(&t);
                if h.page.point() > h.page.left {
                    h.page.put(b"\n");
                }
                any = true;
            }
            any
        };
        let t = filter(part, ptr::null(), if post { HELP_POST_DOC } else { HELP_PRE_DOC }, a, self.state);
        let had = show(self, t, blank_before);
        if post && (*a).help_filter.is_some() {
            let t = filter(None, ptr::null(), HELP_EXTRA, a, self.state);
            show(self, t, had || blank_before);
        }
        for c in children(a) {
            if only_first && any {
                break;
            }
            any |= self.doc(c.argp, post, any || blank_before, only_first);
        }
        any
    }
}
unsafe fn levels(a: *const Argp) -> usize {
    usize::from(text((*a).args_doc).is_some_and(|d| d.contains(&b'\n'))) + children(a).iter().map(|c| levels(c.argp)).sum::<usize>()
}
unsafe fn help(a: *const Argp, s: *const State, f: *mut FILE, mut flags: u32, name: *const c_char) {
    if f.is_null() {
        return;
    }
    let style = Style::get(s);
    let name = text(name).unwrap_or(b"(null)");
    let page = Page { buf: Vec::new(), done: 0, col: 0, left: 0, wrap: 0, right: style.right };
    let mut h = Help { page, style, list: List { entries: Vec::new(), clusters: Vec::new(), taken: Vec::new() }, state: s, before: None, apart: false, dropped: false };
    if flags & (H_USAGE | H_SHORT_USAGE | H_LONG) != 0 && !a.is_null() {
        h.list.add(a, None);
        h.list.set_group(b"help", -1);
        h.list.set_group(b"version", -1);
        h.list.sort();
    }
    let mut any = false;
    if flags & (H_USAGE | H_SHORT_USAGE) != 0 {
        // A filter may have more lines than args_doc.
        let mut lines = alloc::vec![0; levels(a) + 16];
        loop {
            let indent = h.style.usage_indent;
            let wrap = h.page.set_wrap(indent);
            h.page.put(&[if any { &b"  or: "[..] } else { b"Usage:" }, b" ", name].concat());
            let left = h.page.set_left(indent);
            if flags & H_SHORT_USAGE != 0 {
                if !h.list.entries.is_empty() {
                    h.page.put(b" [OPTION...]");
                }
            } else {
                h.brackets();
                flags |= H_SHORT_USAGE;
            }
            let more = h.arguments(a, &mut lines, &mut 0, true);
            h.page.set_wrap(wrap);
            h.page.set_left(left);
            h.page.put(b"\n");
            any = true;
            if !more {
                break;
            }
        }
    }
    if flags & H_PRE_DOC != 0 {
        any |= h.doc(a, false, false, true);
    }
    if flags & H_SEE != 0 {
        h.page.put(&[b"Try `", name, b" --help' or `", name, b" --usage' for more information.\n"].concat());
        any = true;
    }
    if flags & H_LONG != 0 && !h.list.entries.is_empty() {
        if any {
            h.page.put(b"\n");
        }
        for i in 0..h.list.entries.len() {
            h.entry(i);
        }
        if h.dropped && h.style.dup_note != 0 {
            const NOTE: &[u8] = b"Mandatory or optional arguments to long options are also mandatory or optional for any corresponding short options.";
            let t = filter(Some(NOTE), ptr::null(), HELP_DUP_NOTE, if s.is_null() { ptr::null() } else { (*s).root }, s);
            if let Some(t) = t.filter(|t| !t.is_empty()) {
                h.page.put(&[b"\n", &t[..], b"\n"].concat());
            }
        }
        any = true;
    }
    if flags & H_POST_DOC != 0 {
        any |= h.doc(a, true, any, false);
    }
    if flags & H_BUGS != 0 {
        if let Some(b) = text(*BUGS) {
            if any {
                h.page.put(b"\n");
            }
            h.page.put(&[b"Report bugs to ", b, b".\n"].concat());
        }
    }
    h.page.update();
    let _l = stdio::locked(f);
    stdio::put_bytes(f, &h.page.buf);
}

#[no_mangle]
pub unsafe extern "C" fn argp_help(a: *const Argp, f: *mut FILE, flags: u32, name: *mut c_char) {
    help(a, ptr::null(), f, flags, name);
}
#[no_mangle]
pub unsafe extern "C" fn argp_state_help(s: *const State, f: *mut FILE, mut flags: u32) {
    if !s.is_null() && (*s).flags & NO_ERRS != 0 || f.is_null() {
        return;
    }
    if !s.is_null() && (*s).flags & LONG_ONLY != 0 {
        flags |= H_LONG_ONLY;
    }
    let (root, name) = if s.is_null() { (ptr::null(), short_name()) } else { ((*s).root, (*s).name) };
    help(root, s, f, flags, name);
    if s.is_null() || (*s).flags & NO_EXIT == 0 {
        if flags & H_EXIT_ERR != 0 {
            start::exit(*ERR_EXIT);
        }
        if flags & H_EXIT_OK != 0 {
            start::exit(0);
        }
    }
}
#[no_mangle]
pub unsafe extern "C" fn argp_usage(s: *const State) {
    argp_state_help(s, stdio::stderr_file(), H_STD_USAGE);
}
/// Where errors go: nowhere if the program wants none.
unsafe fn errors(s: *const State) -> *mut FILE {
    if s.is_null() {
        stdio::stderr_file()
    } else if (*s).flags & NO_ERRS != 0 {
        ptr::null_mut()
    } else {
        (*s).err_stream
    }
}
unsafe fn who(s: *const State) -> &'static [u8] {
    text(if s.is_null() { short_name() } else { (*s).name }).unwrap_or(b"")
}
/// "NAME: message", and where to find help
unsafe fn complain(s: *const State, m: &[u8]) {
    let f = errors(s);
    if f.is_null() {
        return;
    }
    stdio::put_bytes(f, &[who(s), b": ", m, b"\n"].concat());
    argp_state_help(s, f, H_STD_ERR);
}
unsafe fn failure(s: *const State, status: c_int, e: c_int, m: Option<&[u8]>) {
    let f = errors(s);
    if f.is_null() {
        return;
    }
    let mut t = who(s).to_vec();
    if let Some(m) = m {
        t.extend_from_slice(b": ");
        t.extend_from_slice(m);
    }
    if e != 0 {
        t.extend_from_slice(b": ");
        t.extend_from_slice(fl::mem::cstr(super::string::strerror_l(e, ptr::null_mut())));
    }
    t.push(b'\n');
    stdio::put_bytes(f, &t);
    if status != 0 && (s.is_null() || (*s).flags & NO_EXIT == 0) {
        start::exit(status);
    }
}
unsafe fn message(fmt: *const c_char, va: &mut Va) -> Vec<u8> {
    let mut p = ptr::null_mut();
    if super::printf::vasprintf_va(&mut p, fmt, va) < 0 {
        return Vec::new();
    }
    let v = fl::mem::cstr(p).to_vec();
    super::umem::free(p.cast());
    v
}
#[no_mangle]
pub unsafe extern "C" fn argp_error(s: *const State, fmt: *const c_char, mut args: ...) {
    if !errors(s).is_null() {
        let m = message(fmt, &mut Va(ptr::addr_of_mut!(args).cast::<RawVa>()));
        complain(s, &m);
    }
}
#[no_mangle]
pub unsafe extern "C" fn argp_failure(s: *const State, status: c_int, e: c_int, fmt: *const c_char, mut args: ...) {
    if !errors(s).is_null() {
        let m = (!fmt.is_null()).then(|| message(fmt, &mut Va(ptr::addr_of_mut!(args).cast::<RawVa>())));
        failure(s, status, e, m.as_deref());
    }
}
