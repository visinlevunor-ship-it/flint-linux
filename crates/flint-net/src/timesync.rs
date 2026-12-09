//! `timesync`: set the clock from the network (SNTP, RFC 4330), at boot and every few hours.
//!
//! Servers come from `/etc/flint/time` (`server NAME` lines), or the defaults below. A
//! reply is used only when it answers our own request (its origin timestamp is the one we
//! sent), comes from a synchronised server (stratum 1 to 15, no alarm), and gives a time
//! that is not before [`FLOOR`] nor after [`CEILING`].
//!
//! Plain SNTP is not authenticated (NTS would be): someone on the network path can shift
//! the clock within those bounds. TLS certificate checks still use the clock, and are never
//! relaxed because of it.

use std::fs;
use std::io;
use std::net::{SocketAddr, UdpSocket};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const CONFIG: &str = "/etc/flint/time";
const DEFAULT_SERVERS: &[&str] = &["pool.ntp.org", "time.cloudflare.com"];
/// Seconds between 1900 (NTP's epoch) and 1970.
const NTP_UNIX: u64 = 2_208_988_800;
/// No earlier than 2026-12-01 and no later than 2100: anything outside is a bad answer.
pub const FLOOR: u64 = 1_796_083_200;
pub const CEILING: u64 = 4_102_444_800;
/// Smaller differences are left alone.
const STEP_MIN: f64 = 0.1;
const RESYNC: Duration = Duration::from_secs(6 * 3600);

/// A time as NTP's 64-bit fixed point (seconds since 1900 . fraction).
pub fn to_ntp(t: Duration) -> u64 {
    let secs = t.as_secs() + NTP_UNIX;
    let frac = (u64::from(t.subsec_nanos()) << 32) / 1_000_000_000;
    (secs << 32) | frac
}

/// NTP fixed point to seconds since 1970 (as f64; may be negative for bad input).
pub fn from_ntp(v: u64) -> f64 {
    (v >> 32) as f64 - NTP_UNIX as f64 + (v & 0xFFFF_FFFF) as f64 / 4_294_967_296.0
}

/// A client request (version 4, mode 3) carrying `transmit` as its transmit timestamp.
pub fn request(transmit: u64) -> [u8; 48] {
    let mut p = [0u8; 48];
    p[0] = 0x23; // LI 0, VN 4, mode 3
    p[40..48].copy_from_slice(&transmit.to_be_bytes());
    p
}

/// The server's receive and transmit timestamps from a reply to the request that carried
/// `sent`, or why the reply is not usable.
pub fn parse_reply(p: &[u8], sent: u64) -> Result<(u64, u64), &'static str> {
    if p.len() < 48 {
        return Err("short reply");
    }
    if p[0] & 0x07 != 4 {
        return Err("not a server reply");
    }
    if p[0] >> 6 == 3 {
        return Err("server is not synchronised");
    }
    if !(1..=15).contains(&p[1]) {
        return Err("bad stratum (or the server says to go away)");
    }
    let ts = |o: usize| u64::from_be_bytes(p[o..o + 8].try_into().unwrap());
    if ts(24) != sent {
        return Err("reply to some other request");
    }
    let (recv, xmit) = (ts(32), ts(40));
    if recv == 0 || xmit == 0 {
        return Err("empty timestamps");
    }
    Ok((recv, xmit))
}

/// The clock offset: ((T2 - T1) + (T3 - T4)) / 2, all as seconds since 1970.
pub fn offset(t1: f64, t2: f64, t3: f64, t4: f64) -> f64 {
    ((t2 - t1) + (t3 - t4)) / 2.0
}

/// Is `now + off` a believable time?
pub fn plausible(now: f64, off: f64) -> bool {
    let t = now + off;
    t >= FLOOR as f64 && t <= CEILING as f64
}

pub fn servers(config: &str) -> Vec<String> {
    let v: Vec<String> = config
        .lines()
        .map(|l| l.split('#').next().unwrap_or("").trim())
        .filter_map(|l| l.strip_prefix("server").filter(|r| r.starts_with(char::is_whitespace)))
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    if v.is_empty() {
        DEFAULT_SERVERS.iter().map(|s| s.to_string()).collect()
    } else {
        v
    }
}

fn now() -> Duration {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default()
}

/// Ask one server; the offset to apply to the clock, in seconds.
fn ask(addr: SocketAddr) -> io::Result<f64> {
    let bind: SocketAddr = if addr.is_ipv4() { "0.0.0.0:0".parse().unwrap() } else { "[::]:0".parse().unwrap() };
    let sock = UdpSocket::bind(bind)?;
    sock.connect(addr)?;
    sock.set_read_timeout(Some(Duration::from_secs(3)))?;
    // The transmit timestamp doubles as the request's id: its low bits are random.
    let mut rnd = [0u8; 4];
    fs::File::open("/dev/urandom").and_then(|mut f| io::Read::read_exact(&mut f, &mut rnd))?;
    let t1 = now();
    let sent = (to_ntp(t1) & !0xFFFF_FFFF) | u64::from(u32::from_le_bytes(rnd));
    sock.send(&request(sent))?;
    let mut buf = [0u8; 128];
    loop {
        let n = sock.recv(&mut buf)?;
        let t4 = now();
        match parse_reply(&buf[..n], sent) {
            // T1 is when the request went out: `sent` has random bits in its fraction.
            Ok((recv, xmit)) => return Ok(offset(t1.as_secs_f64(), from_ntp(recv), from_ntp(xmit), t4.as_secs_f64())),
            Err("reply to some other request") => continue,
            Err(e) => return Err(io::Error::new(io::ErrorKind::InvalidData, e)),
        }
    }
}

fn step(off: f64) -> io::Result<()> {
    let t = now().as_secs_f64() + off;
    let ts = libc::timespec { tv_sec: t.floor() as _, tv_nsec: ((t - t.floor()) * 1e9) as libc::c_long };
    // SAFETY: clock_settime with a valid timespec.
    if unsafe { libc::clock_settime(libc::CLOCK_REALTIME, &ts) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// One round over the servers. Ok(offset applied) or the last error.
pub fn sync_once(servers: &[String], verbose: bool) -> Result<f64, String> {
    let mut last = "no servers".to_string();
    for name in servers {
        let addrs = match crate::dns::resolve(name) {
            Ok(a) => a,
            Err(e) => {
                last = format!("{name}: {e}");
                continue;
            }
        };
        for ip in addrs.into_iter().take(3) {
            match ask(SocketAddr::new(ip, 123)) {
                Ok(off) if plausible(now().as_secs_f64(), off) => {
                    if off.abs() >= STEP_MIN {
                        step(off).map_err(|e| format!("cannot set the clock: {e}"))?;
                    }
                    if verbose {
                        eprintln!("timesync: {name} ({ip}): clock {} by {off:+.3} s", if off.abs() >= STEP_MIN { "set" } else { "already right, off" });
                    }
                    return Ok(off);
                }
                Ok(off) => last = format!("{name} ({ip}): implausible time (offset {off:+.0} s)"),
                Err(e) => last = format!("{name} ({ip}): {e}"),
            }
        }
    }
    Err(last)
}

/// `timesync [-1]`: keep the clock right (a service); `-1` syncs once and exits.
pub fn timesync(args: Vec<String>) -> i32 {
    let once = args.iter().skip(1).any(|a| a == "-1" || a == "--once");
    // SAFETY: plain query.
    if unsafe { libc::geteuid() } != 0 {
        eprintln!("timesync: setting the clock needs root");
        return 1;
    }
    let list = servers(&fs::read_to_string(CONFIG).unwrap_or_default());
    let mut wait = Duration::from_secs(2);
    loop {
        match sync_once(&list, true) {
            Ok(_) if once => return 0,
            Ok(_) => {
                wait = Duration::from_secs(2);
                std::thread::sleep(RESYNC);
            }
            Err(e) if once => {
                eprintln!("timesync: {e}");
                return 1;
            }
            Err(e) => {
                // Usually the network is not up yet: try again soon, then less often.
                if wait >= Duration::from_secs(60) {
                    eprintln!("timesync: {e}; trying again in {} s", wait.as_secs());
                }
                std::thread::sleep(wait);
                wait = (wait * 2).min(Duration::from_secs(300));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ntp_round_trip() {
        let t = Duration::new(1_800_000_000, 250_000_000);
        let v = to_ntp(t);
        assert_eq!(v >> 32, 1_800_000_000 + NTP_UNIX);
        assert!((from_ntp(v) - 1_800_000_000.25).abs() < 1e-6);
    }

    fn reply(sent: u64, recv: u64, xmit: u64) -> [u8; 48] {
        let mut p = [0u8; 48];
        p[0] = 0x24; // LI 0, VN 4, mode 4
        p[1] = 2;
        p[24..32].copy_from_slice(&sent.to_be_bytes());
        p[32..40].copy_from_slice(&recv.to_be_bytes());
        p[40..48].copy_from_slice(&xmit.to_be_bytes());
        p
    }

    #[test]
    fn replies() {
        let sent = 0x1234_5678_9abc_def0;
        assert_eq!(request(sent)[0], 0x23);
        assert_eq!(&request(sent)[40..48], &sent.to_be_bytes());
        assert_eq!(parse_reply(&reply(sent, 5, 6), sent), Ok((5, 6)));
        assert!(parse_reply(&reply(sent, 5, 6), sent + 1).is_err()); // not ours
        assert!(parse_reply(&reply(sent, 5, 6)[..40], sent).is_err());
        let mut p = reply(sent, 5, 6);
        p[1] = 0; // kiss-o'-death
        assert!(parse_reply(&p, sent).is_err());
        let mut p = reply(sent, 5, 6);
        p[0] = 0xE4; // alarm: not synchronised
        assert!(parse_reply(&p, sent).is_err());
        let mut p = reply(sent, 5, 6);
        p[0] = 0x23; // a client packet
        assert!(parse_reply(&p, sent).is_err());
    }

    #[test]
    fn offsets() {
        // client 10 s behind, 0.2 s each way
        assert!((offset(100.0, 110.2, 110.3, 100.5) - 10.0).abs() < 1e-9);
        assert!(plausible(FLOOR as f64 + 5.0, 0.0));
        assert!(plausible(0.0, FLOOR as f64 + 1.0)); // a dead RTC at 1970 gets fixed
        assert!(!plausible(FLOOR as f64 + 5.0, -3600.0 * 24.0 * 365.0));
        assert!(!plausible(FLOOR as f64, CEILING as f64));
    }

    #[test]
    fn server_list() {
        assert_eq!(servers(""), vec!["pool.ntp.org", "time.cloudflare.com"]);
        assert_eq!(servers("# mine\nserver ntp.example.org  # lan\nservers x\n"), vec!["ntp.example.org"]);
    }
}
