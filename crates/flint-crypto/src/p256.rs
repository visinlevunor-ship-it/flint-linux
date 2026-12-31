//! The NIST P-256 curve: what WPA3's password handshake (SAE) and TLS servers with P-256 keys
//! need. Field and scalar arithmetic is Montgomery multiplication on four 64-bit words, without
//! branches or table lookups that depend on secret values.

/// An odd 256-bit modulus, with what Montgomery multiplication needs.
pub struct Modulus {
    m: [u64; 4],
    /// -m^-1 mod 2^64
    inv: u64,
    /// 2^512 mod m
    r2: [u64; 4],
}

/// The field: 2^256 - 2^224 + 2^192 + 2^96 - 1
pub static P: Modulus = Modulus::new([0xffff_ffff_ffff_ffff, 0x0000_0000_ffff_ffff, 0, 0xffff_ffff_0000_0001]);
/// The number of points on the curve.
pub static N: Modulus = Modulus::new([0xf3b9_cac2_fc63_2551, 0xbce6_faad_a717_9e84, 0xffff_ffff_ffff_ffff, 0xffff_ffff_0000_0000]);

const B: [u64; 4] = [0x3bce_3c3e_27d2_604b, 0x651d_06b0_cc53_b0f6, 0xb3eb_bd55_7698_86bc, 0x5ac6_35d8_aa3a_93e7];
const GX: [u64; 4] = [0xf4a1_3945_d898_c296, 0x7703_7d81_2deb_33a0, 0xf8bc_e6e5_63a4_40f2, 0x6b17_d1f2_e12c_4247];
const GY: [u64; 4] = [0xcbb6_4068_37bf_51f5, 0x2bce_3357_6b31_5ece, 0x8ee7_eb4a_7c0f_9e16, 0x4fe3_42e2_fe1a_7f9b];

/// a + b, and the carry.
const fn add(a: [u64; 4], b: [u64; 4]) -> ([u64; 4], u64) {
    let mut r = [0; 4];
    let mut c = 0u128;
    let mut i = 0;
    while i < 4 {
        c += a[i] as u128 + b[i] as u128;
        r[i] = c as u64;
        c >>= 64;
        i += 1;
    }
    (r, c as u64)
}

/// a - b, and the borrow (0 or 1).
const fn sub(a: [u64; 4], b: [u64; 4]) -> ([u64; 4], u64) {
    let mut r = [0; 4];
    let mut borrow = 0u64;
    let mut i = 0;
    while i < 4 {
        let t = (a[i] as u128).wrapping_sub(b[i] as u128).wrapping_sub(borrow as u128);
        r[i] = t as u64;
        borrow = (t >> 64) as u64 & 1;
        i += 1;
    }
    (r, borrow)
}

/// `yes` if `flag` is 1, `no` if it is 0.
const fn pick(flag: u64, yes: [u64; 4], no: [u64; 4]) -> [u64; 4] {
    let mask = 0u64.wrapping_sub(flag);
    let mut r = [0; 4];
    let mut i = 0;
    while i < 4 {
        r[i] = (yes[i] & mask) | (no[i] & !mask);
        i += 1;
    }
    r
}

impl Modulus {
    const fn new(m: [u64; 4]) -> Modulus {
        // Newton's iteration doubles the correct low bits of the inverse each time.
        let mut inv = 1u64;
        let mut i = 0;
        while i < 6 {
            inv = inv.wrapping_mul(2u64.wrapping_sub(m[0].wrapping_mul(inv)));
            i += 1;
        }
        let mut r = Modulus { m, inv: inv.wrapping_neg(), r2: [0; 4] };
        // Double 1 (mod m) 512 times.
        let mut x = [1, 0, 0, 0];
        let mut i = 0;
        while i < 512 {
            x = r.add(x, x);
            i += 1;
        }
        r.r2 = x;
        r
    }

    pub fn value(&self) -> [u64; 4] {
        self.m
    }

    /// Subtract m once if `carry`:a is not below it.
    const fn reduce(&self, a: [u64; 4], carry: u64) -> [u64; 4] {
        let (d, borrow) = sub(a, self.m);
        pick(borrow & (carry ^ 1), a, d)
    }

    pub const fn add(&self, a: [u64; 4], b: [u64; 4]) -> [u64; 4] {
        let (s, c) = add(a, b);
        self.reduce(s, c)
    }

    pub const fn sub(&self, a: [u64; 4], b: [u64; 4]) -> [u64; 4] {
        let (d, borrow) = sub(a, b);
        add(d, pick(borrow, self.m, [0; 4])).0
    }

    pub const fn neg(&self, a: [u64; 4]) -> [u64; 4] {
        self.sub([0; 4], a)
    }

    /// a * b / 2^256 mod m
    pub fn mul(&self, a: [u64; 4], b: [u64; 4]) -> [u64; 4] {
        let mut t = [0u64; 6];
        for x in a {
            let mut c = 0u128;
            for j in 0..4 {
                c += u128::from(t[j]) + u128::from(x) * u128::from(b[j]);
                t[j] = c as u64;
                c >>= 64;
            }
            c += u128::from(t[4]);
            t[4] = c as u64;
            t[5] = (c >> 64) as u64;
            let q = t[0].wrapping_mul(self.inv);
            let mut c = (u128::from(t[0]) + u128::from(q) * u128::from(self.m[0])) >> 64;
            for j in 1..4 {
                c += u128::from(t[j]) + u128::from(q) * u128::from(self.m[j]);
                t[j - 1] = c as u64;
                c >>= 64;
            }
            c += u128::from(t[4]);
            t[3] = c as u64;
            t[4] = t[5] + (c >> 64) as u64;
        }
        self.reduce([t[0], t[1], t[2], t[3]], t[4])
    }

    /// Into Montgomery form.
    pub fn enter(&self, a: [u64; 4]) -> [u64; 4] {
        self.mul(a, self.r2)
    }

    /// Out of Montgomery form.
    pub fn leave(&self, a: [u64; 4]) -> [u64; 4] {
        self.mul(a, [1, 0, 0, 0])
    }

    /// a^e (a and the result in Montgomery form). The time depends on e, which is public.
    pub fn pow(&self, a: [u64; 4], e: [u64; 4]) -> [u64; 4] {
        let mut r = self.enter([1, 0, 0, 0]);
        for i in (0..256).rev() {
            r = self.mul(r, r);
            if e[i / 64] >> (i % 64) & 1 == 1 {
                r = self.mul(r, a);
            }
        }
        r
    }

    /// 1/a for a prime modulus; 0 for 0.
    pub fn invert(&self, a: [u64; 4]) -> [u64; 4] {
        self.pow(a, sub(self.m, [2, 0, 0, 0]).0)
    }

    /// A big-endian number of any length, mod m (not in Montgomery form).
    pub fn from_bytes(&self, b: &[u8]) -> [u64; 4] {
        let mut r = [0; 4];
        for byte in b {
            for _ in 0..8 {
                r = self.add(r, r);
            }
            r = self.add(r, [u64::from(*byte), 0, 0, 0]);
        }
        r
    }
}

pub fn from_be(b: &[u8; 32]) -> [u64; 4] {
    core::array::from_fn(|i| u64::from_be_bytes(b[24 - 8 * i..32 - 8 * i].try_into().expect("8 bytes")))
}

pub fn to_be(a: [u64; 4]) -> [u8; 32] {
    let mut b = [0; 32];
    for i in 0..4 {
        b[24 - 8 * i..32 - 8 * i].copy_from_slice(&a[i].to_be_bytes());
    }
    b
}

/// Is a < m? (The usual check on a number that came from outside.)
pub fn below(a: [u64; 4], m: &Modulus) -> bool {
    sub(a, m.m).1 == 1
}

/// (a mod (order - 1)) + 1, for any 256-bit a.
pub fn mod_less_one(a: [u64; 4]) -> [u64; 4] {
    let (d, borrow) = sub(a, sub(N.m, [1, 0, 0, 0]).0);
    add(pick(borrow, a, d), [1, 0, 0, 0]).0
}

fn zero(a: [u64; 4]) -> u64 {
    let x = a[0] | a[1] | a[2] | a[3];
    1 ^ ((x | x.wrapping_neg()) >> 63)
}

/// A point in homogeneous projective coordinates (x/z, y/z), each in Montgomery form. The point
/// at infinity is (0, 1, 0).
#[derive(Clone, Copy, Debug)]
pub struct Point {
    x: [u64; 4],
    y: [u64; 4],
    z: [u64; 4],
}

impl Point {
    pub fn infinity() -> Point {
        Point { x: [0; 4], y: P.enter([1, 0, 0, 0]), z: [0; 4] }
    }

    pub fn generator() -> Point {
        Point { x: P.enter(GX), y: P.enter(GY), z: P.enter([1, 0, 0, 0]) }
    }

    /// From plain coordinates; None if they are not a point of the curve.
    pub fn new(x: [u64; 4], y: [u64; 4]) -> Option<Point> {
        if !below(x, &P) || !below(y, &P) {
            return None;
        }
        let (x, y) = (P.enter(x), P.enter(y));
        (P.mul(y, y) == curve(x)).then(|| Point { x, y, z: P.enter([1, 0, 0, 0]) })
    }

    /// From 64 bytes: x, y.
    pub fn from_bytes(b: &[u8]) -> Option<Point> {
        let b: &[u8; 64] = b.try_into().ok()?;
        Point::new(from_be(b[..32].try_into().ok()?), from_be(b[32..].try_into().ok()?))
    }

    pub fn is_infinity(&self) -> bool {
        zero(self.z) == 1
    }

    /// Plain coordinates. None for the point at infinity.
    pub fn coordinates(&self) -> Option<([u64; 4], [u64; 4])> {
        if self.is_infinity() {
            return None;
        }
        let i = P.invert(self.z);
        Some((P.leave(P.mul(self.x, i)), P.leave(P.mul(self.y, i))))
    }

    pub fn to_bytes(&self) -> Option<[u8; 64]> {
        let (x, y) = self.coordinates()?;
        let mut b = [0; 64];
        b[..32].copy_from_slice(&to_be(x));
        b[32..].copy_from_slice(&to_be(y));
        Some(b)
    }

    pub fn negate(&self) -> Point {
        Point { y: P.neg(self.y), ..*self }
    }

    /// Complete addition for a = -3 (Renes, Costello, Batina 2015, algorithm 4): right for every
    /// pair of points, equal ones and infinity included, so there is nothing to branch on.
    pub fn add(&self, o: &Point) -> Point {
        let b = P.enter(B);
        let (x1, y1, z1, x2, y2, z2) = (self.x, self.y, self.z, o.x, o.y, o.z);
        let mut t0 = P.mul(x1, x2);
        let mut t1 = P.mul(y1, y2);
        let mut t2 = P.mul(z1, z2);
        let mut t3 = P.mul(P.add(x1, y1), P.add(x2, y2));
        let mut t4 = P.add(t0, t1);
        t3 = P.sub(t3, t4);
        t4 = P.mul(P.add(y1, z1), P.add(y2, z2));
        let mut x3 = P.add(t1, t2);
        t4 = P.sub(t4, x3);
        x3 = P.mul(P.add(x1, z1), P.add(x2, z2));
        let mut y3 = P.add(t0, t2);
        y3 = P.sub(x3, y3);
        let mut z3 = P.mul(b, t2);
        x3 = P.sub(y3, z3);
        z3 = P.add(x3, x3);
        x3 = P.add(x3, z3);
        z3 = P.sub(t1, x3);
        x3 = P.add(t1, x3);
        y3 = P.mul(b, y3);
        t1 = P.add(t2, t2);
        t2 = P.add(t1, t2);
        y3 = P.sub(P.sub(y3, t2), t0);
        t1 = P.add(y3, y3);
        y3 = P.add(t1, y3);
        t1 = P.add(t0, t0);
        t0 = P.sub(P.add(t1, t0), t2);
        t1 = P.mul(t4, y3);
        t2 = P.mul(t0, y3);
        y3 = P.add(P.mul(x3, z3), t2);
        x3 = P.sub(P.mul(t3, x3), t1);
        z3 = P.add(P.mul(t4, z3), P.mul(t3, t0));
        Point { x: x3, y: y3, z: z3 }
    }

    /// k times this point. Every bit costs one doubling and one addition.
    pub fn mul(&self, k: [u64; 4]) -> Point {
        let mut r = Point::infinity();
        for i in (0..256).rev() {
            r = r.add(&r);
            let s = r.add(self);
            let bit = k[i / 64] >> (i % 64) & 1;
            r = Point { x: pick(bit, s.x, r.x), y: pick(bit, s.y, r.y), z: pick(bit, s.z, r.z) };
        }
        r
    }

    /// Map a field element (not in Montgomery form) to a point: the "simplified SWU" method of
    /// IEEE 802.11 12.4.4.2.3 and RFC 9380, with z = -10.
    pub fn from_field(u: [u64; 4]) -> Point {
        let one = P.enter([1, 0, 0, 0]);
        let a = P.neg(P.enter([3, 0, 0, 0]));
        let b = P.enter(B);
        let z = P.neg(P.enter([10, 0, 0, 0]));
        let u = P.enter(u);
        let zu2 = P.mul(z, P.mul(u, u));
        let m = P.add(P.mul(zu2, zu2), zu2);
        let t = P.invert(m);
        // x1 = -b/a * (1 + t), or b/(z*a) when m is 0
        let usual = P.mul(P.neg(P.mul(b, P.invert(a))), P.add(one, t));
        let x1 = pick(zero(m), P.mul(b, P.invert(P.mul(z, a))), usual);
        let x2 = P.mul(zu2, x1);
        let (g1, g2) = (curve(x1), curve(x2));
        let (r1, r2) = (sqrt(g1), sqrt(g2));
        let first = zero(P.sub(P.mul(r1, r1), g1));
        let (x, y) = (pick(first, x1, x2), pick(first, r1, r2));
        let differ = (P.leave(u)[0] ^ P.leave(y)[0]) & 1;
        Point { x, y: pick(differ, P.neg(y), y), z: one }
    }
}

/// x^3 - 3x + b
fn curve(x: [u64; 4]) -> [u64; 4] {
    let three = P.add(P.add(x, x), x);
    P.add(P.sub(P.mul(P.mul(x, x), x), three), P.enter(B))
}

/// A square root, if there is one (otherwise some other number): a^((p+1)/4).
fn sqrt(a: [u64; 4]) -> [u64; 4] {
    P.pow(a, [0, 0x0000_0000_4000_0000, 0x4000_0000_0000_0000, 0x3fff_ffff_c000_0000])
}

/// The point with this x coordinate (plain) and a y whose lowest bit is `odd`; the flag says
/// whether there is such a point. Takes the same time either way.
pub fn from_x(x: [u64; 4], odd: u64) -> (Point, bool) {
    let xm = P.enter(x);
    let g = curve(xm);
    let y = sqrt(g);
    let ok = P.mul(y, y) == g && below(x, &P);
    let flip = (P.leave(y)[0] ^ odd) & 1;
    (Point { x: xm, y: pick(flip, P.neg(y), y), z: P.enter([1, 0, 0, 0]) }, ok)
}

/// Verify an ECDSA signature (r, s) on a message digest.
pub fn ecdsa_verify(key: &Point, digest: &[u8], r: &[u8; 32], s: &[u8; 32]) -> bool {
    let (r, s) = (from_be(r), from_be(s));
    if zero(r) == 1 || zero(s) == 1 || !below(r, &N) || !below(s, &N) || key.is_infinity() {
        return false;
    }
    let e = N.from_bytes(&digest[..digest.len().min(32)]);
    let w = N.invert(N.enter(s)); // Montgomery form, so multiplying by it leaves plain numbers
    let sum = Point::generator().mul(N.mul(e, w)).add(&key.mul(N.mul(r, w)));
    sum.coordinates().is_some_and(|(x, _)| N.from_bytes(&to_be(x)) == r)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::unhex;

    fn h(s: &str) -> [u8; 32] {
        unhex(s).unwrap().try_into().unwrap()
    }

    #[test]
    fn arithmetic() {
        for m in [&P, &N] {
            let a = m.enter([7, 1, 2, 3]);
            assert_eq!(m.leave(a), [7, 1, 2, 3]);
            assert_eq!(m.leave(m.mul(a, m.invert(a))), [1, 0, 0, 0]);
            assert_eq!(m.add(m.sub([0; 4], [5, 0, 0, 0]), [5, 0, 0, 0]), [0; 4]);
            assert_eq!(m.from_bytes(&to_be(m.m)), [0; 4]);
        }
    }

    #[test]
    fn points() {
        let g = Point::generator();
        assert!(Point::new(GX, GY).is_some());
        assert!(Point::new(GY, GX).is_none());
        // 2G (from SEC 2 / NIST's test points)
        let two = "7cf27b188d034f7e8a52380304b51ac3c08969e277f21b35a60b48fc4766997807775510db8ed040293d9ac69f7430dbba7dade63ce982299e04b79d227873d1";
        assert_eq!(g.add(&g).to_bytes().unwrap().to_vec(), unhex(two).unwrap());
        assert_eq!(g.mul([2, 0, 0, 0]).to_bytes(), g.add(&g).to_bytes());
        assert!(g.mul(N.m).is_infinity());
        assert!(g.add(&g.negate()).is_infinity());
        assert_eq!(g.add(&Point::infinity()).to_bytes(), g.to_bytes());
        let (p, ok) = from_x(GX, GY[0] & 1);
        assert!(ok && p.to_bytes() == g.to_bytes());
    }

    #[test]
    fn diffie_hellman() {
        // RFC 5903, 8.1
        let i = from_be(&h("c88f01f510d9ac3f70a292daa2316de544e9aab8afe84049c62a9c57862d1433"));
        let r = from_be(&h("c6ef9c5d78ae012a011164acb397ce2088685d8f06bf9be0b283ab46476bee53"));
        let shared = Point::generator().mul(i).mul(r).to_bytes().unwrap();
        assert_eq!(shared[..32], h("d6840f6b42f6edafd13116e0e12565202fef8e9ece7dce03812464d04b9442de"));
    }

    #[test]
    fn signatures() {
        // RFC 6979, A.2.5: message "sample", SHA-256
        let key = Point::from_bytes(&unhex("60fed4ba255a9d31c961eb74c6356d68c049b8923b61fa6ce669622e60f29fb67903fe1008b8bc99a41ae9e95628bc64f2f1b20c2d7e9f5177a3c294d4462299").unwrap()).unwrap();
        let digest = h("af2bdbe1aa9b6ec1e2ade1d694f41fc71a831d0268e9891562113d8a62add1bf");
        let r = h("efd48b2aacb6a8fd1140dd9cd45e81d69d2c877b56aaf991c34d0ea84eaf3716");
        let mut s = h("f7cb1c942d657c41d436c7a1b6e29f65f3e900dbb9aff4064dc4ab2f843acda8");
        assert!(ecdsa_verify(&key, &digest, &r, &s));
        s[31] ^= 1;
        assert!(!ecdsa_verify(&key, &digest, &r, &s));
        assert!(!ecdsa_verify(&key, &digest, &[0; 32], &[0; 32]));
    }
}
