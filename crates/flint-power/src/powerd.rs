//! `powerd`: suspends when the laptop lid closes, and lets members of the `power` group
//! power off, reboot or suspend without being root.
//!
//! Requests come in on a Unix socket, one line each (`poweroff`, `reboot`, `halt`,
//! `suspend`). The socket is `root:power` mode 0660, and every request's sender is checked
//! again with SO_PEERCRED: root, or a user in the `power` group.
//!
//! The lid is the input device with the SW_LID switch. Closing it suspends, unless:
//! - `/etc/flint/power` says `lid=ignore`;
//! - an external display is connected (an HDMI or DisplayPort monitor in use);
//! - the system started or woke up less than 30 seconds ago (no suspend loops while the
//!   lid stays closed).

use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

use flint_core::{sys, PowerAction};

pub const SOCKET: &str = "/run/flint/power.sock";
pub const CONFIG: &str = "/etc/flint/power";
pub const GROUP: &str = "power";
const HOLDOFF: Duration = Duration::from_secs(30);

const EV_SW: u16 = 0x05;
const SW_LID: u16 = 0x00;

/// What can be asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    Init(PowerAction),
    Suspend,
}

impl Request {
    pub fn parse(s: &str) -> Option<Request> {
        match s.trim() {
            "suspend" => Some(Request::Suspend),
            other => PowerAction::from_name(other).map(Request::Init),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Request::Init(a) => a.name(),
            Request::Suspend => "suspend",
        }
    }
}

/// When the last suspend ended (or when powerd started): the lid waits a while after it.
static LAST_WAKE: Mutex<Option<Instant>> = Mutex::new(None);

/// Suspend to RAM now and return after waking up.
pub fn suspend_now() -> io::Result<()> {
    let states = fs::read_to_string("/sys/power/state").unwrap_or_default();
    // "mem" is suspend to RAM (S3, or s2idle where that is all the machine has); "freeze"
    // works everywhere the kernel can suspend at all.
    let state = if states.split_whitespace().any(|s| s == "mem") {
        "mem"
    } else if states.split_whitespace().any(|s| s == "freeze") {
        "freeze"
    } else {
        return Err(io::Error::new(io::ErrorKind::Unsupported, "this machine cannot suspend (/sys/power/state has neither mem nor freeze)"));
    };
    sys::sync();
    let r = fs::OpenOptions::new().write(true).open("/sys/power/state").and_then(|mut f| f.write_all(state.as_bytes()));
    *LAST_WAKE.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
    r
}

/// Carry out a request (as root).
pub fn perform(req: Request) -> io::Result<()> {
    match req {
        Request::Suspend => suspend_now(),
        Request::Init(a) => {
            // SAFETY: kill(2) with PID 1 and a valid signal number.
            if unsafe { libc::kill(1, a.signal()) } == 0 {
                Ok(())
            } else {
                Err(io::Error::last_os_error())
            }
        }
    }
}

/// Send a request to powerd (for users who are not root).
pub fn ask(req: Request) -> Result<(), String> {
    let mut s = UnixStream::connect(SOCKET).map_err(|e| match e.kind() {
        io::ErrorKind::PermissionDenied => format!("not allowed (be root, or in the '{GROUP}' group)"),
        io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused => "powerd is not running, so only root can do this".to_string(),
        _ => format!("{SOCKET}: {e}"),
    })?;
    s.set_read_timeout(Some(Duration::from_secs(120))).ok();
    s.write_all(format!("{}\n", req.name()).as_bytes()).map_err(|e| e.to_string())?;
    let mut reply = String::new();
    BufReader::new(&s).read_line(&mut reply).map_err(|e| e.to_string())?;
    match reply.trim() {
        "ok" => Ok(()),
        r => Err(r.strip_prefix("error: ").unwrap_or(r).to_string()),
    }
}

/// The GID and members of `group` in an /etc/group text.
pub fn group_entry(text: &str, group: &str) -> Option<(u32, Vec<String>)> {
    text.lines().find_map(|l| {
        let f: Vec<&str> = l.split(':').collect();
        if f.len() < 4 || f[0] != group {
            return None;
        }
        let gid = f[2].parse().ok()?;
        Some((gid, f[3].split(',').map(str::trim).filter(|m| !m.is_empty()).map(String::from).collect()))
    })
}

/// The name and primary GID of `uid` in an /etc/passwd text.
fn passwd_entry(text: &str, uid: u32) -> Option<(String, u32)> {
    text.lines().find_map(|l| {
        let f: Vec<&str> = l.split(':').collect();
        (f.len() >= 4 && f[2].parse() == Ok(uid)).then(|| (f[0].to_string(), f[3].parse().unwrap_or(u32::MAX)))
    })
}

/// May `uid` ask for power actions? Root always; others when in the power group.
pub fn allowed(uid: u32, passwd: &str, group: &str) -> bool {
    if uid == 0 {
        return true;
    }
    let (Some((gid, members)), Some((name, primary))) = (group_entry(group, GROUP), passwd_entry(passwd, uid)) else { return false };
    primary == gid || members.iter().any(|m| *m == name)
}

fn peer_uid(s: &UnixStream) -> io::Result<u32> {
    use std::os::unix::io::AsRawFd;
    let mut cred: libc::ucred = unsafe { std::mem::zeroed() };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: getsockopt with a buffer of the size we pass.
    let rc = unsafe { libc::getsockopt(s.as_raw_fd(), libc::SOL_SOCKET, libc::SO_PEERCRED, (&mut cred as *mut libc::ucred).cast(), &mut len) };
    if rc == 0 {
        Ok(cred.uid)
    } else {
        Err(io::Error::last_os_error())
    }
}

fn reply(mut s: &UnixStream, r: Result<(), String>) {
    let line = match r {
        Ok(()) => "ok\n".to_string(),
        Err(e) => format!("error: {e}\n"),
    };
    let _ = s.write_all(line.as_bytes());
}

fn serve(s: UnixStream) {
    let reply = |r| reply(&s, r);
    let uid = match peer_uid(&s) {
        Ok(u) => u,
        Err(e) => return reply(Err(format!("cannot tell who is asking: {e}"))),
    };
    let passwd = fs::read_to_string("/etc/passwd").unwrap_or_default();
    let group = fs::read_to_string("/etc/group").unwrap_or_default();
    if !allowed(uid, &passwd, &group) {
        return reply(Err(format!("not allowed (be root, or in the '{GROUP}' group)")));
    }
    let mut line = String::new();
    let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
    if BufReader::new(&s).take(64).read_line(&mut line).is_err() {
        return;
    }
    match Request::parse(&line) {
        Some(req) => {
            eprintln!("powerd: {} (asked by uid {uid})", req.name());
            reply(perform(req).map_err(|e| e.to_string()));
        }
        None => reply(Err(format!("unknown request '{}'", line.trim()))),
    }
}

fn listen() -> io::Result<UnixListener> {
    fs::create_dir_all(Path::new(SOCKET).parent().unwrap_or(Path::new("/run")))?;
    let _ = fs::remove_file(SOCKET);
    let l = UnixListener::bind(SOCKET)?;
    let gid = group_entry(&fs::read_to_string("/etc/group").unwrap_or_default(), GROUP).map_or(0, |(g, _)| g);
    let c = std::ffi::CString::new(SOCKET).map_err(io::Error::other)?;
    // SAFETY: chown on a path we just created.
    unsafe { libc::chown(c.as_ptr(), 0, gid) };
    fs::set_permissions(SOCKET, fs::Permissions::from_mode(0o660))?;
    Ok(l)
}

/// Is bit `bit` set in a sysfs capabilities bitmap ("hex words, most significant first")?
pub fn has_bit(caps: &str, bit: usize) -> bool {
    let words: Vec<&str> = caps.split_whitespace().collect();
    let (word, shift) = (bit / 64, bit % 64);
    words.len() > word && u64::from_str_radix(words[words.len() - 1 - word], 16).is_ok_and(|w| w >> shift & 1 == 1)
}

/// The event devices with a lid switch.
fn lid_devices() -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(rd) = fs::read_dir("/sys/class/input") else { return out };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if !name.starts_with("event") {
            continue;
        }
        let caps = fs::read_to_string(e.path().join("device/capabilities/sw")).unwrap_or_default();
        if has_bit(&caps, usize::from(SW_LID)) {
            out.push(PathBuf::from("/dev/input").join(name));
        }
    }
    out
}

/// What closing the lid does, from the config text (`lid=suspend` or `lid=ignore`).
pub fn lid_suspends(config: &str) -> bool {
    config
        .lines()
        .map(|l| l.split('#').next().unwrap_or("").trim())
        .filter_map(|l| l.split_once('='))
        .filter(|(k, _)| k.trim() == "lid")
        .last()
        .is_none_or(|(_, v)| v.trim() != "ignore")
}

/// Is a connector name (card0-HDMI-A-1) an external display rather than the laptop's own?
pub fn external_connector(name: &str) -> bool {
    let kind = name.split_once('-').map_or(name, |(_, k)| k);
    !(kind.starts_with("eDP") || kind.starts_with("LVDS") || kind.starts_with("DSI") || kind.starts_with("Writeback"))
}

fn external_display_connected() -> bool {
    let Ok(rd) = fs::read_dir("/sys/class/drm") else { return false };
    rd.flatten().any(|e| {
        let name = e.file_name().to_string_lossy().into_owned();
        name.contains('-') && external_connector(&name) && fs::read_to_string(e.path().join("status")).is_ok_and(|s| s.trim() == "connected")
    })
}

/// One `struct input_event` on x86-64: a 16-byte timeval, type, code, value.
pub fn decode_event(b: &[u8; 24]) -> (u16, u16, i32) {
    (u16::from_le_bytes([b[16], b[17]]), u16::from_le_bytes([b[18], b[19]]), i32::from_le_bytes([b[20], b[21], b[22], b[23]]))
}

fn on_lid_closed() {
    if !lid_suspends(&fs::read_to_string(CONFIG).unwrap_or_default()) {
        return;
    }
    let since = LAST_WAKE.lock().unwrap_or_else(|e| e.into_inner()).map(|t| t.elapsed());
    if since.is_some_and(|d| d < HOLDOFF) {
        eprintln!("powerd: lid closed, but the system only just started or woke up; not suspending");
        return;
    }
    if external_display_connected() {
        eprintln!("powerd: lid closed with an external display connected; not suspending");
        return;
    }
    eprintln!("powerd: lid closed, suspending");
    if let Err(e) = suspend_now() {
        eprintln!("powerd: suspend failed: {e}");
    }
}

fn watch_lid(dev: PathBuf) {
    let mut f = match fs::File::open(&dev) {
        Ok(f) => f,
        Err(e) => return eprintln!("powerd: {}: {e}", dev.display()),
    };
    let mut b = [0u8; 24];
    while f.read_exact(&mut b).is_ok() {
        if decode_event(&b) == (EV_SW, SW_LID, 1) {
            on_lid_closed();
        }
    }
    eprintln!("powerd: stopped reading {}", dev.display());
}

pub fn powerd(_args: Vec<String>) -> i32 {
    *LAST_WAKE.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
    let listener = match listen() {
        Ok(l) => l,
        Err(e) => {
            eprintln!("powerd: cannot listen on {SOCKET}: {e}");
            return 1;
        }
    };
    let lids = lid_devices();
    if lids.is_empty() {
        eprintln!("powerd: no lid switch found");
    }
    for dev in lids {
        thread::spawn(move || watch_lid(dev));
    }
    for conn in listener.incoming() {
        match conn {
            // One at a time: a suspend request is answered after waking up.
            Ok(s) => serve(s),
            Err(e) => {
                eprintln!("powerd: {e}");
                thread::sleep(Duration::from_secs(1));
            }
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests() {
        assert_eq!(Request::parse("suspend\n"), Some(Request::Suspend));
        assert_eq!(Request::parse("poweroff"), Some(Request::Init(PowerAction::PowerOff)));
        assert_eq!(Request::parse("reboot "), Some(Request::Init(PowerAction::Reboot)));
        assert_eq!(Request::parse("rm -rf /"), None);
    }

    #[test]
    fn who_may_ask() {
        let passwd = "root:x:0:0::/root:/bin/sh\nflint:x:1000:1000::/home/flint:/bin/sh\nguest:x:1001:1001::/home/guest:/bin/sh\nboss:x:1002:46::/home/boss:/bin/sh\n";
        let group = "root:x:0:\npower:x:46:flint\nflint:x:1000:\n";
        assert!(allowed(0, passwd, group));
        assert!(allowed(1000, passwd, group));
        assert!(!allowed(1001, passwd, group));
        assert!(allowed(1002, passwd, group)); // primary group
        assert!(!allowed(4242, passwd, group)); // unknown user
        assert!(!allowed(1000, passwd, "root:x:0:\n")); // no power group at all
    }

    #[test]
    fn capability_bits() {
        assert!(has_bit("1", 0));
        assert!(!has_bit("2", 0));
        assert!(has_bit("2", 1));
        assert!(has_bit("1 0", 64));
        assert!(!has_bit("1 0", 0));
        assert!(!has_bit("", 0));
    }

    #[test]
    fn lid_config() {
        assert!(lid_suspends(""));
        assert!(lid_suspends("# comment\nlid=suspend\n"));
        assert!(!lid_suspends("lid = ignore  # docked\n"));
        assert!(lid_suspends("lid=ignore\nlid=suspend\n"));
    }

    #[test]
    fn connectors() {
        assert!(external_connector("card0-HDMI-A-1"));
        assert!(external_connector("card1-DP-2"));
        assert!(!external_connector("card0-eDP-1"));
        assert!(!external_connector("card0-LVDS-1"));
        assert!(!external_connector("card1-Writeback-1"));
    }

    #[test]
    fn events() {
        let mut b = [0u8; 24];
        b[16] = 5; // EV_SW
        b[20] = 1; // closed
        assert_eq!(decode_event(&b), (EV_SW, SW_LID, 1));
    }
}
