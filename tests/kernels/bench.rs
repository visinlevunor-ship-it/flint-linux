//! How fast is a kernel? This program is the only thing that runs on it: it is started as /init, takes its
//! measurements, prints one line for each and switches the machine off. No library but the standard one.
//!
//! What counts for somebody in front of the screen are the "frame" and "wakeup" lines: how reliably a program
//! gets the processor in time while all of it is busy with something else.

use std::fs;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::*};
use std::sync::{Arc, Barrier, Mutex};
use std::thread;
use std::time::{Duration, Instant};

extern "C" {
    fn getppid() -> i32;
    fn syscall(n: i64, ...) -> i64;
    fn mmap(a: *mut u8, len: usize, prot: i32, flags: i32, fd: i32, off: i64) -> *mut u8;
    fn munmap(a: *mut u8, len: usize) -> i32;
    fn mount(src: *const u8, to: *const u8, kind: *const u8, flags: u64, data: *const u8) -> i32;
    fn reboot(how: i32) -> i32;
    fn sched_setaffinity(pid: i32, len: usize, mask: *const u64) -> i32;
    fn sync();
}

fn say(name: &str, value: f64, unit: &str) {
    println!("RESULT {name} {value:.3} {unit}");
}

fn cpus() -> usize {
    thread::available_parallelism().map_or(1, |n| n.get())
}

fn pin(cpu: usize) {
    let mask = 1u64 << cpu;
    unsafe { sched_setaffinity(0, 8, &mask) };
}

/// Work that only needs the processor
fn spin(rounds: u64) -> u64 {
    let mut x = 0x9e37_79b9_7f4a_7c15u64;
    for i in 0..rounds {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x = x.wrapping_add(i);
    }
    std::hint::black_box(x)
}

/// Run `f` again and again for a while; nanoseconds for one time
fn each(ms: u64, mut f: impl FnMut()) -> f64 {
    let (start, end) = (Instant::now(), Duration::from_millis(ms));
    let mut n = 0u64;
    while start.elapsed() < end {
        for _ in 0..64 {
            f();
        }
        n += 64;
    }
    start.elapsed().as_nanos() as f64 / n as f64
}

fn background(threads: usize) -> (Arc<AtomicBool>, Vec<thread::JoinHandle<()>>) {
    let stop = Arc::new(AtomicBool::new(false));
    let hands = (0..threads)
        .map(|i| {
            let stop = stop.clone();
            thread::spawn(move || {
                // Half of it computes, half of it also asks the kernel for things, like a compiler does.
                while !stop.load(Relaxed) {
                    spin(20_000);
                    if i % 2 == 1 {
                        let p = format!("/tmp/b{i}");
                        let _ = fs::write(&p, [0u8; 8192]).and_then(|()| fs::read(&p));
                    }
                }
            })
        })
        .collect();
    (stop, hands)
}

fn percent(v: &mut [f64], p: f64) -> f64 {
    v.sort_by(f64::total_cmp);
    v[((v.len() - 1) as f64 * p) as usize]
}

/// 120 pictures a second, each needs 2 ms of work, while every processor has two other programs to run.
fn frames() {
    let (stop, hands) = background(cpus() * 2);
    thread::sleep(Duration::from_millis(300));
    let t = Instant::now();
    spin(3_000_000);
    // Its share of a busy processor makes this a bit too long, never too short.
    let two_ms = (3_000_000.0 * 0.002 / t.elapsed().as_secs_f64()) as u64;
    let every = Duration::from_nanos(8_333_333);
    let (mut late, mut took) = (0, Vec::new());
    let start = Instant::now();
    for i in 1..=720u32 {
        let due = start + every * i;
        thread::sleep(due.saturating_duration_since(Instant::now()));
        spin(two_ms);
        let ms = due.elapsed().as_secs_f64() * 1e3;
        took.push(ms);
        late += u32::from(ms > 8.333);
    }
    stop.store(true, Relaxed);
    hands.into_iter().for_each(|h| h.join().unwrap());
    say("frame-late", f64::from(late) / 7.2, "%");
    say("frame-p99", percent(&mut took, 0.99), "ms");
}

/// How much later than asked a sleeping program goes on, on a busy machine
fn wakeups() {
    let (stop, hands) = background(cpus() * 2);
    thread::sleep(Duration::from_millis(300));
    let mut v: Vec<f64> = (0..2500)
        .map(|_| {
            let due = Instant::now() + Duration::from_millis(1);
            thread::sleep(Duration::from_millis(1));
            due.elapsed().as_nanos() as f64 / 1e3
        })
        .collect();
    stop.store(true, Relaxed);
    hands.into_iter().for_each(|h| h.join().unwrap());
    say("wakeup-p50", percent(&mut v, 0.5), "us");
    say("wakeup-p99", percent(&mut v, 0.99), "us");
}

fn switches() {
    let (mut a, mut b) = UnixStream::pair().unwrap();
    let h = thread::spawn(move || {
        pin(0);
        let mut c = [0u8; 1];
        while b.read(&mut c).is_ok_and(|n| n == 1) && b.write_all(&c).is_ok() {}
    });
    let ns = thread::spawn(move || {
        pin(0);
        let mut c = [0u8; 1];
        each(1500, || {
            a.write_all(&c).unwrap();
            a.read_exact(&mut c).unwrap();
        })
    });
    say("switch", ns.join().unwrap() / 2.0, "ns");
    h.join().unwrap();
}

/// Many programs that talk to each other: 8 groups, each with 8 senders and 8 receivers
fn messages() {
    let start = Instant::now();
    let hands: Vec<_> = (0..64)
        .map(|_| {
            let (mut a, mut b) = UnixStream::pair().unwrap();
            thread::spawn(move || {
                let r = thread::spawn(move || {
                    let mut c = [0u8; 100];
                    for _ in 0..12_000 {
                        b.read_exact(&mut c).unwrap();
                    }
                });
                for _ in 0..12_000 {
                    a.write_all(&[7u8; 100]).unwrap();
                }
                r.join().unwrap();
            })
        })
        .collect();
    hands.into_iter().for_each(|h| h.join().unwrap());
    say("messages", start.elapsed().as_secs_f64() * 1e3, "ms");
}

fn locks() {
    let (n, total) = (cpus() * 2, Arc::new(AtomicU64::new(0)));
    let (m, gate) = (Arc::new(Mutex::new(0u64)), Arc::new(Barrier::new(n)));
    let hands: Vec<_> = (0..n)
        .map(|_| {
            let (m, gate, total) = (m.clone(), gate.clone(), total.clone());
            thread::spawn(move || {
                gate.wait();
                let start = Instant::now();
                let mut k = 0;
                while start.elapsed() < Duration::from_millis(1200) {
                    let mut g = m.lock().unwrap();
                    *g += spin(40) & 1;
                    drop(g);
                    k += 1;
                }
                total.fetch_add(k, Relaxed);
            })
        })
        .collect();
    hands.into_iter().for_each(|h| h.join().unwrap());
    say("lock", 1.2e9 / total.load(Relaxed) as f64, "ns");
}

fn processes() {
    let run = |n: usize| {
        for _ in 0..n {
            std::process::Command::new("/init").arg("nothing").status().unwrap();
        }
    };
    let start = Instant::now();
    run(1200);
    say("process", start.elapsed().as_secs_f64() * 1e6 / 1200.0, "us");
    let start = Instant::now();
    let hands: Vec<_> = (0..cpus() * 2).map(|_| thread::spawn(move || run(400))).collect();
    let n = hands.len();
    hands.into_iter().for_each(|h| h.join().unwrap());
    say("process-many", start.elapsed().as_secs_f64() * 1e6 / (400 * n) as f64, "us");
}

fn memory() {
    const LEN: usize = 256 << 20;
    let mut best = f64::MAX;
    for _ in 0..4 {
        let start = Instant::now();
        unsafe {
            let p = mmap(std::ptr::null_mut(), LEN, 3, 0x22, -1, 0);
            for i in (0..LEN).step_by(4096) {
                p.add(i).write_volatile(1);
            }
            munmap(p, LEN);
        }
        best = best.min(start.elapsed().as_nanos() as f64 / (LEN / 4096) as f64);
    }
    say("page", best, "ns");
}

fn files() {
    let mut i = 0;
    let ns = each(1500, || {
        i += 1;
        let p = format!("/tmp/f{}", i % 100);
        fs::write(&p, [1u8; 4096]).unwrap();
        std::hint::black_box(fs::read(&p).unwrap());
        fs::remove_file(&p).unwrap();
    });
    say("file", ns / 1e3, "us");
}

fn network() {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let to = l.local_addr().unwrap();
    let h = thread::spawn(move || {
        let (mut s, _) = l.accept().unwrap();
        let (mut b, mut n) = (vec![0u8; 1 << 16], 0u64);
        while let Ok(k @ 1..) = s.read(&mut b) {
            n += k as u64;
        }
        n
    });
    let mut s = std::net::TcpStream::connect(to).unwrap();
    let (b, start) = (vec![0u8; 1 << 16], Instant::now());
    while start.elapsed() < Duration::from_millis(1500) {
        s.write_all(&b).unwrap();
    }
    drop(s);
    say("network", h.join().unwrap() as f64 / start.elapsed().as_secs_f64() / 1e9, "GB/s");
}

fn main() {
    if std::env::args().nth(1).as_deref() == Some("nothing") {
        return;
    }
    unsafe {
        for (kind, to) in [("devtmpfs\0", "/dev\0"), ("proc\0", "/proc\0"), ("sysfs\0", "/sys\0"), ("tmpfs\0", "/tmp\0")] {
            let _ = fs::create_dir_all(to.trim_end_matches('\0'));
            mount(kind.as_ptr(), to.as_ptr(), kind.as_ptr(), 0, std::ptr::null());
        }
    }
    // Settings to try, from the kernel's command line: set:/path=value, and slack=NANOSECONDS (how much later
    // than asked a sleeping program may be woken, so that several can share one interrupt)
    unsafe {
        mount(c"debugfs".as_ptr().cast(), c"/sys/kernel/debug".as_ptr().cast(), c"debugfs".as_ptr().cast(), 0, std::ptr::null());
    }
    for w in fs::read_to_string("/proc/cmdline").unwrap_or_default().split_whitespace() {
        if let Some((path, value)) = w.strip_prefix("set:").and_then(|s| s.split_once('=')) {
            if let Err(e) = fs::write(path, value) {
                println!("cannot set {path}: {e}");
            }
        } else if let Some(n) = w.strip_prefix("slack=").and_then(|n| n.parse::<u64>().ok()) {
            extern "C" {
                fn prctl(what: i32, ...) -> i32;
            }
            unsafe { prctl(29, n) };
        }
    }
    // The network's loopback interface: "up" through an ioctl
    unsafe {
        extern "C" {
            fn socket(a: i32, b: i32, c: i32) -> i32;
            fn ioctl(fd: i32, what: u64, arg: *mut u8) -> i32;
        }
        let mut req = [0u8; 40];
        req[..2].copy_from_slice(b"lo");
        req[16] = 1;
        ioctl(socket(2, 2, 0), 0x8914, req.as_mut_ptr());
    }
    println!("KERNEL {}", fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default().trim());
    thread::sleep(Duration::from_millis(500));
    // The same everywhere if the machine is quiet: shows how much the others can be trusted
    let t = Instant::now();
    spin(400_000_000);
    say("compute", t.elapsed().as_secs_f64() * 1e3, "ms");
    say("syscall", each(800, || unsafe { std::hint::black_box(syscall(110)); }), "ns");
    let _ = getppid as unsafe extern "C" fn() -> i32;
    frames();
    wakeups();
    switches();
    messages();
    locks();
    processes();
    memory();
    files();
    network();
    println!("END");
    let _ = std::io::stdout().flush();
    unsafe {
        sync();
        reboot(0x4321_fedc);
    }
}
