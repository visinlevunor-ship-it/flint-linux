//! A TLS 1.2 client that talks through its caller instead of a socket, for EAP (enterprise
//! Wi-Fi), where TLS runs inside Wi-Fi login messages. ECDHE with AES-128-GCM only; the server
//! proves that it owns its certificate, and the caller decides whether that is the right one.

use flint_crypto::curve25519::{x25519, x25519_public};
use flint_crypto::gcm::Gcm;
use flint_crypto::p256::{self, Point};
use flint_crypto::x509::{Certificate, Key};
use flint_crypto::{ct_eq, hmac_sha256, random, sha256};

type Res<T> = Result<T, String>;

/// P_SHA256 (RFC 5246, section 5)
pub fn prf(secret: &[u8], label: &str, seed: &[u8], len: usize) -> Vec<u8> {
    let seed = [label.as_bytes(), seed].concat();
    let mut a = hmac_sha256(secret, &seed);
    let mut out = Vec::new();
    while out.len() < len {
        out.extend_from_slice(&hmac_sha256(secret, &[&a[..], &seed].concat()));
        a = hmac_sha256(secret, &a);
    }
    out.truncate(len);
    out
}

// --- records -------------------------------------------------------------------------------------------

struct Direction {
    gcm: Gcm,
    salt: [u8; 4],
    seq: u64,
}
impl Direction {
    fn new(key: &[u8], salt: &[u8]) -> Direction {
        Direction { gcm: Gcm::new(key.try_into().unwrap()), salt: salt.try_into().unwrap(), seq: 0 }
    }
    /// The nonce for this record number, and what is authenticated along with the data.
    fn next(&mut self, explicit: [u8; 8], kind: u8, len: usize) -> ([u8; 12], Vec<u8>) {
        let mut nonce = [0; 12];
        nonce[..4].copy_from_slice(&self.salt);
        nonce[4..].copy_from_slice(&explicit);
        let mut aad = self.seq.to_be_bytes().to_vec();
        aad.extend([kind, 3, 3, (len >> 8) as u8, len as u8]);
        self.seq += 1;
        (nonce, aad)
    }
}
const CHANGE_CIPHER: u8 = 20;
const ALERT: u8 = 21;
const HANDSHAKE: u8 = 22;
const DATA: u8 = 23;

#[derive(Debug, PartialEq, Clone, Copy)]
enum State {
    Hello,
    Certificate,
    KeyExchange,
    Done,
    ChangeCipher,
    Finished,
    Ready,
}

pub struct Client {
    state: State,
    random: [u8; 32],
    server_random: [u8; 32],
    secret: [u8; 32],
    transcript: Vec<u8>,
    /// Received bytes not yet a whole record, and handshake bytes not yet a whole message.
    input: Vec<u8>,
    messages: Vec<u8>,
    write: Option<Direction>,
    read: Option<Direction>,
    /// Is the server's direction encrypted yet?
    sealed: bool,
    extended: bool,
    ecdsa: bool,
    asked_certificate: bool,
    pub master: Vec<u8>,
    /// The server's own certificate, once it is known.
    pub certificate: Vec<u8>,
    key: Option<Key>,
    shared: Vec<u8>,
    public: Vec<u8>,
}

fn u16_at(b: &[u8], i: usize) -> Option<usize> {
    Some(usize::from(*b.get(i)?) << 8 | usize::from(*b.get(i + 1)?))
}
fn with_len(b: &[u8]) -> Vec<u8> {
    [&(b.len() as u16).to_be_bytes()[..], b].concat()
}

impl Client {
    /// A new connection, and the first bytes to send.
    pub fn new() -> Res<(Client, Vec<u8>)> {
        let (mut r, mut secret) = ([0; 32], [0; 32]);
        random(&mut r).and_then(|()| random(&mut secret)).map_err(|e| e.to_string())?;
        let mut hello = vec![3, 3];
        hello.extend_from_slice(&r);
        hello.push(0); // no session to resume
        hello.extend(with_len(&[0xc0, 0x2f, 0xc0, 0x2b, 0x00, 0xff]));
        hello.extend([1, 0]);
        let mut ext = Vec::new();
        let mut add = |id: u16, body: &[u8]| {
            ext.extend(id.to_be_bytes());
            ext.extend(with_len(body));
        };
        add(10, &with_len(&[0, 29, 0, 23])); // x25519, P-256
        add(11, &[1, 0]); // points uncompressed
        // ECDSA, RSA-PSS and RSA with SHA-256, SHA-384 and SHA-512
        add(13, &with_len(&[4, 3, 8, 4, 4, 1, 5, 3, 8, 5, 5, 1, 8, 6, 6, 1]));
        add(23, &[]); // extended master secret
        hello.extend(with_len(&ext));
        let mut c = Client {
            state: State::Hello,
            random: r,
            server_random: [0; 32],
            secret,
            transcript: Vec::new(),
            input: Vec::new(),
            messages: Vec::new(),
            write: None,
            read: None,
            sealed: false,
            extended: false,
            ecdsa: false,
            asked_certificate: false,
            master: Vec::new(),
            certificate: Vec::new(),
            key: None,
            shared: Vec::new(),
            public: Vec::new(),
        };
        let m = c.message(1, &hello);
        let first = c.record(HANDSHAKE, &m);
        Ok((c, first))
    }
    pub fn ready(&self) -> bool {
        self.state == State::Ready
    }
    /// Keys for something else, bound to this connection.
    pub fn export(&self, label: &str, len: usize) -> Vec<u8> {
        prf(&self.master, label, &[self.random, self.server_random].concat(), len)
    }
    fn message(&mut self, kind: u8, body: &[u8]) -> Vec<u8> {
        let mut m = vec![kind];
        m.extend_from_slice(&(body.len() as u32).to_be_bytes()[1..]);
        m.extend_from_slice(body);
        self.transcript.extend_from_slice(&m);
        m
    }
    fn record(&mut self, kind: u8, data: &[u8]) -> Vec<u8> {
        let mut body = data.to_vec();
        if let Some(w) = &mut self.write {
            let explicit = w.seq.to_be_bytes();
            let (nonce, aad) = w.next(explicit, kind, data.len());
            let tag = w.gcm.seal(&nonce, &aad, &mut body);
            body = [&explicit[..], &body, &tag].concat();
        }
        [&[kind, 3, if self.state == State::Hello { 1 } else { 3 }][..], &with_len(&body)].concat()
    }
    /// Encrypt data for the server.
    pub fn seal(&mut self, data: &[u8]) -> Vec<u8> {
        data.chunks(16384).flat_map(|c| self.record(DATA, c)).collect()
    }
    /// Take bytes from the server: what to send back, and what it said.
    pub fn receive(&mut self, bytes: &[u8]) -> Res<(Vec<u8>, Vec<u8>)> {
        self.input.extend_from_slice(bytes);
        let (mut reply, mut data) = (Vec::new(), Vec::new());
        while self.input.len() >= 5 {
            let (kind, len) = (self.input[0], u16_at(&self.input, 3).unwrap_or(0));
            if len > 16384 + 2048 {
                return Err("the server sent something that is not TLS".into());
            }
            if self.input.len() < 5 + len {
                break;
            }
            let mut body = self.input[5..5 + len].to_vec();
            self.input.drain(..5 + len);
            if self.sealed {
                let r = self.read.as_mut().ok_or("unexpected encrypted data")?;
                if body.len() < 24 {
                    return Err("a record from the server is too short".into());
                }
                let explicit = body[..8].try_into().unwrap();
                let tag = body.split_off(body.len() - 16);
                body.drain(..8);
                let (nonce, aad) = r.next(explicit, kind, body.len());
                if !r.gcm.open(&nonce, &aad, &mut body, &tag) {
                    return Err("a record from the server was changed on the way".into());
                }
            }
            match kind {
                CHANGE_CIPHER if self.state == State::ChangeCipher && self.messages.is_empty() => {
                    self.sealed = true;
                    self.state = State::Finished;
                }
                ALERT if body.get(1) == Some(&0) => {}
                ALERT => return Err(format!("the server ended the login (TLS alert {})", body.get(1).unwrap_or(&0))),
                HANDSHAKE => {
                    self.messages.extend_from_slice(&body);
                    while self.messages.len() >= 4 {
                        let len = usize::from(self.messages[1]) << 16 | u16_at(&self.messages, 2).unwrap_or(0);
                        if len > 1 << 17 {
                            return Err("a message from the server is too long".into());
                        }
                        if self.messages.len() < 4 + len {
                            break;
                        }
                        let m: Vec<u8> = self.messages.drain(..4 + len).collect();
                        reply.extend(self.handle(&m)?);
                    }
                }
                DATA if self.state == State::Ready => data.extend(body),
                _ => return Err("the server sent something unexpected".into()),
            }
        }
        Ok((reply, data))
    }
    fn handle(&mut self, m: &[u8]) -> Res<Vec<u8>> {
        let bad = || "the server's TLS messages make no sense".to_string();
        let (kind, b) = (m[0], &m[4..]);
        if kind == 0 {
            return Ok(Vec::new()); // a request to start over: ignored
        }
        if kind != 20 {
            self.transcript.extend_from_slice(m);
        }
        match (self.state, kind) {
            (State::Hello, 2) => {
                if b.get(..2) != Some(&[3, 3]) {
                    return Err("the server does not speak TLS 1.2".into());
                }
                self.server_random = b.get(2..34).ok_or_else(bad)?.try_into().unwrap();
                let at = 35 + usize::from(*b.get(34).ok_or_else(bad)?);
                self.ecdsa = match u16_at(b, at) {
                    Some(0xc02f) => false,
                    Some(0xc02b) => true,
                    _ => return Err("the server wants a cipher that was not offered".into()),
                };
                let mut e = b.get(at + 5..).unwrap_or(&[]);
                while let (Some(id), Some(len)) = (u16_at(e, 0), u16_at(e, 2)) {
                    self.extended |= id == 23;
                    e = e.get(4 + len..).ok_or_else(bad)?;
                }
                self.state = State::Certificate;
            }
            (State::Certificate, 11) => {
                let len = u16_at(b, 4).ok_or_else(bad)? + (usize::from(b[3]) << 16);
                let c = b.get(6..6 + len).ok_or_else(bad)?;
                let key = Certificate::parse(c).ok_or("the server's certificate has a kind of key Flint does not know")?.key;
                if matches!(key, Key::Rsa(_)) == self.ecdsa {
                    return Err(bad());
                }
                self.key = Some(key);
                self.certificate = c.to_vec();
                self.state = State::KeyExchange;
            }
            (State::KeyExchange, 22) => {} // a status of the certificate
            (State::KeyExchange, 12) => {
                if b.first() != Some(&3) {
                    return Err(bad());
                }
                let n = usize::from(*b.get(3).ok_or_else(bad)?);
                let theirs = b.get(4..4 + n).ok_or_else(bad)?;
                let (params, rest) = b.split_at(4 + n);
                let scheme = u16_at(rest, 0).ok_or_else(bad)? as u16;
                let len = u16_at(rest, 2).ok_or_else(bad)?;
                let signature = rest.get(4..4 + len).ok_or_else(bad)?;
                let signed = [&self.random[..], &self.server_random, params].concat();
                if !self.key.as_ref().is_some_and(|k| k.verify_tls(scheme, &signed, signature)) {
                    return Err("the server does not own the certificate it showed".into());
                }
                (self.shared, self.public) = match u16_at(b, 1) {
                    Some(29) => {
                        let s = x25519(&self.secret, theirs.try_into().map_err(|_| bad())?);
                        if s == [0; 32] {
                            return Err(bad());
                        }
                        (s.to_vec(), x25519_public(&self.secret).to_vec())
                    }
                    Some(23) if theirs.first() == Some(&4) => {
                        let p = Point::from_bytes(&theirs[1..]).ok_or_else(bad)?;
                        let k = p256::mod_less_one(p256::from_be(&self.secret));
                        let xy = p.mul(k).to_bytes().ok_or_else(bad)?;
                        let mine = Point::generator().mul(k).to_bytes().ok_or_else(bad)?;
                        (xy[..32].to_vec(), [&[4][..], &mine].concat())
                    }
                    _ => return Err("the server wants a kind of key that was not offered".into()),
                };
                self.state = State::Done;
            }
            (State::Done, 13) => self.asked_certificate = true,
            (State::Done, 14) => {
                let mut out = Vec::new();
                if self.asked_certificate {
                    let m = self.message(11, &[0, 0, 0]); // none
                    out.extend(self.record(HANDSHAKE, &m));
                }
                let public = [&[self.public.len() as u8][..], &self.public].concat();
                let m = self.message(16, &public);
                out.extend(self.record(HANDSHAKE, &m));
                self.master = if self.extended { prf(&self.shared, "extended master secret", &sha256::digest(&self.transcript), 48) } else { prf(&self.shared, "master secret", &[self.random, self.server_random].concat(), 48) };
                let k = prf(&self.master, "key expansion", &[self.server_random, self.random].concat(), 40);
                self.read = Some(Direction::new(&k[16..32], &k[36..40]));
                out.extend([CHANGE_CIPHER, 3, 3, 0, 1, 1]);
                self.write = Some(Direction::new(&k[..16], &k[32..36]));
                let done = prf(&self.master, "client finished", &sha256::digest(&self.transcript), 12);
                let m = self.message(20, &done);
                out.extend(self.record(HANDSHAKE, &m));
                self.state = State::ChangeCipher;
                return Ok(out);
            }
            (State::ChangeCipher, 4) => {} // a ticket to come back with
            (State::Finished, 20) => {
                let want = prf(&self.master, "server finished", &sha256::digest(&self.transcript), 12);
                if !ct_eq(&want, b) {
                    return Err("the TLS handshake was changed on the way".into());
                }
                self.state = State::Ready;
            }
            _ => return Err(bad()),
        }
        Ok(Vec::new())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prf_vector() {
        // The usual P_SHA256 test vector (from the IETF TLS list)
        let h = |s: &str| crate::crypto::unhex(s).unwrap();
        let out = prf(&h("9bbe436ba940f017b17652849a71db35"), "test label", &h("a0ba9f936cda311827a6f796ffd5198c"), 100);
        assert_eq!(out[..32], h("e3f229ba727be17b8d122620557cd453c2aab21d07c3d495329b52d4e61edb5a")[..]);
    }
}
