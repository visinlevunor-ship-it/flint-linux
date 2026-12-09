//! flint-chkpwd: is this the password of the user who runs me?
//!
//! For screen lockers (cry-lock, through Flint's libpam stand-in), which run as the user and
//! cannot read /etc/shadow. It is installed setuid root, so it is kept as small and strict
//! as possible:
//!
//! * it takes no arguments and checks only the *real* uid's own password, never a user
//!   named by the caller;
//! * the password comes on stdin (one line, at most 1024 bytes), never on the command line;
//! * attempts are serialised per user with a lock, and every wrong answer costs 2 seconds,
//!   so guessing cannot be sped up by running many at once;
//! * it reads nothing from the environment and writes nothing.
//!
//! Exit status: 0 right password, 1 wrong (or locked account), 2 anything else.

use std::fs;
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::io::AsRawFd;
use std::thread;
use std::time::Duration;

use flint_auth::files::{find_user_by_uid, parse_passwd, shadow_hash};
use flint_auth::hash::{is_locked, verify};

const WRONG_DELAY: Duration = Duration::from_secs(2);
const MAX_LEN: usize = 1024;
const LOCK_DIR: &str = "/run/flint/chkpwd";

/// The password from stdin: up to the first newline, at most MAX_LEN bytes.
fn read_password(input: &mut impl Read) -> Option<Vec<u8>> {
    let mut buf = Vec::with_capacity(64);
    let mut byte = [0u8; 1];
    loop {
        match input.read(&mut byte) {
            Ok(0) => break,
            Ok(_) if byte[0] == b'\n' => break,
            Ok(_) => {
                if buf.len() == MAX_LEN {
                    return None;
                }
                buf.push(byte[0]);
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return None,
        }
    }
    Some(buf)
}

/// Does `password` match the stored hash? Locked or empty entries never match.
fn matches(password: &[u8], stored: &str) -> bool {
    let Ok(p) = std::str::from_utf8(password) else { return false };
    !stored.is_empty() && !is_locked(stored) && verify(p, stored) == Ok(true)
}

fn wipe(v: &mut [u8]) {
    for b in v.iter_mut() {
        // SAFETY: a volatile write to a valid byte, so the wipe is not optimised away.
        unsafe { std::ptr::write_volatile(b, 0) };
    }
}

fn run() -> i32 {
    // SAFETY: plain libc queries.
    let (uid, euid) = unsafe { (libc::getuid(), libc::geteuid()) };
    if euid != 0 {
        eprintln!("flint-chkpwd: must be installed setuid root");
        return 2;
    }
    if std::env::args_os().len() > 1 {
        eprintln!("usage: flint-chkpwd < password   (checks your own password)");
        return 2;
    }
    // One attempt at a time per user.
    let _ = fs::create_dir_all(LOCK_DIR);
    let lock = match fs::OpenOptions::new().create(true).write(true).mode(0o600).open(format!("{LOCK_DIR}/{uid}")) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("flint-chkpwd: {e}");
            return 2;
        }
    };
    // SAFETY: flock on a file we hold open.
    if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX) } != 0 {
        return 2;
    }
    let Some(mut password) = read_password(&mut std::io::stdin().lock()) else { return 2 };
    let users = parse_passwd(&fs::read_to_string("/etc/passwd").unwrap_or_default());
    let Some(user) = find_user_by_uid(&users, uid) else {
        wipe(&mut password);
        return 2;
    };
    let shadow = fs::read_to_string("/etc/shadow").unwrap_or_default();
    let ok = matches(&password, shadow_hash(&shadow, &user.name).unwrap_or(""));
    wipe(&mut password);
    if ok {
        0
    } else {
        thread::sleep(WRONG_DELAY);
        1
    }
}

fn main() {
    std::process::exit(run());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_one_line() {
        assert_eq!(read_password(&mut &b"secret\nmore"[..]), Some(b"secret".to_vec()));
        assert_eq!(read_password(&mut &b"no newline"[..]), Some(b"no newline".to_vec()));
        assert_eq!(read_password(&mut &b""[..]), Some(Vec::new()));
        assert_eq!(read_password(&mut &vec![b'a'; MAX_LEN + 1][..]), None);
    }

    #[test]
    fn checks_hashes() {
        let stored = flint_auth::hash::hash_password("flint", &[7; 16], 1000);
        assert!(matches(b"flint", &stored));
        assert!(!matches(b"Flint", &stored));
        assert!(!matches(b"", &stored));
        assert!(!matches(b"flint", ""));
        assert!(!matches(b"flint", &format!("!{stored}")));
        assert!(!matches(b"\xff", &stored));
    }
}
