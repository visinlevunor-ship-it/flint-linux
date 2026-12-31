//! EAP: logging in to an enterprise Wi-Fi network (a school, an office, eduroam) with a user name
//! and a password. PEAP and TTLS both make a TLS connection to the login server first and send
//! the password through it: PEAP with MS-CHAPv2, TTLS with MS-CHAPv2 or PAP.
//!
//! The server's certificate is remembered from the first login. A different one later is refused:
//! it could be somebody else's access point collecting passwords.

use flint_crypto::sha256;
use flint_crypto::x509::Certificate;

use crate::mschap;
use crate::tls12::Client;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Login {
    pub user: String,
    pub password: String,
    /// SHA-256 of the server's certificate, from the first login on.
    pub server: Option<[u8; 32]>,
    /// Send the password as it is (inside TLS), for servers that cannot check it otherwise.
    pub pap: bool,
}

const REQUEST: u8 = 1;
const RESPONSE: u8 = 2;
const SUCCESS: u8 = 3;
const FAILURE: u8 = 4;

const IDENTITY: u8 = 1;
const NOTIFICATION: u8 = 2;
const NAK: u8 = 3;
const TTLS: u8 = 21;
const PEAP: u8 = 25;
const MSCHAPV2: u8 = 26;
const TLV: u8 = 33;

const LENGTH: u8 = 0x80;
const MORE: u8 = 0x40;
const START: u8 = 0x20;

/// As much TLS as goes into one message.
const PIECE: usize = 1300;

pub const WRONG: &str = "wrong user name or password";
pub const OTHER_SERVER: &str = "the login server is not the one from last time, so nothing was sent to it. If your school or company really changed it, run: net wifi forget, then connect again";

/// What comes out of a message from the access point.
#[derive(Debug, PartialEq)]
pub enum Step {
    Send(Vec<u8>),
    /// Logged in: the key for the 4-way handshake.
    Done([u8; 32]),
    Nothing,
}
enum Inner {
    /// Waiting for the server's question.
    Start,
    /// Our MS-CHAPv2 answer is out: what the server has to say to prove itself.
    Answered(String),
    Proven,
}
pub struct Peer {
    login: Login,
    challenge: [u8; 16],
    method: u8,
    tls: Option<Client>,
    /// Pieces received, and what is still to be sent.
    received: Vec<u8>,
    out: Vec<u8>,
    first: usize,
    checked: bool,
    inner: Inner,
}

type Res<T> = Result<T, String>;

fn packet(code: u8, id: u8, body: &[u8]) -> Vec<u8> {
    let mut p = vec![code, id];
    p.extend(((body.len() + 4) as u16).to_be_bytes());
    p.extend_from_slice(body);
    p
}
/// A Diameter attribute, padded to four bytes.
fn avp(code: u32, vendor: u32, data: &[u8]) -> Vec<u8> {
    let head = if vendor == 0 { 8 } else { 12 };
    let mut a = code.to_be_bytes().to_vec();
    a.push(if vendor == 0 { 0x40 } else { 0xc0 });
    a.extend_from_slice(&((head + data.len()) as u32).to_be_bytes()[1..]);
    if vendor != 0 {
        a.extend(vendor.to_be_bytes());
    }
    a.extend_from_slice(data);
    while a.len() % 4 != 0 {
        a.push(0);
    }
    a
}
/// The attributes in `b`: code, vendor and data.
fn avps(mut b: &[u8]) -> Vec<(u32, u32, &[u8])> {
    let mut v = Vec::new();
    while b.len() >= 8 {
        let n = |i: usize| u32::from_be_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
        let (code, len) = (n(0), (n(4) & 0xff_ffff) as usize);
        let vendor = b[4] & 0x80 != 0 && b.len() >= 12;
        let head = if vendor { 12 } else { 8 };
        if len < head || len > b.len() {
            break;
        }
        v.push((code, if vendor { n(8) } else { 0 }, &b[head..len]));
        b = &b[len.next_multiple_of(4).min(b.len())..];
    }
    v
}

impl Peer {
    /// `challenge`: 16 random bytes.
    pub fn new(login: Login, challenge: [u8; 16]) -> Peer {
        Peer { login, challenge, method: 0, tls: None, received: Vec::new(), out: Vec::new(), first: 0, checked: false, inner: Inner::Start }
    }
    /// The certificate of the server, once the login went through TLS.
    pub fn server(&self) -> Option<([u8; 32], String)> {
        let c = &self.tls.as_ref()?.certificate;
        Some((sha256::digest(c), Certificate::parse(c)?.common_name))
    }
    /// The name everybody around can read. With user@school the server is found by what follows
    /// the @, so the user can stay unnamed until there is TLS.
    fn outer_identity(&self) -> String {
        match self.login.user.rsplit_once('@') {
            Some((_, realm)) => format!("anonymous@{realm}"),
            None => self.login.user.clone(),
        }
    }
    /// Handle an EAP packet.
    pub fn handle(&mut self, p: &[u8]) -> Res<Step> {
        if p.len() < 4 {
            return Ok(Step::Nothing);
        }
        let len = usize::from(p[2]) << 8 | usize::from(p[3]);
        let Some(body) = p.get(4..len) else { return Ok(Step::Nothing) };
        let id = p[1];
        match p[0] {
            SUCCESS => {
                // Only worth something after the server has shown that it knows the password.
                let done = matches!(self.inner, Inner::Proven);
                let Some(t) = self.tls.as_ref().filter(|t| t.ready() && done) else { return Err("the access point let us in without a login, so it was not trusted".into()) };
                let label = if self.method == PEAP { "client EAP encryption" } else { "ttls keying material" };
                Ok(Step::Done(t.export(label, 64)[..32].try_into().unwrap()))
            }
            FAILURE => Err(if self.tls.as_ref().is_some_and(Client::ready) { WRONG.into() } else { "the login server refused before asking for the password (is the user name right? some need name@school)".into() }),
            REQUEST => {
                let Some((kind, data)) = body.split_first() else { return Ok(Step::Nothing) };
                let answer = match *kind {
                    IDENTITY => [&[IDENTITY][..], self.outer_identity().as_bytes()].concat(),
                    NOTIFICATION => vec![NOTIFICATION],
                    PEAP | TTLS => {
                        let Some(a) = self.tunnel(*kind, data)? else { return Ok(Step::Nothing) };
                        a
                    }
                    _ => vec![NAK, PEAP, TTLS],
                };
                Ok(Step::Send(packet(RESPONSE, id, &answer)))
            }
            _ => Ok(Step::Nothing),
        }
    }
    /// One message of PEAP or TTLS.
    fn tunnel(&mut self, kind: u8, data: &[u8]) -> Res<Option<Vec<u8>>> {
        let Some((&flags, mut rest)) = data.split_first() else { return Ok(None) };
        if flags & START != 0 {
            let (tls, hello) = Client::new()?;
            self.tls = Some(tls);
            self.method = kind;
            self.received.clear();
            self.checked = false;
            self.inner = Inner::Start;
            self.queue(hello);
            return Ok(Some(self.piece()));
        }
        if kind != self.method || self.tls.is_none() {
            return Ok(None);
        }
        if flags & LENGTH != 0 {
            rest = rest.get(4..).ok_or("a login message is too short")?;
        }
        if rest.is_empty() && !self.out.is_empty() {
            return Ok(Some(self.piece())); // go on
        }
        self.received.extend_from_slice(rest);
        if self.received.len() > 1 << 17 {
            return Err("a login message is too long".into());
        }
        if flags & MORE != 0 {
            return Ok(Some(vec![self.method, 0]));
        }
        let all = std::mem::take(&mut self.received);
        let tls = self.tls.as_mut().unwrap();
        let was_ready = tls.ready();
        let (mut reply, inside) = tls.receive(&all)?;
        // Look at the certificate as soon as it is there, before anything secret is sent.
        if !self.checked && !self.tls.as_ref().unwrap().certificate.is_empty() {
            self.checked = true;
            let seen = sha256::digest(&self.tls.as_ref().unwrap().certificate);
            if self.login.server.is_some_and(|s| s != seen) {
                return Err(OTHER_SERVER.into());
            }
        }
        if self.tls.as_ref().unwrap().ready() {
            let say = match self.method {
                TTLS if !was_ready => Some(self.ttls_first()),
                TTLS => self.ttls_answer(&inside)?,
                _ if inside.is_empty() => None,
                _ => self.peap_inner(&inside)?,
            };
            if let Some(s) = say {
                reply.extend(self.tls.as_mut().unwrap().seal(&s));
            }
        }
        self.queue(reply);
        Ok(Some(self.piece()))
    }
    fn queue(&mut self, tls: Vec<u8>) {
        self.first = tls.len();
        self.out = tls;
    }
    /// The next piece of what is to be sent.
    fn piece(&mut self) -> Vec<u8> {
        let rest = self.out.split_off(self.out.len().min(PIECE));
        let now = std::mem::replace(&mut self.out, rest);
        let mut flags = if self.out.is_empty() { 0 } else { MORE };
        let start = self.first > PIECE && now.len() + self.out.len() == self.first;
        if start {
            flags |= LENGTH;
        }
        let mut b = vec![self.method, flags];
        if start {
            b.extend((self.first as u32).to_be_bytes());
        }
        b.extend(now);
        b
    }

    // --- PEAP: EAP again, inside ----------------------------------------------------------------------

    fn peap_inner(&mut self, b: &[u8]) -> Res<Option<Vec<u8>>> {
        // Inner messages come without their header, except for the one that ends it all.
        let whole = b.len() >= 5 && matches!(b[0], REQUEST | SUCCESS | FAILURE) && usize::from(b[2]) << 8 | usize::from(b[3]) == b.len();
        let (id, m) = if whole { (b[1], &b[4..]) } else { (0, b) };
        if whole && b[0] == FAILURE {
            return Err(WRONG.into());
        }
        let Some((&kind, data)) = m.split_first() else { return Ok(None) };
        let answer = match kind {
            IDENTITY => [&[IDENTITY][..], self.login.user.as_bytes()].concat(),
            NOTIFICATION => vec![NOTIFICATION],
            MSCHAPV2 => {
                let mut a = vec![MSCHAPV2];
                a.extend(self.mschap(data)?);
                a
            }
            TLV => {
                // The result: type 3 (perhaps marked mandatory), 1 for success.
                let mut t = data;
                let mut ok = None;
                while t.len() >= 4 {
                    let len = usize::from(t[2]) << 8 | usize::from(t[3]);
                    if t[0] & 0x3f == 0 && t[1] == 3 && len == 2 && t.len() >= 6 {
                        ok = Some(t[5] == 1);
                    }
                    t = t.get(4 + len..).unwrap_or(&[]);
                }
                let proven = matches!(self.inner, Inner::Proven);
                match ok {
                    Some(true) if proven => {}
                    Some(false) => return Err(WRONG.into()),
                    _ => return Err("the login server did not prove that it knows your password".into()),
                }
                return Ok(Some(packet(RESPONSE, id, &[TLV, 0x80, 3, 0, 2, 0, 1])));
            }
            _ => vec![NAK, MSCHAPV2],
        };
        Ok(Some(if whole { packet(RESPONSE, id, &answer) } else { answer }))
    }
    fn mschap(&mut self, d: &[u8]) -> Res<Vec<u8>> {
        let bad = || "the login server's messages make no sense".to_string();
        let id = *d.get(1).ok_or_else(bad)?;
        match d[0] {
            // Challenge: size 16, the challenge, the server's name
            1 => {
                let c: [u8; 16] = d.get(5..21).ok_or_else(bad)?.try_into().unwrap();
                let (user, pass) = (self.login.user.as_bytes(), &self.login.password);
                let r = mschap::response(pass, user, &c, &self.challenge);
                self.inner = Inner::Answered(mschap::authenticator(pass, user, &c, &self.challenge, &r));
                let mut a = vec![2, id];
                a.extend(((54 + user.len()) as u16).to_be_bytes());
                a.push(49);
                a.extend(self.challenge);
                a.extend([0; 8]);
                a.extend(r);
                a.push(0);
                a.extend_from_slice(user);
                Ok(a)
            }
            3 => {
                self.prove(d.get(4..).unwrap_or(&[]))?;
                Ok(vec![3])
            }
            4 => Err(mschap_failure(d.get(4..).unwrap_or(&[]))),
            _ => Err(bad()),
        }
    }
    /// The server's "S=...": does it know the password?
    fn prove(&mut self, message: &[u8]) -> Res<()> {
        match &self.inner {
            Inner::Answered(want) if message.len() >= 42 && message[..42].eq_ignore_ascii_case(want.as_bytes()) => {
                self.inner = Inner::Proven;
                Ok(())
            }
            _ => Err("the login server does not know your password, so it is not the right one".into()),
        }
    }

    // --- TTLS: attributes ----------------------------------------------------------------------------------

    fn ttls_first(&mut self) -> Vec<u8> {
        let (user, pass) = (self.login.user.clone(), self.login.password.clone());
        let mut m = avp(1, 0, user.as_bytes());
        if self.login.pap {
            // Padded, so that its length does not show.
            let mut p = pass.into_bytes();
            p.resize(p.len().next_multiple_of(16).max(16), 0);
            m.extend(avp(2, 0, &p));
            // PAP proves nothing about the server; its certificate has to do.
            self.inner = Inner::Proven;
            return m;
        }
        let c = self.tls.as_ref().unwrap().export("ttls challenge", 17);
        let server: [u8; 16] = c[..16].try_into().unwrap();
        let r = mschap::response(&pass, user.as_bytes(), &server, &self.challenge);
        self.inner = Inner::Answered(mschap::authenticator(&pass, user.as_bytes(), &server, &self.challenge, &r));
        const MICROSOFT: u32 = 311;
        m.extend(avp(11, MICROSOFT, &server));
        let answer = [&[c[16], 0][..], &self.challenge, &[0; 8], &r].concat();
        m.extend(avp(25, MICROSOFT, &answer));
        m
    }
    fn ttls_answer(&mut self, b: &[u8]) -> Res<Option<Vec<u8>>> {
        for (code, vendor, data) in avps(b) {
            match (code, vendor) {
                (26, 311) => self.prove(data.get(1..).unwrap_or(&[]))?,
                (2, 311) => return Err(mschap_failure(data.get(1..).unwrap_or(&[]))),
                _ => {}
            }
        }
        Ok(None)
    }
}
/// "E=691 R=0 ...": why MS-CHAPv2 failed.
fn mschap_failure(m: &[u8]) -> String {
    let m = String::from_utf8_lossy(m);
    match m.split_whitespace().find_map(|w| w.strip_prefix("E=")) {
        Some("646") => "you may not log in at this time".into(),
        Some("647") => "this account is disabled".into(),
        Some("648") => "the password has expired; change it with your school or company first".into(),
        Some("649") => "this account may not use Wi-Fi".into(),
        _ => WRONG.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn login() -> Login {
        Login { user: "ann@school.org".into(), password: "pw".into(), server: None, pap: false }
    }
    #[test]
    fn before_tls() {
        let mut p = Peer::new(login(), [7; 16]);
        assert_eq!(p.handle(&packet(REQUEST, 5, &[IDENTITY])), Ok(Step::Send(packet(RESPONSE, 5, b"\x01anonymous@school.org"))));
        assert_eq!(p.handle(&packet(REQUEST, 6, &[4, 1, 2, 3])), Ok(Step::Send(packet(RESPONSE, 6, &[NAK, PEAP, TTLS]))), "no MD5");
        assert_eq!(p.handle(&[1, 2, 0]), Ok(Step::Nothing));
        assert_eq!(p.handle(&[1, 2, 0, 90, 1]), Ok(Step::Nothing), "longer than it is");
        let Ok(Step::Send(s)) = p.handle(&packet(REQUEST, 7, &[PEAP, START])) else { panic!() };
        assert_eq!((s[1], s[4], s[5], s[6]), (7, PEAP, 0, 22), "a TLS handshake record");
        assert!(p.handle(&packet(SUCCESS, 7, &[])).is_err(), "success out of nowhere is not believed");
    }
    #[test]
    fn long_messages_go_in_pieces() {
        let mut p = Peer::new(login(), [7; 16]);
        p.method = TTLS;
        p.queue(vec![9; 3000]);
        let v = [p.piece(), p.piece(), p.piece()];
        assert_eq!(v[0][..6], [TTLS, LENGTH | MORE, 0, 0, 0x0b, 0xb8]);
        assert_eq!((v[1][1], v[2][1]), (MORE, 0));
        assert_eq!(v.iter().map(Vec::len).sum::<usize>(), 3000 + 6 + 2 + 2);
    }
    #[test]
    fn attributes() {
        let b = [avp(1, 0, b"ann"), avp(26, 311, b"\x01S=xyz")].concat();
        assert_eq!(b.len() % 4, 0);
        assert_eq!(avps(&b), vec![(1, 0, &b"ann"[..]), (26, 311, &b"\x01S=xyz"[..])]);
        assert!(avps(&[0, 0, 0, 1, 0, 0, 0, 99]).is_empty());
    }
}
