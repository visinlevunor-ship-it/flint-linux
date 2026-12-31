//! Checking RSA signatures (PKCS #1 v1.5 and PSS, with SHA-2).

use crate::mont::{at_least, limbs, Modulus};
use crate::sha256;
use crate::sha512::{sha384, sha512};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hash {
    Sha256,
    Sha384,
    Sha512,
}
impl Hash {
    pub fn digest(self, data: &[u8]) -> Vec<u8> {
        match self {
            Hash::Sha256 => sha256::digest(data).to_vec(),
            Hash::Sha384 => sha384(&[data]).to_vec(),
            Hash::Sha512 => sha512(&[data]).to_vec(),
        }
    }
}

/// A public key: the modulus and exponent, big-endian.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PublicKey {
    pub n: Vec<u8>,
    pub e: Vec<u8>,
}
impl PublicKey {
    /// signature^e mod n, as long as n. None if the key or the signature makes no sense.
    fn open(&self, signature: &[u8]) -> Option<Vec<u8>> {
        let nb: &[u8] = &self.n[self.n.iter().position(|b| *b != 0)?..];
        let eb: &[u8] = &self.e[self.e.iter().position(|b| *b != 0)?..];
        // 1024 to 8192 bits, odd; an exponent of at most 64 bits
        if !(128..=1024).contains(&nb.len()) || nb[nb.len() - 1] & 1 == 0 || eb.len() > 8 || signature.len() != nb.len() {
            return None;
        }
        let n = limbs(nb);
        let s = limbs(signature);
        if at_least(&s, &n) {
            return None;
        }
        let m = Modulus::new(n)?;
        let e = eb.iter().fold(0u64, |v, b| v << 8 | u64::from(*b));
        let y = m.leave(&m.pow(&m.enter(&s), &[e]));
        let bytes: Vec<u8> = y.iter().rev().flat_map(|l| l.to_be_bytes()).collect();
        Some(bytes[bytes.len() - nb.len()..].to_vec())
    }
    /// RSASSA-PKCS1-v1_5
    pub fn verify_pkcs1(&self, hash: Hash, message: &[u8], signature: &[u8]) -> bool {
        let Some(m) = self.open(signature) else { return false };
        let digest = hash.digest(message);
        let (id, len) = (hash as u8 + 1, digest.len() as u8);
        // DigestInfo { { sha256 / sha384 / sha512, NULL }, digest }
        let info = [&[0x30, 0x11 + len, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, id, 0x05, 0x00, 0x04, len][..], &digest].concat();
        let mut want = vec![0, 1];
        want.resize(m.len() - info.len() - 1, 0xff);
        want.push(0);
        want.extend(info);
        m == want
    }
    /// RSASSA-PSS with a salt as long as the hash
    pub fn verify_pss(&self, hash: Hash, message: &[u8], signature: &[u8]) -> bool {
        let Some(m) = self.open(signature) else { return false };
        let digest = hash.digest(message);
        let len = digest.len();
        let top = self.n.iter().find(|b| **b != 0).map_or(0, |b| 8 - b.leading_zeros() as usize);
        // One bit less than the modulus; if that ends a byte, the first byte is empty.
        let (bits, em) = if top == 1 { (8, &m[1..]) } else { (top - 1, &m[..]) };
        if top == 1 && m[0] != 0 || em.len() < 2 * len + 2 || em[em.len() - 1] != 0xbc {
            return false;
        }
        let split = em.len() - len - 1;
        let (masked, h) = (&em[..split], &em[split..split + len]);
        if bits < 8 && masked[0] >> bits != 0 {
            return false;
        }
        let mask = (0u32..).flat_map(|i| hash.digest(&[h, &i.to_be_bytes()].concat()));
        let mut db: Vec<u8> = masked.iter().zip(mask).map(|(a, b)| a ^ b).collect();
        if bits < 8 {
            db[0] &= (1 << bits) - 1;
        }
        let salt = split - len;
        if db[..salt - 1].iter().any(|b| *b != 0) || db[salt - 1] != 1 {
            return false;
        }
        hash.digest(&[&[0; 8][..], &digest, &db[salt..]].concat()) == h
    }
}
