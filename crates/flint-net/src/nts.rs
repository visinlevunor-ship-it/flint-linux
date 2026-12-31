//! Network Time Security (RFC 8915): time from a server that proves who it is. A TLS connection
//! with a checked certificate agrees on keys and hands out cookies; the time itself then comes
//! in ordinary NTP packets that are authenticated with those keys.

use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream, UdpSocket};
use std::sync::OnceLock;
use std::time::Duration;

use flint_crypto::aes::Aes128;
use flint_crypto::x509::Certificate;
use flint_crypto::{ct_eq, random};
use flint_web::tls::TlsStream;

use crate::crypto::cmac;
use crate::timesync::{from_ntp, now, offset, parse_reply, request};

fn err(m: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, m.into())
}

/// The authorities that time servers use.
pub fn roots() -> &'static [Certificate] {
    static ROOTS: OnceLock<Vec<Certificate>> = OnceLock::new();
    const DER: [&[u8]; 10] = [
        include_bytes!("roots/isrg-x1.der"),
        include_bytes!("roots/isrg-x2.der"),
        include_bytes!("roots/sslcom-ecc.der"),
        include_bytes!("roots/sslcom-rsa.der"),
        include_bytes!("roots/sslcom-tls-ecc.der"),
        include_bytes!("roots/digicert-g2.der"),
        include_bytes!("roots/digicert-g3.der"),
        include_bytes!("roots/gts-r1.der"),
        include_bytes!("roots/gts-r4.der"),
        include_bytes!("roots/globalsign-r46.der"),
    ];
    ROOTS.get_or_init(|| DER.iter().filter_map(|d| Certificate::parse(d)).collect())
}

// --- AES-SIV-CMAC-256 (RFC 5297) ---------------------------------------------------------------------

fn s2v(key: &[u8; 16], parts: &[&[u8]], text: &[u8]) -> [u8; 16] {
    let double = |b: u128| (b << 1) ^ (0x87 & 0u128.wrapping_sub(b >> 127));
    let mac = |b: &[u8]| u128::from_be_bytes(cmac(key, b));
    let mut d = mac(&[0; 16]);
    for p in parts {
        d = double(d) ^ mac(p);
    }
    if text.len() >= 16 {
        let mut t = text.to_vec();
        let at = t.len() - 16;
        for (x, y) in t[at..].iter_mut().zip(d.to_be_bytes()) {
            *x ^= y;
        }
        return cmac(key, &t);
    }
    let mut pad = [0; 16];
    pad[..text.len()].copy_from_slice(text);
    pad[text.len()] = 0x80;
    cmac(key, &(double(d) ^ u128::from_be_bytes(pad)).to_be_bytes())
}
fn counter(key: &[u8; 16], v: &[u8; 16], data: &mut [u8]) {
    let aes = Aes128::new(key);
    // Two bits are cleared, so that adding never carries far.
    let mut n = u128::from_be_bytes(*v) & !(1 << 63 | 1 << 31);
    for c in data.chunks_mut(16) {
        let mut b = n.to_be_bytes();
        aes.encrypt(&mut b);
        for (x, y) in c.iter_mut().zip(b) {
            *x ^= y;
        }
        n = n.wrapping_add(1);
    }
}
pub fn siv_seal(key: &[u8; 32], parts: &[&[u8]], text: &[u8]) -> Vec<u8> {
    let (mac, enc) = (key[..16].try_into().unwrap(), key[16..].try_into().unwrap());
    let v = s2v(&mac, parts, text);
    let mut c = text.to_vec();
    counter(&enc, &v, &mut c);
    [&v[..], &c].concat()
}
pub fn siv_open(key: &[u8; 32], parts: &[&[u8]], sealed: &[u8]) -> Option<Vec<u8>> {
    let (mac, enc) = (key[..16].try_into().unwrap(), key[16..].try_into().unwrap());
    let v: [u8; 16] = sealed.get(..16)?.try_into().unwrap();
    let mut t = sealed[16..].to_vec();
    counter(&enc, &v, &mut t);
    ct_eq(&s2v(&mac, parts, &t), &v).then_some(t)
}

// --- agreeing on keys -------------------------------------------------------------------------------------

const PORT: u16 = 4460;
const SIV: u16 = 15;

#[derive(Debug, Default, PartialEq)]
struct Agreement {
    cookies: Vec<Vec<u8>>,
    server: Option<String>,
    port: Option<u16>,
}
/// The server's answer, once it is whole: None if more is to come.
fn parse_agreement(mut b: &[u8]) -> io::Result<Option<Agreement>> {
    let mut a = Agreement::default();
    let (mut ntp, mut siv) = (false, false);
    while b.len() >= 4 {
        let (kind, len) = (u16::from_be_bytes([b[0], b[1]]), usize::from(b[2]) << 8 | usize::from(b[3]));
        let Some(body) = b.get(4..4 + len) else { return Ok(None) };
        let number = || body.get(..2).map(|x| u16::from_be_bytes([x[0], x[1]]));
        match kind & 0x7fff {
            0 => {
                return if ntp && siv && !a.cookies.is_empty() { Ok(Some(a)) } else { Err(err("the server offers no secure time that Flint knows")) };
            }
            1 => ntp = number() == Some(0),
            2 => return Err(err(format!("the server refused (error {})", number().unwrap_or(0)))),
            4 => siv = number() == Some(SIV),
            5 => a.cookies.push(body.to_vec()),
            6 => a.server = std::str::from_utf8(body).ok().map(str::to_string),
            7 => a.port = number(),
            _ if kind & 0x8000 != 0 => return Err(err("the server demands something unknown")),
            _ => {}
        }
        b = &b[4 + len..];
    }
    Ok(None)
}

pub struct Session {
    cookies: Vec<Vec<u8>>,
    to_server: [u8; 32],
    to_client: [u8; 32],
    server: String,
    port: u16,
    /// When the server's certificates are valid. The clock may be wrong, so what counts is
    /// whether they are at the time the server says it is.
    valid: (u64, u64),
}
/// Ask `name` for keys.
pub fn agree(name: &str) -> io::Result<Session> {
    let wait = Duration::from_secs(5);
    let mut last = err("no address");
    let mut tcp = None;
    for ip in crate::dns::resolve(name)?.into_iter().take(4) {
        match TcpStream::connect_timeout(&SocketAddr::new(ip, PORT), wait) {
            Ok(t) => {
                tcp = Some(t);
                break;
            }
            Err(e) => last = e,
        }
    }
    let tcp = tcp.ok_or(last)?;
    tcp.set_read_timeout(Some(wait))?;
    tcp.set_write_timeout(Some(wait))?;
    let mut tls = TlsStream::connect_checked(tcp, name, "ntske/1", roots())?;
    if tls.alpn() != b"ntske/1" {
        return Err(err("the server does not speak NTS"));
    }
    // Next protocol: NTPv4; algorithm: AES-SIV-CMAC-256; end
    tls.write_all(&[0x80, 1, 0, 2, 0, 0, 0x80, 4, 0, 2, 0, SIV as u8, 0x80, 0, 0, 0])?;
    let mut got = Vec::new();
    let mut b = [0; 2048];
    let a = loop {
        let n = tls.read(&mut b)?;
        if n == 0 || got.len() > 1 << 16 {
            return Err(err("the server's answer is not complete"));
        }
        got.extend_from_slice(&b[..n]);
        if let Some(a) = parse_agreement(&got)? {
            break a;
        }
    };
    let key = |way| tls.export("EXPORTER-network-time-security", &[0, 0, 0, SIV as u8, way], 32).try_into().unwrap();
    Ok(Session { cookies: a.cookies, to_server: key(0), to_client: key(1), server: a.server.unwrap_or_else(|| name.to_string()), port: a.port.unwrap_or(123), valid: tls.valid() })
}

// --- asking for the time ------------------------------------------------------------------------------------

const UNIQUE: u16 = 0x0104;
const COOKIE: u16 = 0x0204;
const AUTHENTICATOR: u16 = 0x0404;

fn field(kind: u16, body: &[u8]) -> Vec<u8> {
    let len = (body.len() + 4).next_multiple_of(4).max(16);
    let mut f = kind.to_be_bytes().to_vec();
    f.extend((len as u16).to_be_bytes());
    f.extend_from_slice(body);
    f.resize(len, 0);
    f
}
/// Add the field that authenticates everything before it.
fn seal(packet: &mut Vec<u8>, key: &[u8; 32], nonce: &[u8; 16], secret: &[u8]) {
    let c = siv_seal(key, &[packet, nonce], secret);
    let mut b = vec![0, 16];
    b.extend((c.len() as u16).to_be_bytes());
    b.extend_from_slice(nonce);
    b.extend(c);
    packet.extend(field(AUTHENTICATOR, &b));
}
/// Is this an authentic answer to the request with this unique number?
fn check(p: &[u8], unique: &[u8], key: &[u8; 32]) -> Result<(), &'static str> {
    let mut at = 48;
    let mut ours = false;
    while let Some(h) = p.get(at..at + 4) {
        let (kind, len) = (u16::from_be_bytes([h[0], h[1]]), usize::from(h[2]) << 8 | usize::from(h[3]));
        let body = p.get(at + 4..at + len).ok_or("a broken answer")?;
        match kind {
            UNIQUE => ours = body == unique,
            AUTHENTICATOR => {
                let n = |i: usize| body.get(i..i + 2).map(|b| usize::from(b[0]) << 8 | usize::from(b[1])).ok_or("a broken answer");
                let (nonce, sealed) = (n(0)?, n(2)?);
                let from = 4 + nonce.next_multiple_of(4);
                let (Some(nonce), Some(sealed)) = (body.get(4..4 + nonce), body.get(from..from + sealed)) else { return Err("a broken answer") };
                siv_open(key, &[&p[..at], nonce], sealed).ok_or("an answer that was changed on the way")?;
                return if ours { Ok(()) } else { Err("reply to some other request") };
            }
            _ => {}
        }
        at += len.max(4);
    }
    Err("an answer that is not authenticated")
}

/// How far the clock is off, in seconds, according to `name`.
pub fn ask(name: &str) -> io::Result<f64> {
    let mut s = agree(name)?;
    let mut last = err("no address");
    for ip in crate::dns::resolve(&s.server)?.into_iter().take(3) {
        // Every packet uses up a cookie, so that nobody can recognise us by it.
        for _ in 0..2 {
            let Some(cookie) = s.cookies.pop() else { return Err(last) };
            match s.once(SocketAddr::new(ip, s.port), &cookie) {
                Ok(off) => return Ok(off),
                Err(e) => last = e,
            }
        }
    }
    Err(last)
}
impl Session {
    fn once(&self, addr: SocketAddr, cookie: &[u8]) -> io::Result<f64> {
        let any: SocketAddr = if addr.is_ipv4() { "0.0.0.0:0".parse().unwrap() } else { "[::]:0".parse().unwrap() };
        let sock = UdpSocket::bind(any)?;
        sock.connect(addr)?;
        let mut rnd = [0; 56];
        random(&mut rnd)?;
        let (unique, nonce) = (&rnd[..32], rnd[32..48].try_into().unwrap());
        // The time in the request is a random number: the real one is nobody's business.
        let sent = u64::from_be_bytes(rnd[48..].try_into().unwrap());
        let mut p = request(sent).to_vec();
        p.extend(field(UNIQUE, unique));
        p.extend(field(COOKIE, cookie));
        seal(&mut p, &self.to_server, &nonce, &[]);
        let t1 = now();
        sock.send(&p)?;
        let mut buf = [0; 4096];
        loop {
            let left = Duration::from_secs(3).checked_sub(now().checked_sub(t1).unwrap_or_default()).filter(|l| !l.is_zero());
            sock.set_read_timeout(Some(left.ok_or(io::ErrorKind::TimedOut)?))?;
            let n = sock.recv(&mut buf)?;
            let t4 = now();
            // Only what is authentic counts; anything else could come from anybody.
            if check(&buf[..n], unique, &self.to_client).is_err() {
                continue;
            }
            let (recv, xmit) = parse_reply(&buf[..n], sent).map_err(err)?;
            let time = from_ntp(xmit);
            if time < self.valid.0 as f64 || time > self.valid.1 as f64 {
                return Err(err("the server's certificate is not valid at the time it gives"));
            }
            return Ok(offset(t1.as_secs_f64(), from_ntp(recv), time, t4.as_secs_f64()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::{hex, unhex};
    use flint_crypto::x509::verify_chain;

    /// RFC 5297, appendix A
    #[test]
    fn siv_vectors() {
        let key: [u8; 32] = unhex("fffefdfcfbfaf9f8f7f6f5f4f3f2f1f0f0f1f2f3f4f5f6f7f8f9fafbfcfdfeff").unwrap().try_into().unwrap();
        let ad = unhex("101112131415161718191a1b1c1d1e1f2021222324252627").unwrap();
        let text = unhex("112233445566778899aabbccddee").unwrap();
        let c = siv_seal(&key, &[&ad], &text);
        assert_eq!(hex(&c), "85632d07c6e8f37f950acd320a2ecc9340c02b9690c4dc04daef7f6afe5c");
        assert_eq!(siv_open(&key, &[&ad], &c), Some(text));
        assert_eq!(siv_open(&key, &[&ad[1..]], &c), None);

        let key: [u8; 32] = unhex("7f7e7d7c7b7a79787776757473727170404142434445464748494a4b4c4d4e4f").unwrap().try_into().unwrap();
        let ad1 = unhex("00112233445566778899aabbccddeeffdeaddadadeaddadaffeeddccbbaa99887766554433221100").unwrap();
        let ad2 = unhex("102030405060708090a0").unwrap();
        let nonce = unhex("09f911029d74e35bd84156c5635688c0").unwrap();
        let text = b"this is some plaintext to encrypt using SIV-AES";
        let c = siv_seal(&key, &[&ad1, &ad2, &nonce], text);
        assert_eq!(hex(&c), "7bdb6e3b432667eb06f4d14bff2fbd0fcb900f2fddbe404326601965c889bf17dba77ceb094fa663b7a3f748ba8af829ea64ad544a272e9c485b62a3fd5c0d");
    }

    #[test]
    fn answers_are_checked() {
        let (key, unique) = ([3; 32], [9; 32]);
        let mut p = request(77).to_vec();
        p.extend(field(UNIQUE, &unique));
        assert!(check(&p, &unique, &key).is_err(), "no authenticator");
        seal(&mut p, &key, &[5; 16], b"new cookies go here");
        assert_eq!(check(&p, &unique, &key), Ok(()));
        assert!(check(&p, &[8; 32], &key).is_err(), "somebody else's");
        assert!(check(&p, &unique, &[4; 32]).is_err());
        for i in 0..p.len() {
            let mut q = p.clone();
            q[i] ^= 1;
            // The padding at the very end is all that may change.
            assert!(check(&q, &unique, &key).is_err() || i >= p.len() - 1, "byte {i}");
            assert!(check(&p[..i], &unique, &key).is_err());
        }
    }

    #[test]
    fn agreements() {
        let ok = [&[0x80, 1, 0, 2, 0, 0, 0, 4, 0, 2, 0, 15, 0, 5, 0, 3, 7, 8, 9][..], &[0, 7, 0, 2, 0, 124, 0x80, 0, 0, 0]].concat();
        assert_eq!(parse_agreement(&ok).unwrap(), Some(Agreement { cookies: vec![vec![7, 8, 9]], server: None, port: Some(124) }));
        for n in 0..ok.len() {
            assert_eq!(parse_agreement(&ok[..n]).unwrap(), None, "{n} bytes");
        }
        assert!(parse_agreement(&[0x80, 2, 0, 2, 0, 1]).is_err());
        assert!(parse_agreement(&[0x80, 1, 0, 2, 0, 0, 0x80, 0, 0, 0]).is_err());
    }

    fn chain(pem: &str) -> Vec<Vec<u8>> {
        let digit = |c: u8| b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/".iter().position(|x| *x == c);
        let one = |s: &str| {
            let d: Vec<usize> = s.bytes().filter_map(digit).collect();
            d.chunks(4).flat_map(|c| { let v = c.iter().fold(0, |v, x| v << 6 | x) << (6 * (4 - c.len())); (0..c.len() - 1).map(move |i| (v >> (16 - 8 * i)) as u8) }).collect()
        };
        pem.split("-----BEGIN CERTIFICATE-----").skip(1).map(|s| one(s.split("-----END").next().unwrap())).collect()
    }
    /// The certificates of real time servers, with RSA and both curves
    #[test]
    fn real_certificates() {
        assert_eq!(roots().len(), 10);
        for (host, pem) in [
            ("time.cloudflare.com", include_str!("../tests/data/time.cloudflare.com.pem")),
            ("nts.netnod.se", include_str!("../tests/data/nts.netnod.se.pem")),
            ("ntppool1.time.nl", include_str!("../tests/data/ntppool1.time.nl.pem")),
        ] {
            let c = chain(pem);
            let (from, to) = verify_chain(&c, host, roots()).unwrap();
            assert!(from < 1_798_700_000 && to > 1_798_700_000, "{from} {to}");
            assert!(verify_chain(&c, "example.org", roots()).is_err(), "another host");
            assert!(verify_chain(&c, host, &[]).is_err(), "nobody trusted");
            assert!(verify_chain(&c[1..], host, roots()).is_err());
            assert!(verify_chain(&c[..1], host, roots()).is_err(), "a gap in the chain");
            // Every part of the certificate counts.
            for i in (0..c[0].len()).step_by(37) {
                let mut bad = c.clone();
                bad[0][i] ^= 4;
                assert!(verify_chain(&bad, host, roots()).is_err(), "byte {i} of {host}");
            }
        }
    }
}
