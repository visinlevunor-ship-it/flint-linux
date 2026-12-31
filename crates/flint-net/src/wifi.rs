//! Wi-Fi for netd: saved networks, scanning, joining the best known network (open,
//! WPA2, WPA3 or enterprise), staying connected through group rekeys, and reconnecting when the
//! connection drops.

use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use crate::crypto::{hex, unhex};
use crate::eap::{self, Login};
use crate::eapol::{self, Action, Supplicant};
use crate::netd::{self, log, nap, write_status, RELOAD, RUN_DIR};
use crate::nl80211::{self, Bss, Event, Nl80211, Security};
use crate::packet::{PacketSocket, ETH_P_PAE};
use crate::rtnl::{Link, Rtnl};
use crate::sae::{self, Sae};

/// Saved networks. In the image this is a symlink to the boot partition (/boot/FLINT/NETWORKS),
/// so they survive a reboot of the live system.
pub const NETWORKS: &str = "/etc/flint/networks";
/// Used when the boot partition is not writable: kept until the next reboot only.
pub const NETWORKS_VOLATILE: &str = "/run/net/networks";
/// The network `net wifi connect` asked for, by SSID in hex.
pub const WANT: &str = "/run/net/wifi-want";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Saved {
    pub ssid: Vec<u8>,
    pub secret: Secret,
}

/// What it takes to join a network.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Secret {
    Open,
    /// WPA2 works with a key made from the password; WPA3 needs the password itself.
    Password { psk: Option<[u8; 32]>, password: Option<Vec<u8>> },
    /// Enterprise: a user name and password.
    Login(Login),
}

impl Secret {
    /// Is this enough to join `bss`?
    pub fn fits(&self, bss: &Bss) -> bool {
        match (bss.security, self) {
            (Security::Open, Secret::Open) => true,
            (Security::Wpa2 | Security::Wpa2Pmf, Secret::Password { psk, .. }) => psk.is_some(),
            (Security::Wpa3, Secret::Password { password, .. }) => password.is_some(),
            (Security::Enterprise, Secret::Login(_)) => true,
            _ => false,
        }
    }
}

pub fn parse_networks(text: &str) -> Vec<Saved> {
    let mut out: Vec<Saved> = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let f: Vec<&str> = line.split_whitespace().collect();
        let Some(ssid) = f.first().and_then(|s| unhex(s)).filter(|s| !s.is_empty() && s.len() <= 32) else { continue };
        let key = |k: &str| unhex(k).and_then(|k| <[u8; 32]>::try_from(k).ok());
        let secret = match f.get(1..) {
            Some(["open"]) => Secret::Open,
            Some(["psk", k]) if key(k).is_some() => Secret::Password { psk: key(k), password: None },
            Some(["pass", p]) if unhex(p).is_some() => Secret::Password { psk: None, password: unhex(p) },
            Some(["psk", k, "pass", p]) if key(k).is_some() && unhex(p).is_some() => Secret::Password { psk: key(k), password: unhex(p) },
            Some(["user", u, "pass", p, more @ ..]) => {
                let text = |h: &str| unhex(h).and_then(|b| String::from_utf8(b).ok());
                let (Some(user), Some(password)) = (text(u), text(p)) else { continue };
                let server = more.iter().position(|w| *w == "server").and_then(|i| key(more.get(i + 1)?));
                Secret::Login(Login { user, password, server, pap: more.contains(&"pap") })
            }
            _ => continue,
        };
        out.retain(|s| s.ssid != ssid);
        out.push(Saved { ssid, secret });
    }
    out
}

pub fn format_networks(list: &[Saved]) -> String {
    let mut s = String::from("# Saved Wi-Fi networks, written by `net wifi connect`.\n# SSID (hex), then: open, or psk KEY (from the password, for WPA2), pass PASSWORD (for WPA3),\n# or user NAME pass PASSWORD server CERTIFICATE (enterprise), all in hex\n");
    for n in list {
        s.push_str(&hex(&n.ssid));
        match &n.secret {
            Secret::Open => s.push_str(" open"),
            Secret::Password { psk, password } => {
                if let Some(k) = psk {
                    s.push_str(&format!(" psk {}", hex(k)));
                }
                if let Some(p) = password {
                    s.push_str(&format!(" pass {}", hex(p)));
                }
            }
            Secret::Login(l) => {
                s.push_str(&format!(" user {} pass {}", hex(l.user.as_bytes()), hex(l.password.as_bytes())));
                if let Some(c) = l.server {
                    s.push_str(&format!(" server {}", hex(&c)));
                }
                if l.pap {
                    s.push_str(" pap");
                }
            }
        }
        s.push('\n');
    }
    s
}

pub fn load_networks() -> Vec<Saved> {
    let mut all = parse_networks(&fs::read_to_string(NETWORKS).unwrap_or_default());
    for n in parse_networks(&fs::read_to_string(NETWORKS_VOLATILE).unwrap_or_default()) {
        all.retain(|s| s.ssid != n.ssid);
        all.push(n);
    }
    all
}

/// Where NETWORKS really lives (it is normally a symlink onto the boot partition).
fn real_path(p: &Path) -> PathBuf {
    match fs::read_link(p) {
        Ok(t) if t.is_absolute() => t,
        Ok(t) => p.parent().unwrap_or(Path::new("/")).join(t),
        Err(_) => p.to_path_buf(),
    }
}

fn write_durably(path: &Path, text: &str) -> io::Result<()> {
    let dir = path.parent().unwrap_or(Path::new("/"));
    if !dir.is_dir() {
        return Err(io::Error::new(io::ErrorKind::NotFound, format!("{} does not exist (is the boot partition mounted?)", dir.display())));
    }
    let tmp = dir.join(".networks.tmp");
    {
        let mut f = fs::OpenOptions::new().write(true).create(true).truncate(true).open(&tmp)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
    }
    fs::rename(&tmp, path)?;
    // Make the rename itself durable: someone may pull the USB stick right after.
    if let Ok(d) = fs::File::open(dir) {
        let _ = d.sync_all();
    }
    Ok(())
}

/// Save the list. Ok(true) if it survives a reboot, Ok(false) if only until reboot.
pub fn save_networks(list: &[Saved]) -> io::Result<bool> {
    let text = format_networks(list);
    match write_durably(&real_path(Path::new(NETWORKS)), &text) {
        Ok(()) => {
            let _ = fs::remove_file(NETWORKS_VOLATILE);
            Ok(true)
        }
        Err(_) => {
            let _ = fs::create_dir_all(RUN_DIR);
            write_durably(Path::new(NETWORKS_VOLATILE), &text)?;
            Ok(false)
        }
    }
}

/// Turn off software radio kill switches (many laptops start with Wi-Fi soft-blocked).
pub fn unblock_rfkill() {
    // struct rfkill_event { u32 idx; u8 type; u8 op; u8 soft; u8 hard; }: CHANGE_ALL, type ALL, unblock
    let ev: [u8; 8] = [0, 0, 0, 0, 0, 3, 0, 0];
    if let Ok(mut f) = fs::OpenOptions::new().write(true).open("/dev/rfkill") {
        let _ = f.write_all(&ev);
    }
}

/// Hardware kill switch (a physical switch or a key the firmware handles) for this interface.
pub fn hard_blocked(iface: &str) -> bool {
    let Ok(rd) = fs::read_dir(format!("/sys/class/net/{iface}/phy80211")) else { return false };
    rd.flatten().any(|e| e.file_name().to_string_lossy().starts_with("rfkill") && fs::read_to_string(e.path().join("hard")).is_ok_and(|h| h.trim() == "1"))
}

pub fn ssid_text(ssid: &[u8]) -> String {
    String::from_utf8_lossy(ssid).chars().map(|c| if c.is_control() { '?' } else { c }).collect()
}

fn random32() -> [u8; 32] {
    let mut b = [0u8; 32];
    if fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut b)).is_err() {
        // Without a random source the handshake is not safe; this should never happen.
        let t = Instant::now().elapsed().as_nanos().to_le_bytes();
        b[..16].copy_from_slice(&t);
    }
    b
}

/// The network asked for, and the request's id (echoed in the status so `net` can tell
/// its own attempt from an older one).
fn wanted_request() -> Option<(Vec<u8>, String)> {
    let text = fs::read_to_string(WANT).ok()?;
    let mut w = text.split_whitespace();
    let ssid = unhex(w.next()?)?;
    Some((ssid, w.next().unwrap_or("").to_string()))
}

fn wanted() -> Option<Vec<u8>> {
    wanted_request().map(|(s, _)| s)
}

fn set_status(link: &Link, state: &str, ssid: Option<&[u8]>, more: &[(&str, String)]) {
    let mut f: Vec<(&str, String)> = vec![("state", state.into()), ("type", "wifi".into())];
    if let Some(s) = ssid {
        f.push(("ssid", ssid_text(s)));
        f.push(("ssid_hex", hex(s)));
    }
    f.extend(more.iter().cloned());
    log(&format!("STATUS {f:?}"));
    write_status(&link.name, &f);
}

/// Wait for activity on either descriptor, up to `timeout`.
fn wait_either(a: i32, b: i32, timeout: Duration) {
    let mut p = [libc::pollfd { fd: a, events: libc::POLLIN, revents: 0 }, libc::pollfd { fd: b, events: libc::POLLIN, revents: 0 }];
    // SAFETY: two valid pollfd entries.
    unsafe { libc::poll(p.as_mut_ptr(), 2, timeout.as_millis() as i32) };
}

struct Session {
    nl: Nl80211,
    events: Nl80211,
    eapol: PacketSocket,
    ifindex: u32,
    ap: [u8; 6],
    group_cipher: u32,
    supplicant: Option<Supplicant>,
    /// Enterprise: the login server's certificate (its hash and name), to remember.
    server: Option<([u8; 32], String)>,
}

impl Session {
    fn run_actions(&mut self, acts: Vec<Action>) -> io::Result<bool> {
        let mut authorized = false;
        for a in acts {
            match a {
                Action::Send(f) => self.eapol.send_to(&self.ap, &f)?,
                Action::InstallPairwise(tk) => self.nl.new_key(self.ifindex, Some(&self.ap), 0, nl80211::CIPHER_CCMP, &tk, &[])?,
                Action::InstallGroup(idx, key, rsc) => self.nl.new_key(self.ifindex, None, idx, self.group_cipher, &key, &rsc)?,
                Action::InstallManagement(idx, key, pn) => self.nl.new_key(self.ifindex, None, idx, nl80211::CIPHER_BIP, &key, &pn)?,
                Action::Authorize => {
                    self.nl.authorize(self.ifindex, &self.ap)?;
                    authorized = true;
                }
            }
        }
        Ok(authorized)
    }

    /// One look at both sockets. Returns Some(reason) if the connection ended.
    fn poll(&mut self, timeout: Duration) -> io::Result<Option<String>> {
        wait_either(self.events.sock.fd(), self.eapol.raw_fd(), timeout);
        while let Some(ev) = self.events.next_event(Duration::ZERO)? {
            if let Event::Disconnected(i, reason) = ev {
                if i == self.ifindex {
                    return Ok(Some(format!("disconnected (reason {reason})")));
                }
            }
        }
        while let Some((frame, from)) = self.eapol.recv_from(Duration::ZERO)? {
            if from != self.ap {
                continue;
            }
            if let Some(s) = self.supplicant.as_mut() {
                match s.handle(&frame) {
                    Ok(acts) => {
                        self.run_actions(acts)?;
                    }
                    Err(eapol::Error::BadMic) => log("ignored a group key message that did not verify"),
                    Err(_) => {}
                }
            }
        }
        Ok(None)
    }
}

/// WPA3's password handshake. Returns the key for the 4-way handshake.
fn sae_login(nl: &mut Nl80211, events: &Nl80211, link: &Link, bss: &Bss, password: &[u8], our_mac: &[u8; 6]) -> Result<[u8; 32], String> {
    const WRONG: &str = "wrong password (the access point did not accept it)";
    let element = if bss.h2e { Some(sae::element_by_hash(&bss.ssid, password, b"", our_mac, &bss.bssid)) } else { sae::element_by_hunting(password, our_mac, &bss.bssid) };
    let mut s = element.and_then(|e| Sae::new(e, bss.h2e, &random32(), &random32())).ok_or("cannot prepare the WPA3 handshake")?;
    let start = if bss.h2e { sae::STATUS_H2E } else { 0 };
    let mut send = |step, status, fields: &[u8]| {
        nl.authenticate_sae(link.index, bss, step, status, fields).map_err(|e| match e.raw_os_error() {
            Some(libc::EOPNOTSUPP | libc::EINVAL) => format!("this Wi-Fi card cannot do WPA3 with Flint ({e})"),
            _ => format!("cannot start connecting: {e}"),
        })
    };
    send(1, start, &s.commit(&[]))?;
    let mut keys = None;
    let mut early = None;
    let end = Instant::now() + Duration::from_secs(10);
    while Instant::now() < end {
        let (step, status, body) = match events.next_event(Duration::from_millis(500)).map_err(|e| e.to_string())? {
            Some(Event::Auth(i, [3, step, status], body)) if i == link.index => (step, status, body),
            Some(Event::AuthTimedOut(i)) if i == link.index => break,
            _ => continue,
        };
        match (step, status) {
            (1, sae::STATUS_TOKEN_NEEDED) if keys.is_none() => {
                let token = s.token(&body).ok_or("the access point sent a broken WPA3 message")?;
                send(1, start, &s.commit(&token))?;
            }
            (1, _) if status == start && keys.is_none() => {
                let k = s.process(&body).ok_or("the access point sent a broken WPA3 message")?;
                send(2, 0, &s.confirm(&k))?;
                keys = Some(k);
            }
            (2, 0) => early = Some(body),
            (2, _) => return Err(WRONG.into()),
            (_, 0 | sae::STATUS_H2E) => {}
            (_, n) => return Err(format!("the access point refused the connection (status {n})")),
        }
        if let (Some(k), Some(b)) = (&keys, &early) {
            return if s.confirmed(k, b) { Ok(k.pmk) } else { Err(WRONG.into()) };
        }
    }
    Err(if keys.is_some() { WRONG.into() } else { "the access point did not answer".into() })
}

/// Log in to an enterprise network with EAP. Returns the key for the 4-way handshake.
fn enterprise_login(s: &mut Session, link: &Link, login: &Login) -> Result<[u8; 32], String> {
    let io = |e: io::Error| e.to_string();
    // An EAPOL packet: version, type (0 EAP, 1 start), length, body
    let packet = |kind: u8, body: &[u8]| [&[2, kind][..], &(body.len() as u16).to_be_bytes(), body].concat();
    let mut peer = eap::Peer::new(login.clone(), random32()[..16].try_into().unwrap());
    s.eapol.send_to(&s.ap, &packet(1, &[])).map_err(io)?;
    let mut last: Option<(u8, Vec<u8>)> = None;
    let mut asked = Instant::now();
    let mut end = Instant::now() + Duration::from_secs(20);
    while Instant::now() < end {
        wait_either(s.events.sock.fd(), s.eapol.raw_fd(), Duration::from_millis(300));
        while let Some(ev) = s.events.next_event(Duration::ZERO).map_err(io)? {
            if let Event::Disconnected(i, reason) = ev {
                if i == link.index {
                    // 23 = the login server said no
                    return Err(if reason == 23 { eap::WRONG.into() } else { format!("disconnected during the login (reason {reason})") });
                }
            }
        }
        while let Some((frame, from)) = s.eapol.recv_from(Duration::ZERO).map_err(io)? {
            let Some(len) = frame.get(2..4).map(|l| usize::from(l[0]) << 8 | usize::from(l[1])) else { continue };
            let Some(body) = frame.get(4..4 + len).filter(|_| from == s.ap && frame[1] == 0) else { continue };
            end = Instant::now() + Duration::from_secs(20);
            // A question asked again gets the same answer again.
            if let Some((_, answer)) = last.as_ref().filter(|(id, _)| body.len() > 4 && body[0] == 1 && body[1] == *id) {
                s.eapol.send_to(&s.ap, answer).map_err(io)?;
                continue;
            }
            match peer.handle(body)? {
                eap::Step::Send(p) => {
                    let f = packet(0, &p);
                    s.eapol.send_to(&s.ap, &f).map_err(io)?;
                    last = Some((p[1], f));
                }
                eap::Step::Done(pmk) => {
                    s.server = peer.server();
                    return Ok(pmk);
                }
                eap::Step::Nothing => {}
            }
        }
        if last.is_none() && asked.elapsed() > Duration::from_secs(3) {
            s.eapol.send_to(&s.ap, &packet(1, &[])).map_err(io)?;
            asked = Instant::now();
        }
    }
    Err("the login server did not answer".into())
}

/// Associate and run the 4-way handshake. Err(message) says why it failed.
fn join(link: &Link, bss: &Bss, secret: &Secret) -> Result<Session, String> {
    let io = |e: io::Error| e.to_string();
    let mut nl = Nl80211::open().map_err(io)?;
    let events = Nl80211::events().map_err(io)?;
    let eapol = PacketSocket::open_proto(link.index, ETH_P_PAE).map_err(io)?;
    let _ = nl.disconnect(link.index);
    let our_mac: [u8; 6] = link.mac.as_slice().try_into().map_err(|_| "no MAC address".to_string())?;
    let group = bss.rsn.as_ref().map_or(nl80211::CIPHER_CCMP, |r| r.group);
    let mut ie = (bss.security != Security::Open).then(|| nl80211::rsn_ie(group, bss.akm(), bss.mfp()));
    let pmk = match secret {
        Secret::Password { password: Some(p), .. } if bss.security == Security::Wpa3 => {
            let ie = ie.get_or_insert_with(Vec::new);
            if bss.h2e {
                ie.extend_from_slice(&nl80211::RSNX_H2E);
            }
            let r = sae_login(&mut nl, &events, link, bss, p, &our_mac).and_then(|pmk| {
                nl.associate(link.index, bss, ie).map(|()| Some(pmk)).map_err(|e| format!("cannot start connecting: {e}"))
            });
            if r.is_err() {
                let _ = nl.deauthenticate(link.index, bss);
            }
            r?
        }
        _ => {
            nl.connect(link.index, bss, ie.as_deref()).map_err(|e| format!("cannot start connecting: {e}"))?;
            match secret {
                Secret::Password { psk, .. } => *psk,
                Secret::Open | Secret::Login(_) => None,
            }
        }
    };
    let mut s = Session {
        nl,
        events,
        eapol,
        ifindex: link.index,
        ap: bss.bssid,
        group_cipher: group,
        supplicant: None,
        server: None,
    };
    // Association result.
    let end = Instant::now() + Duration::from_secs(15);
    loop {
        if Instant::now() > end {
            return Err("the access point did not answer".into());
        }
        match s.events.next_event(Duration::from_millis(500)).map_err(io)? {
            Some(Event::Connected(i, status, mac)) if i == link.index => {
                if status != 0 {
                    return Err(format!("the access point refused the connection (status {status})"));
                }
                if let Some(m) = mac {
                    s.ap = m;
                }
                break;
            }
            Some(Event::Disconnected(i, r)) if i == link.index => return Err(format!("disconnected while connecting (reason {r})")),
            _ => {}
        }
    }
    let pmk = match secret {
        Secret::Login(l) => {
            let r = enterprise_login(&mut s, link, l);
            if r.is_err() {
                let _ = s.nl.disconnect(link.index);
            }
            Some(r?)
        }
        _ => pmk,
    };
    let Some(pmk) = pmk else { return Ok(s) };
    let mut supplicant = Supplicant::new(pmk, s.ap, our_mac, ie.unwrap_or_default(), random32(), bss.akm());
    if s.ap == bss.bssid {
        supplicant.ap_ie = bss.security_ie.clone();
    }
    s.supplicant = Some(supplicant);
    let end = Instant::now() + Duration::from_secs(12);
    while Instant::now() < end {
        wait_either(s.events.sock.fd(), s.eapol.raw_fd(), Duration::from_millis(300));
        while let Some(ev) = s.events.next_event(Duration::ZERO).map_err(io)? {
            if let Event::Disconnected(i, reason) = ev {
                if i == link.index {
                    // 15 = 4-way handshake timeout, 2/23 = the AP gave up on our key: a wrong password.
                    let wrong = s.supplicant.as_ref().is_some_and(|x| x.msg1_count > 0);
                    return Err(if wrong { "wrong password (the access point rejected the key)".into() } else { format!("disconnected during the handshake (reason {reason})") });
                }
            }
        }
        while let Some((frame, from)) = s.eapol.recv_from(Duration::ZERO).map_err(io)? {
            if from != s.ap {
                continue;
            }
            let sup = s.supplicant.as_mut().unwrap();
            match sup.handle(&frame) {
                Ok(acts) => {
                    if s.run_actions(acts).map_err(|e| format!("cannot install the keys: {e}"))? {
                        return Ok(s);
                    }
                }
                Err(eapol::Error::Downgrade) => {
                    let _ = s.nl.disconnect(link.index);
                    return Err("the access point's security settings changed while connecting; someone may be interfering".into());
                }
                Err(eapol::Error::BadMic) => return Err("wrong password (the key did not match)".into()),
                Err(_) => {}
            }
            if s.supplicant.as_ref().is_some_and(|x| x.msg1_count >= 3 && !x.complete) {
                return Err("wrong password (the access point rejected the key)".into());
            }
        }
    }
    let _ = s.nl.disconnect(link.index);
    Err("no answer during the handshake (wrong password?)".into())
}

/// Pick the network to join: the one asked for, else the strongest saved one.
pub fn choose<'a>(found: &'a [Bss], saved: &'a [Saved], want: Option<&[u8]>) -> Option<(&'a Bss, &'a Secret)> {
    let usable = |b: &'a Bss| saved.iter().find(|s| s.ssid == b.ssid && s.secret.fits(b)).map(|s| (b, &s.secret));
    let strongest = |only: Option<&[u8]>| found.iter().filter(|b| only.is_none_or(|w| b.ssid == w)).filter_map(usable).max_by_key(|(b, _)| b.signal);
    want.and_then(|w| strongest(Some(w))).or_else(|| strongest(None))
}

/// After the first login: from now on only this server gets the password.
fn remember_server(ssid: &[u8], hash: &[u8; 32], name: &str) {
    let mut list = load_networks();
    let Some(Saved { secret: Secret::Login(l), .. }) = list.iter_mut().find(|s| s.ssid == ssid) else { return };
    if l.server.is_some() {
        return;
    }
    l.server = Some(*hash);
    log(&format!("{}: remembering the login server \"{name}\"", ssid_text(ssid)));
    if let Err(e) = save_networks(&list) {
        log(&format!("cannot remember the login server: {e}"));
    }
}

pub fn manage(link: &Link, stop: &AtomicBool) {
    let mut failures: Vec<(Vec<u8>, Instant)> = Vec::new();
    let mut reported_no_radio = false;
    while !stop.load(Ordering::SeqCst) {
        if hard_blocked(&link.name) {
            if !reported_no_radio {
                log(&format!("{}: Wi-Fi is switched off by a hardware switch or key", link.name));
                reported_no_radio = true;
            }
            set_status(link, "radio-off", None, &[]);
            nap(Duration::from_secs(3), stop);
            continue;
        }
        let reload = RELOAD.load(Ordering::SeqCst);
        let (mut nl, events) = match (Nl80211::open(), Nl80211::events()) {
            (Ok(a), Ok(b)) => (a, b),
            (Err(e), _) | (_, Err(e)) => {
                set_status(link, "error", None, &[("error", e.to_string())]);
                nap(Duration::from_secs(5), stop);
                continue;
            }
        };
        // Only client interfaces are ours: an access point (hostapd) or monitor interface is not.
        if let Ok(t) = nl.iftype(link.index) {
            if t != nl80211::IFTYPE_STATION {
                set_status(link, "not-managed", None, &[("error", format!("interface type {t} is not a client"))]);
                wait_reload(reload, Duration::from_secs(10), stop);
                continue;
            }
        }
        let saved = load_networks();
        if saved.is_empty() {
            set_status(link, "no-saved-networks", None, &[]);
            wait_reload(reload, Duration::from_secs(30), stop);
            continue;
        }
        let _ = Rtnl::open().and_then(|mut r| r.set_up(link.index, true));
        set_status(link, "scanning", None, &[]);
        let found = match nl.scan(&events, link.index) {
            Ok(f) => f,
            Err(e) => {
                set_status(link, "error", None, &[("error", format!("scan failed: {e}"))]);
                nap(Duration::from_secs(5), stop);
                continue;
            }
        };
        // Networks that just failed (say, a wrong password) wait a minute, unless asked for again.
        failures.retain(|(_, t)| t.elapsed() < Duration::from_secs(60));
        let want = wanted();
        let candidates: Vec<Bss> = found.iter().filter(|b| want.as_deref() == Some(&b.ssid[..]) || !failures.iter().any(|(s, _)| *s == b.ssid)).cloned().collect();
        let Some((bss, secret)) = choose(&candidates, &saved, want.as_deref()) else {
            let msg = match &want {
                Some(w) if !found.iter().any(|b| &b.ssid == w) => format!("{} is not in range", ssid_text(w)),
                _ => "no saved network in range".into(),
            };
            let mut more: Vec<(&str, String)> = wanted_request().map(|(_, id)| vec![("request", id)]).unwrap_or_default();
            more.push(("error", msg));
            set_status(link, "searching", want.as_deref(), &more);
            wait_reload(reload, Duration::from_secs(20), stop);
            continue;
        };
        let bss = bss.clone();
        let request: Vec<(&str, String)> = match wanted_request() {
            Some((w, id)) if w == bss.ssid => vec![("request", id)],
            _ => Vec::new(),
        };
        set_status(link, "connecting", Some(&bss.ssid), &request);
        let mut session = match join(link, &bss, secret) {
            Ok(s) => s,
            Err(e) => {
                log(&format!("{}: {}: {e}", link.name, ssid_text(&bss.ssid)));
                let mut more = request.clone();
                more.push(("error", e));
                set_status(link, "failed", Some(&bss.ssid), &more);
                failures.push((bss.ssid.clone(), Instant::now()));
                // Only this request is answered: a newer one, made while this attempt ran, stays.
                let answered = |(ssid, id): (Vec<u8>, String)| ssid == bss.ssid && request.first().is_some_and(|r| r.1 == id);
                if wanted_request().is_some_and(answered) {
                    let _ = fs::remove_file(WANT);
                }
                if !request.is_empty() {
                    // `net` is waiting for this answer: leave it there long enough to be read, even
                    // if the signal that came with the request arrives only now.
                    nap(Duration::from_secs(1), stop);
                }
                wait_reload(reload, Duration::from_secs(5), stop);
                continue;
            }
        };
        log(&format!("{}: connected to {}", link.name, ssid_text(&bss.ssid)));
        if let Some((hash, name)) = &session.server {
            remember_server(&bss.ssid, hash, name);
        }
        let mut extra = vec![("type", "wifi".to_string()), ("ssid", ssid_text(&bss.ssid)), ("ssid_hex", hex(&bss.ssid)), ("signal", format!("{} dBm", bss.signal)), ("bssid", crate::rtnl::mac_text(&bss.bssid))];
        extra.extend(request.iter().cloned());
        let conn_stop = Arc::new(AtomicBool::new(false));
        let dhcp = {
            let (l, s, x, m) = (link.clone(), conn_stop.clone(), extra.clone(), netd::metric_for(link));
            thread::spawn(move || {
                let x: Vec<(&str, String)> = x.iter().map(|(k, v)| (*k, v.clone())).collect();
                netd::run_dhcp(&l, m, &s, &x)
            })
        };
        let mut seen_reload = RELOAD.load(Ordering::SeqCst);
        let reason = loop {
            if stop.load(Ordering::SeqCst) {
                let _ = session.nl.disconnect(link.index);
                break "stopping".to_string();
            }
            let r = RELOAD.load(Ordering::SeqCst);
            if r != seen_reload {
                seen_reload = r;
                let still_saved = load_networks().iter().any(|s| s.ssid == bss.ssid);
                let other_wanted = wanted().is_some_and(|w| w != bss.ssid);
                if !still_saved || other_wanted {
                    let _ = session.nl.disconnect(link.index);
                    break "switching networks".to_string();
                }
            }
            match session.poll(Duration::from_secs(1)) {
                Ok(Some(r)) => break r,
                Ok(None) => {}
                Err(e) => break format!("error: {e}"),
            }
        };
        log(&format!("{}: {} ({reason})", link.name, ssid_text(&bss.ssid)));
        conn_stop.store(true, Ordering::SeqCst);
        let _ = dhcp.join();
        if let Ok(mut r) = Rtnl::open() {
            let _ = r.flush_addresses(link.index);
        }
        nap(Duration::from_secs(1), stop);
    }
    if let Ok(mut nl) = Nl80211::open() {
        let _ = nl.disconnect(link.index);
    }
    netd::clear_status(&link.name);
}

/// Sleep until SIGHUP (RELOAD changes), `d` passes, or `stop`.
fn wait_reload(seen: u32, d: Duration, stop: &AtomicBool) {
    let end = Instant::now() + d;
    while Instant::now() < end && !stop.load(Ordering::SeqCst) && RELOAD.load(Ordering::SeqCst) == seen {
        thread::sleep(Duration::from_millis(200));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bss(ssid: &str, signal: i32, security: Security) -> Bss {
        Bss { bssid: [0; 6], freq: 2412, signal, ssid: ssid.as_bytes().to_vec(), rsn: None, security_ie: Vec::new(), h2e: false, security, associated: false }
    }

    fn key(k: u8) -> Secret {
        Secret::Password { psk: Some([k; 32]), password: None }
    }

    #[test]
    fn networks_file() {
        let list = vec![Saved { ssid: b"home wifi".to_vec(), secret: key(0xAB) }, Saved { ssid: b"new".to_vec(), secret: Secret::Password { psk: None, password: Some(b"p w".to_vec()) } }, Saved { ssid: b"both".to_vec(), secret: Secret::Password { psk: Some([1; 32]), password: Some(b"pw".to_vec()) } }, Saved { ssid: b"cafe".to_vec(), secret: Secret::Open }];
        let text = format_networks(&list);
        assert_eq!(parse_networks(&text), list);
        let messy = format!("{text}\nzz psk 00\n{} psk 1234\n{} open\n", hex(b"x"), hex(b"cafe"));
        assert_eq!(parse_networks(&messy), list, "bad lines skipped, duplicates keep the last");
    }

    #[test]
    fn choosing_a_network() {
        let found = vec![bss("cafe", -40, Security::Open), bss("home", -70, Security::Wpa2), bss("home", -60, Security::Wpa2), bss("work", -30, Security::Enterprise)];
        let saved = vec![Saved { ssid: b"home".to_vec(), secret: key(1) }, Saved { ssid: b"cafe".to_vec(), secret: Secret::Open }, Saved { ssid: b"work".to_vec(), secret: key(2) }];
        let (b, k) = choose(&found, &saved, None).unwrap();
        assert_eq!((b.ssid.as_slice(), b.signal, k), (&b"cafe"[..], -40, &Secret::Open), "strongest usable");
        let (b, k) = choose(&found, &saved, Some(b"home")).unwrap();
        assert_eq!((b.ssid.as_slice(), b.signal, k), (&b"home"[..], -60, &key(1)), "asked for, strongest access point of it");
        assert!(choose(&found[3..], &saved, None).is_none(), "a password alone is not enough for enterprise");
        let user = Secret::Login(Login { user: "ann".into(), password: "p w".into(), server: Some([3; 32]), pap: true });
        let work = [Saved { ssid: b"work".to_vec(), secret: user }];
        assert!(choose(&found, &work, None).is_some());
        assert_eq!(parse_networks(&format_networks(&work)), work);
        assert!(choose(&found, &[], None).is_none());
        // A key made from the password is not enough for WPA3.
        let wpa3 = [bss("home", -50, Security::Wpa3)];
        assert!(choose(&wpa3, &saved, None).is_none());
        let saved = [Saved { ssid: b"home".to_vec(), secret: Secret::Password { psk: None, password: Some(b"pw".to_vec()) } }];
        assert!(choose(&wpa3, &saved, None).is_some());
    }
}
