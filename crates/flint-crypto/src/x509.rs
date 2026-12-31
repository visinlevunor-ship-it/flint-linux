//! Certificates: reading them, and checking that a server's chain leads to a trusted root
//! (RFC 5280, the part that web servers use).

use crate::p256::{self, Point};
use crate::p384;
use crate::rsa::{Hash, PublicKey};

/// One element of DER: its tag, its content, and what follows it.
pub fn der(b: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let (tag, first) = (*b.first()?, usize::from(*b.get(1)?));
    let (len, head) = if first < 0x80 {
        (first, 2)
    } else {
        let n = first & 0x7f;
        if n == 0 || n > 3 {
            return None;
        }
        (b.get(2..2 + n)?.iter().fold(0, |v, x| v << 8 | usize::from(*x)), 2 + n)
    };
    Some((tag, b.get(head..head + len)?, b.get(head + len..)?))
}
/// All elements in `b`.
fn elements(mut b: &[u8]) -> Option<Vec<(u8, &[u8])>> {
    let mut v = Vec::new();
    while !b.is_empty() {
        let (tag, body, rest) = der(b)?;
        v.push((tag, body));
        b = rest;
    }
    Some(v)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Key {
    Rsa(PublicKey),
    /// Points: x and y
    P256([u8; 64]),
    P384([u8; 96]),
}
impl Key {
    /// From a SubjectPublicKeyInfo's content
    fn parse(info: &[u8]) -> Option<Key> {
        let (_, algorithm, bits) = der(info)?;
        let (_, oid, parameters) = der(algorithm)?;
        let key = der(bits)?.1.get(1..)?;
        match oid {
            // rsaEncryption
            [0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 1, 1, 1] => {
                let (_, k, _) = der(key)?;
                let (_, n, rest) = der(k)?;
                Some(Key::Rsa(PublicKey { n: n.to_vec(), e: der(rest)?.1.to_vec() }))
            }
            // ecPublicKey, on prime256v1 or secp384r1
            [0x2a, 0x86, 0x48, 0xce, 0x3d, 2, 1] if key.first() == Some(&4) => match der(parameters)?.1 {
                [0x2a, 0x86, 0x48, 0xce, 0x3d, 3, 1, 7] => Some(Key::P256(key[1..].try_into().ok()?)),
                [0x2b, 0x81, 0x04, 0, 0x22] => Some(Key::P384(key[1..].try_into().ok()?)),
                _ => None,
            },
            _ => None,
        }
    }
    fn ecdsa(&self, hash: Hash, message: &[u8], signature: &[u8]) -> bool {
        /// SEQUENCE { INTEGER r, INTEGER s }
        fn numbers<const N: usize>(signature: &[u8]) -> Option<([u8; N], [u8; N])> {
            let number = |b: &[u8]| -> Option<[u8; N]> {
                let b = &b[b.iter().position(|x| *x != 0).unwrap_or(b.len())..];
                let mut o = [0; N];
                o.get_mut(N.checked_sub(b.len())?..)?.copy_from_slice(b);
                Some(o)
            };
            match elements(der(signature)?.1)?[..] {
                [(2, r), (2, s)] => Some((number(r)?, number(s)?)),
                _ => None,
            }
        }
        let digest = hash.digest(message);
        match self {
            Key::P256(k) => match (Point::from_bytes(k), numbers(signature)) {
                (Some(p), Some((r, s))) => p256::ecdsa_verify(&p, &digest, &r, &s),
                _ => false,
            },
            Key::P384(k) => numbers(signature).is_some_and(|(r, s)| p384::ecdsa_verify(k, &digest, &r, &s)),
            Key::Rsa(_) => false,
        }
    }
    /// Check a signature made in a TLS handshake, with TLS's number for the way it was made.
    pub fn verify_tls(&self, scheme: u16, message: &[u8], signature: &[u8]) -> bool {
        match (self, scheme) {
            (Key::Rsa(k), 0x0401) => k.verify_pkcs1(Hash::Sha256, message, signature),
            (Key::Rsa(k), 0x0501) => k.verify_pkcs1(Hash::Sha384, message, signature),
            (Key::Rsa(k), 0x0601) => k.verify_pkcs1(Hash::Sha512, message, signature),
            (Key::Rsa(k), 0x0804) => k.verify_pss(Hash::Sha256, message, signature),
            (Key::Rsa(k), 0x0805) => k.verify_pss(Hash::Sha384, message, signature),
            (Key::Rsa(k), 0x0806) => k.verify_pss(Hash::Sha512, message, signature),
            (Key::P256(_) | Key::P384(_), 0x0403) => self.ecdsa(Hash::Sha256, message, signature),
            (Key::P256(_) | Key::P384(_), 0x0503) => self.ecdsa(Hash::Sha384, message, signature),
            _ => false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Certificate {
    signed: Vec<u8>,
    algorithm: Vec<u8>,
    signature: Vec<u8>,
    issuer: Vec<u8>,
    subject: Vec<u8>,
    /// Seconds since 1970
    pub not_before: u64,
    pub not_after: u64,
    pub key: Key,
    pub common_name: String,
    /// The DNS names it is for
    pub names: Vec<String>,
    ca: bool,
    /// How many more authorities may follow below this one
    path_len: Option<usize>,
    may_sign: bool,
    may_serve: bool,
    /// Marked as "refuse this if you do not understand it", and not understood
    strange: bool,
}

/// UTCTime (YYMMDDHHMMSSZ) or GeneralizedTime (YYYY...)
fn time((tag, t): (u8, &[u8])) -> Option<u64> {
    let digits = t.strip_suffix(b"Z")?;
    let full = match (tag, digits.len()) {
        (0x17, 12) => [if digits[0] >= b'5' { &b"19"[..] } else { b"20" }, digits].concat(),
        (0x18, 14) => digits.to_vec(),
        _ => return None,
    };
    if !full.iter().all(u8::is_ascii_digit) {
        return None;
    }
    let n = |r: std::ops::Range<usize>| full[r].iter().fold(0u64, |v, d| 10 * v + u64::from(d - b'0'));
    let (y, m, d) = (n(0..4), n(4..6), n(6..8));
    if y < 1970 || !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    // Days since 1970, counting years from March
    let (y2, m2) = if m <= 2 { (y - 1, m + 9) } else { (y, m - 3) };
    let days = 365 * y2 + y2 / 4 - y2 / 100 + y2 / 400 + (153 * m2 + 2) / 5 + d - 1 - 719_468;
    Some(days * 86400 + n(8..10) * 3600 + n(10..12) * 60 + n(12..14))
}

impl Certificate {
    pub fn parse(cert: &[u8]) -> Option<Certificate> {
        /// An element that has to be of one kind
        fn is(tag: u8, b: &[u8]) -> Option<(u8, &[u8], &[u8])> {
            der(b).filter(|e| e.0 == tag)
        }
        let (_, whole, _) = is(0x30, cert)?;
        let (_, inner, rest) = is(0x30, whole)?;
        let signed = whole[..whole.len() - rest.len()].to_vec();
        let (_, algorithm, rest) = is(0x30, rest)?;
        let signature = is(3, rest)?.1.strip_prefix(&[0])?.to_vec();
        let mut t = elements(inner)?.into_iter().peekable();
        t.next_if(|e| e.0 == 0xa0); // version
        t.next()?; // serial number
        if t.next()?.1 != algorithm {
            return None;
        }
        let issuer = t.next()?.1.to_vec();
        let validity = elements(t.next()?.1)?;
        let subject = t.next()?.1.to_vec();
        let key = Key::parse(t.next()?.1)?;
        let mut common_name = String::new();
        for (_, set) in elements(&subject)? {
            if let Some((_, pair, _)) = der(set) {
                if let Some((6, [0x55, 4, 3], v)) = der(pair) {
                    common_name = String::from_utf8_lossy(der(v)?.1).into_owned();
                }
            }
        }
        let mut c = Certificate {
            signed,
            algorithm: algorithm.to_vec(),
            signature,
            issuer,
            subject,
            not_before: time(*validity.first()?)?,
            not_after: time(*validity.get(1)?)?,
            key,
            common_name,
            names: Vec::new(),
            ca: false,
            path_len: None,
            may_sign: true,
            may_serve: true,
            strange: false,
        };
        let extensions = t.find(|e| e.0 == 0xa3).map(|e| e.1);
        for (_, e) in extensions.map_or(Some(Vec::new()), |e| elements(der(e)?.1))? {
            let parts = elements(e)?;
            let (oid, critical, value) = match parts[..] {
                [(6, oid), (4, v)] => (oid, false, v),
                [(6, oid), (1, c), (4, v)] => (oid, c != [0], v),
                _ => return None,
            };
            let (_, value, _) = der(value)?;
            match oid {
                [0x55, 0x1d, 19] => {
                    let v = elements(value)?;
                    c.ca = matches!(v.first(), Some((1, b)) if *b != [0]);
                    c.path_len = v.iter().find(|e| e.0 == 2).map(|e| e.1.iter().fold(0usize, |n, b| n << 8 | usize::from(*b)));
                }
                // keyCertSign
                [0x55, 0x1d, 15] => c.may_sign = value.get(1).is_some_and(|b| b & 4 != 0),
                // serverAuth, or any
                [0x55, 0x1d, 37] => c.may_serve = elements(value)?.iter().any(|e| matches!(e.1, [0x2b, 6, 1, 5, 5, 7, 3, 1] | [0x55, 0x1d, 37, 0])),
                [0x55, 0x1d, 17] => c.names = elements(value)?.iter().filter(|e| e.0 == 0x82).map(|e| String::from_utf8_lossy(e.1).to_ascii_lowercase()).collect(),
                _ => c.strange |= critical,
            }
        }
        Some(c)
    }
    /// Was this certificate signed with `key`?
    fn signed_by(&self, key: &Key) -> bool {
        let Some((_, oid, _)) = der(&self.algorithm) else { return false };
        match (oid, key) {
            ([0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 1, 1, n @ 11..=13], Key::Rsa(k)) => {
                let hash = [Hash::Sha256, Hash::Sha384, Hash::Sha512][usize::from(*n) - 11];
                k.verify_pkcs1(hash, &self.signed, &self.signature)
            }
            ([0x2a, 0x86, 0x48, 0xce, 0x3d, 4, 3, n @ 2..=4], Key::P256(_) | Key::P384(_)) => {
                let hash = [Hash::Sha256, Hash::Sha384, Hash::Sha512][usize::from(*n) - 2];
                key.ecdsa(hash, &self.signed, &self.signature)
            }
            _ => false,
        }
    }
    /// Is it for this host? "*.example.org" is for one more label.
    pub fn is_for(&self, host: &str) -> bool {
        let host = host.trim_end_matches('.').to_ascii_lowercase();
        self.names.iter().any(|n| match n.strip_prefix("*.") {
            Some(rest) => rest.contains('.') && host.split_once('.').is_some_and(|(first, h)| !first.is_empty() && h == rest),
            None => *n == host,
        })
    }
}

/// Check that `chain` (the server's own certificate first) is for `host` and leads to one of
/// `roots`. Returns from when to when all of it is valid: the caller has to compare that with
/// the time, which it may not know yet.
pub fn verify_chain(chain: &[Vec<u8>], host: &str, roots: &[Certificate]) -> Result<(u64, u64), String> {
    let certs: Vec<Certificate> = chain.iter().take(10).filter_map(|c| Certificate::parse(c)).collect();
    let first = chain.first().and_then(|c| Certificate::parse(c)).ok_or("the server's certificate cannot be read")?;
    if !first.is_for(host) {
        return Err(format!("the server's certificate is for \"{}\", not {host}", first.names.join(", ")));
    }
    if !first.may_serve || first.strange {
        return Err("the server's certificate is not meant for servers".into());
    }
    let (mut from, mut to) = (first.not_before, first.not_after);
    let mut at = &first;
    for below in 0..8 {
        // How many authorities are already below the next one, not counting the server
        let fits = |c: &Certificate| c.subject == at.issuer && c.path_len.is_none_or(|n| below <= n);
        if let Some(root) = roots.iter().find(|r| fits(r) && at.signed_by(&r.key)) {
            return Ok((from.max(root.not_before), to.min(root.not_after)));
        }
        let next = certs.iter().find(|c| fits(c) && c.ca && c.may_sign && !c.strange && at.signed_by(&c.key));
        at = next.ok_or_else(|| format!("nobody trusted vouches for the server's certificate (it says \"{}\" does)", if at.issuer == at.subject { "itself" } else { &at.common_name }))?;
        from = from.max(at.not_before);
        to = to.min(at.not_after);
    }
    Err("the server's certificate chain is too long".into())
}
