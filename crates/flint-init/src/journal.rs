//! Where the services' messages go. Booting with `quiet` (as the normal boot menu entries do), they go
//! to /run/flint/log once the system is up, not over the login prompt.

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::sync::OnceLock;

pub const LOG: &str = "/run/flint/log";
/// The log is in RAM: when it gets longer than this, the older half goes.
const MOST: u64 = 512 * 1024;

/// The console, while messages do not go there
static CONSOLE: OnceLock<File> = OnceLock::new();

fn quiet(cmdline: &str) -> bool {
    cmdline.split_ascii_whitespace().any(|w| w == "quiet")
}

/// From now on stdout and stderr of init, and of every service it starts, are the log.
pub fn begin() {
    if !quiet(&fs::read_to_string("/proc/cmdline").unwrap_or_default()) {
        return;
    }
    let Ok(log) = OpenOptions::new().append(true).create(true).mode(0o640).open(LOG) else { return };
    // SAFETY: duplicating descriptors that are open; the copy is closed in children.
    unsafe {
        let console = libc::fcntl(2, libc::F_DUPFD_CLOEXEC, 3);
        if console < 0 {
            return;
        }
        let _ = CONSOLE.set(<File as std::os::fd::FromRawFd>::from_raw_fd(console));
        libc::dup2(log.as_raw_fd(), 1);
        libc::dup2(log.as_raw_fd(), 2);
    }
}

/// Say this on the console as well: it concerns whoever sits there.
pub fn loud(say: impl Fn()) {
    say();
    if let Some(c) = CONSOLE.get() {
        // SAFETY: descriptor 2 is put back as it was.
        unsafe {
            let log = libc::fcntl(2, libc::F_DUPFD_CLOEXEC, 3);
            libc::dup2(c.as_raw_fd(), 2);
            say();
            if log >= 0 {
                libc::dup2(log, 2);
                libc::close(log);
            }
        }
    }
}

/// The system goes down: talk to the console again.
pub fn end() {
    if let Some(c) = CONSOLE.get() {
        // SAFETY: as above.
        unsafe {
            libc::dup2(c.as_raw_fd(), 1);
            libc::dup2(c.as_raw_fd(), 2);
        }
    }
}

/// Keep the log short. (Everybody appends to it, so it can be cut while it is open.)
pub fn trim() {
    if CONSOLE.get().is_some() && fs::metadata(LOG).is_ok_and(|m| m.len() > MOST) {
        let _ = halve(LOG);
    }
}
fn halve(path: &str) -> std::io::Result<()> {
    let mut f = OpenOptions::new().read(true).write(true).open(path)?;
    let len = f.metadata()?.len();
    f.seek(SeekFrom::Start(len / 2))?;
    let mut rest = Vec::new();
    f.read_to_end(&mut rest)?;
    let line = rest.iter().position(|c| *c == b'\n').map_or(0, |i| i + 1);
    f.set_len(0)?;
    f.seek(SeekFrom::Start(0))?;
    f.write_all(&rest[line..])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_word_quiet() {
        assert!(quiet("root=/dev/sda1 quiet loglevel=3\n"));
        assert!(!quiet("quietly notquiet=1"));
    }

    #[test]
    fn the_newer_half_stays() {
        let p = std::env::temp_dir().join(format!("flint-init-log-{}", std::process::id()));
        fs::write(&p, (0..100).map(|i| format!("line {i:03}\n")).collect::<String>()).unwrap();
        halve(p.to_str().unwrap()).unwrap();
        let t = fs::read_to_string(&p).unwrap();
        assert!(t.starts_with("line 051\n") && t.ends_with("line 099\n"), "{t}");
        fs::remove_file(p).unwrap();
    }
}
