//! SAE, WPA3's password handshake (IEEE 802.11-2020, 12.4), for group 19 (NIST P-256), the one
//! every WPA3 network supports. Both sides prove that they know the password without giving
//! anyone who listens something to try passwords on. It ends with the key (PMK) that the 4-way
//! handshake then uses.

use flint_crypto::hkdf;
use flint_crypto::p256::{self, below, from_be, to_be, Point, N, P};
use flint_crypto::{ct_eq, hmac_sha256};

/// Status codes in SAE commit messages.
pub const STATUS_TOKEN_NEEDED: u16 = 76;
pub const STATUS_H2E: u16 = 126;

const GROUP: [u8; 2] = [19, 0];
/// The anti-clogging token container element: id 255, extension 93.
const TOKEN_ELEMENT: [u8; 2] = [255, 93];

/// KDF-SHA256 (802.11 12.7.1.7.2).
pub fn kdf(key: &[u8], label: &str, context: &[u8], len: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(len + 32);
    let mut i = 1u16;
    while out.len() < len {
        let mut m = i.to_le_bytes().to_vec();
        m.extend_from_slice(label.as_bytes());
        m.extend_from_slice(context);
        m.extend_from_slice(&((len * 8) as u16).to_le_bytes());
        out.extend_from_slice(&hmac_sha256(key, &m));
        i += 1;
    }
    out.truncate(len);
    out
}

/// Both addresses, the higher one first.
fn addresses(a: &[u8; 6], b: &[u8; 6]) -> Vec<u8> {
    let (hi, lo) = if a > b { (a, b) } else { (b, a) };
    [&hi[..], &lo[..]].concat()
}

/// The password element by "hunting and pecking", for access points without hash-to-element.
/// Always 40 rounds, so the time does not tell which one found it.
pub fn element_by_hunting(password: &[u8], a: &[u8; 6], b: &[u8; 6]) -> Option<Point> {
    let key = addresses(a, b);
    let prime = to_be(P.value());
    let mut found: Option<Point> = None;
    for counter in 1..=40u8 {
        let seed = hmac_sha256(&key, &[password, &[counter]].concat());
        let x: [u8; 32] = kdf(&seed, "SAE Hunting and Pecking", &prime, 32).try_into().ok()?;
        let (point, ok) = p256::from_x(from_be(&x), u64::from(seed[31] & 1));
        if ok && found.is_none() {
            found = Some(point);
        }
    }
    found
}

/// The password element by "hash to element".
pub fn element_by_hash(ssid: &[u8], password: &[u8], identifier: &[u8], a: &[u8; 6], b: &[u8; 6]) -> Point {
    let seed = hkdf::extract(ssid, &[password, identifier].concat());
    let part = |label: &str| Point::from_field(P.from_bytes(&hkdf::expand(&seed, label.as_bytes(), 48)));
    let secret = part("SAE Hash to Element u1 P1").add(&part("SAE Hash to Element u2 P2"));
    // (hash mod (order - 1)) + 1
    let hash = hmac_sha256(&[0; 32], &addresses(a, b));
    secret.mul(N.from_bytes(&to_be(p256::mod_less_one(from_be(&hash)))))
}

pub struct Keys {
    kck: [u8; 32],
    pub pmk: [u8; 32],
    pub pmkid: [u8; 16],
}

pub struct Sae {
    element: Point,
    rand: [u64; 4],
    pub h2e: bool,
    /// scalar, then the point: 96 bytes
    own: Vec<u8>,
    peer: Vec<u8>,
}

impl Sae {
    /// `rand` and `mask` are secret random numbers, 32 bytes each.
    pub fn new(element: Point, h2e: bool, rand: &[u8], mask: &[u8]) -> Option<Sae> {
        let (rand, mask) = (N.from_bytes(rand), N.from_bytes(mask));
        let scalar = N.add(rand, mask);
        let small = |x: [u64; 4]| x[0] < 2 && x[1..] == [0; 3];
        if small(rand) || small(mask) || small(scalar) {
            return None;
        }
        let mut own = to_be(scalar).to_vec();
        own.extend_from_slice(&element.mul(mask).negate().to_bytes()?);
        Some(Sae { element, rand, h2e, own, peer: Vec::new() })
    }

    /// The commit message's fields, with the token the access point asked for, if it did.
    pub fn commit(&self, token: &[u8]) -> Vec<u8> {
        let mut m = GROUP.to_vec();
        if !self.h2e {
            m.extend_from_slice(token);
        }
        m.extend_from_slice(&self.own);
        if self.h2e && !token.is_empty() {
            m.extend_from_slice(&[TOKEN_ELEMENT[0], token.len() as u8 + 1, TOKEN_ELEMENT[1]]);
            m.extend_from_slice(token);
        }
        m
    }

    /// The token from an answer with STATUS_TOKEN_NEEDED.
    pub fn token(&self, body: &[u8]) -> Option<Vec<u8>> {
        let t = body.strip_prefix(&GROUP)?;
        if !self.h2e {
            return Some(t.to_vec());
        }
        (t.len() > 3 && t[0] == TOKEN_ELEMENT[0] && t[2] == TOKEN_ELEMENT[1]).then(|| t.get(3..2 + usize::from(t[1])).map(<[u8]>::to_vec))?
    }

    /// Take the access point's commit message and work out the keys. None if it is invalid.
    pub fn process(&mut self, body: &[u8]) -> Option<Keys> {
        let peer = body.strip_prefix(&GROUP)?.get(..96)?;
        let scalar = from_be(peer[..32].try_into().ok()?);
        let point = Point::from_bytes(&peer[32..])?;
        // Our own message sent back to us proves nothing.
        if !below(scalar, &N) || scalar[0] < 2 && scalar[1..] == [0; 3] || peer == self.own {
            return None;
        }
        let k = self.element.mul(scalar).add(&point).mul(self.rand).coordinates()?.0;
        let seed = hmac_sha256(&[0; 32], &to_be(k));
        let context = to_be(N.add(from_be(self.own[..32].try_into().ok()?), scalar));
        let keys = kdf(&seed, "SAE KCK and PMK", &context, 64);
        self.peer = peer.to_vec();
        Some(Keys { kck: keys[..32].try_into().ok()?, pmk: keys[32..].try_into().ok()?, pmkid: context[..16].try_into().ok()? })
    }

    fn check(kck: &[u8; 32], count: [u8; 2], from: &[u8], to: &[u8]) -> [u8; 32] {
        hmac_sha256(kck, &[&count, from, to].concat())
    }

    /// Our confirm message's fields.
    pub fn confirm(&self, keys: &Keys) -> Vec<u8> {
        let count = [1, 0];
        [&count[..], &Self::check(&keys.kck, count, &self.own, &self.peer)].concat()
    }

    /// Does the access point's confirm message show that it knows the password?
    pub fn confirmed(&self, keys: &Keys, body: &[u8]) -> bool {
        body.len() >= 34 && ct_eq(&body[2..34], &Self::check(&keys.kck, [body[0], body[1]], &self.peer, &self.own))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::unhex;

    fn b(s: &str) -> Vec<u8> {
        unhex(&s.split_whitespace().collect::<String>()).unwrap()
    }

    /// IEEE 802.11-2020, annex J.10
    #[test]
    fn standard_hunting_and_pecking() {
        let (a1, a2) = ([0x4d, 0x3f, 0x2f, 0xff, 0xe3, 0x87], [0xa5, 0xd8, 0xaa, 0x95, 0x8e, 0x3c]);
        let e = element_by_hunting(b"mekmitasdigoat", &a1, &a2).unwrap();
        let rand = b("992465fd3daa3c60aa6565b7f62a2a7f2e12dd12f198faf4fbed89d7ff1ace94");
        let mask = b("9507a90f777a044d6a0830b91ea3d5dd70bece44e1acffb86983b5e1bf9fb322");
        let mut s = Sae::new(e, false, &rand, &mask).unwrap();
        assert_eq!(s.commit(&[]), b("13002e2c0f0db52440ad146d96711 4ce005ce1eab0aa2c2e5c2871b774f6c2575c65d5ad9e00829707aa36ba8b859738fc961d08243505f4
            7c035376d7ac4bc8d7b95083bf43827d0fc31ed778dd3671fd21a46d1091d64b6f9a1e1272621325dbe1"));
        let peer = b("1300591b96f3397fb945100848e7b550543b6720d88337ee93fc49fd6df7e08b5223e71b9bb048d3873f20556953a96c91536fd8ee6ca9b4a68a148b056a909b
            e03e83ae208f60f8ef55378580 74db0668703239986 2999b511e0a1552a5fea317c2");
        let k = s.process(&peer).unwrap();
        assert_eq!(k.kck.to_vec(), b("1e733f6d9bd532562873043388 31b09a39406d121017073a5c30db36f36cb81a"));
        assert_eq!(k.pmk.to_vec(), b("4e4dfab1a2dd8ac1a91790f953faaa452ae5c6873ab75b63605ba663f8a7fe59"));
        assert_eq!(k.pmkid.to_vec(), b("8747a600eea3f9f22475df58ca1e5498"));
    }

    #[test]
    fn standard_hash_to_element() {
        let e = element_by_hash(b"byteme", b"mekmitasdigoat", b"psk4internet", &[0x00, 0x09, 0x5b, 0x66, 0xec, 0x1e], &[0x00, 0x0b, 0x6b, 0xd9, 0x02, 0x46]);
        assert_eq!(e.to_bytes().unwrap().to_vec(), b("c93049b9e64000f848201649e999f2b5c22dea69b5632c9df4d633b8aa1f6c1e 73634e94b53d82e7383a8d258199d9dc1a5ee8269d060382ccbf33e614ff59a0"));
    }

    #[test]
    fn both_sides_agree() {
        let (ap, sta) = ([2, 0, 0, 0, 0, 1], [2, 0, 0, 0, 0, 2]);
        for h2e in [false, true] {
            let element = |pw: &[u8]| if h2e { element_by_hash(b"home", pw, b"", &ap, &sta) } else { element_by_hunting(pw, &ap, &sta).unwrap() };
            let mut a = Sae::new(element(b"right"), h2e, &[3; 32], &[4; 32]).unwrap();
            for (password, same) in [(&b"right"[..], true), (b"wrong", false)] {
                let mut s = Sae::new(element(password), h2e, &[5; 32], &[6; 32]).unwrap();
                let (ks, ka) = (s.process(&a.commit(&[])).unwrap(), a.process(&s.commit(&[])).unwrap());
                assert_eq!(ks.pmk == ka.pmk, same);
                assert_eq!(s.confirmed(&ks, &a.confirm(&ka)), same);
                assert_eq!(a.confirmed(&ka, &s.confirm(&ks)), same);
                assert!(s.process(&s.commit(&[])).is_none(), "reflected");
            }
            // The access point is busy and wants a token back.
            let busy = if h2e { b("1300ff045d010203") } else { b("1300010203") };
            let t = a.token(&busy).unwrap();
            assert_eq!(t, [1, 2, 3]);
            assert_eq!(a.commit(&t).len(), 98 + if h2e { 6 } else { 3 });
        }
        assert!(Sae::new(Point::generator(), true, &[0; 32], &[1; 32]).is_none());
    }
}
