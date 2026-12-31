//! ECDSA signatures on the curve P-384: only checking them, which many certificates need.

use crate::mont::{at_least, limbs, Modulus};

const P: &str = "fffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffeffffffff0000000000000000ffffffff";
const N: &str = "ffffffffffffffffffffffffffffffffffffffffffffffffc7634d81f4372ddf581a0db248b0a77aecec196accc52973";
const B: &str = "b3312fa7e23ee7e4988e056be3f82d19181d9c6efe8141120314088f5013875ac656398d8a2ed19d2a85c8edd3ec2aef";
const G: [&str; 2] = [
    "aa87ca22be8b05378eb1c71ef320ad746e1d3b628ba79b9859f741e082542a385502f25dbf55296c3a545e3872760ab7",
    "3617de4a96262c6f5d9e98bf9292dc29f8f41dbd289a147ce9da3113b5f0b8c00a60b1ce1d7e819d7a431d7c90ea0e5f",
];

fn number(hex: &str) -> Vec<u64> {
    limbs(&crate::unhex(hex).unwrap())
}
fn zero(a: &[u64]) -> bool {
    a.iter().all(|x| *x == 0)
}
/// x = X/Z², y = Y/Z³; Z = 0 is the point at infinity.
type Point = [Vec<u64>; 3];

fn double(p: &Modulus, [x, y, z]: &Point) -> Point {
    let yy = p.mul(y, y);
    let zz = p.mul(z, z);
    let xyy = p.mul(x, &yy);
    let s = p.add(&p.add(&xyy, &xyy), &p.add(&xyy, &xyy));
    // 3(x - z²)(x + z²), as a = -3
    let m = p.mul(&p.sub(x, &zz), &p.add(x, &zz));
    let m = p.add(&p.add(&m, &m), &m);
    let x3 = p.sub(&p.mul(&m, &m), &p.add(&s, &s));
    let y4 = p.mul(&yy, &yy);
    let y4 = p.add(&y4, &y4);
    let y4 = p.add(&y4, &y4);
    let y4 = p.add(&y4, &y4);
    let y3 = p.sub(&p.mul(&m, &p.sub(&s, &x3)), &y4);
    let yz = p.mul(y, z);
    [x3, y3, p.add(&yz, &yz)]
}
fn add(p: &Modulus, a: &Point, b: &Point) -> Point {
    if zero(&a[2]) {
        return b.clone();
    }
    if zero(&b[2]) {
        return a.clone();
    }
    let (za, zb) = (p.mul(&a[2], &a[2]), p.mul(&b[2], &b[2]));
    let (u1, u2) = (p.mul(&a[0], &zb), p.mul(&b[0], &za));
    let (s1, s2) = (p.mul(&a[1], &p.mul(&zb, &b[2])), p.mul(&b[1], &p.mul(&za, &a[2])));
    let (h, r) = (p.sub(&u2, &u1), p.sub(&s2, &s1));
    if zero(&h) {
        return if zero(&r) { double(p, a) } else { [h.clone(), h.clone(), h] };
    }
    let hh = p.mul(&h, &h);
    let hhh = p.mul(&h, &hh);
    let v = p.mul(&u1, &hh);
    let x3 = p.sub(&p.sub(&p.mul(&r, &r), &hhh), &p.add(&v, &v));
    let y3 = p.sub(&p.mul(&r, &p.sub(&v, &x3)), &p.mul(&s1, &hhh));
    [x3, y3, p.mul(&h, &p.mul(&a[2], &b[2]))]
}

/// Is (r, s) a signature of `digest` by `key` (x and y)?
pub fn ecdsa_verify(key: &[u8; 96], digest: &[u8], r: &[u8; 48], s: &[u8; 48]) -> bool {
    let (p, n) = (Modulus::new(number(P)).unwrap(), Modulus::new(number(N)).unwrap());
    let (r, s) = (limbs(r), limbs(s));
    let (x, y) = (limbs(&key[..48]), limbs(&key[48..]));
    if zero(&r) || zero(&s) || at_least(&r, &n.n) || at_least(&s, &n.n) || at_least(&x, &p.n) || at_least(&y, &p.n) {
        return false;
    }
    let mut one = vec![0; 6];
    one[0] = 1;
    let one = p.enter(&one);
    let (x, y) = (p.enter(&x), p.enter(&y));
    // On the curve: y² = x³ - 3x + b
    let xxx = p.mul(&p.mul(&x, &x), &x);
    let three = p.add(&p.add(&x, &x), &x);
    if p.mul(&y, &y) != p.add(&p.sub(&xxx, &three), &p.enter(&number(B))) {
        return false;
    }
    let mut e = [0; 48];
    let len = digest.len().min(48);
    e[48 - len..].copy_from_slice(&digest[..len]);
    let mut e = limbs(&e);
    if at_least(&e, &n.n) {
        crate::mont::subtract(&mut e, &n.n);
    }
    // One factor entered, the other not: the product comes out as a plain number.
    let w = n.invert(&n.enter(&s));
    let (u1, u2) = (n.mul(&e, &w), n.mul(&r, &w));
    let g = [p.enter(&number(G[0])), p.enter(&number(G[1])), one.clone()];
    let q = [x, y, one];
    let both = add(&p, &g, &q);
    let mut t: Point = [vec![0; 6], vec![0; 6], vec![0; 6]];
    for i in (0..384).rev() {
        t = double(&p, &t);
        let bit = |k: &[u64]| k[i / 64] >> (i % 64) & 1 == 1;
        match (bit(&u1), bit(&u2)) {
            (true, true) => t = add(&p, &t, &both),
            (true, false) => t = add(&p, &t, &g),
            (false, true) => t = add(&p, &t, &q),
            _ => {}
        }
    }
    if zero(&t[2]) {
        return false;
    }
    let z = p.invert(&t[2]);
    let mut x = p.leave(&p.mul(&t[0], &p.mul(&z, &z)));
    if at_least(&x, &n.n) {
        crate::mont::subtract(&mut x, &n.n);
    }
    x == r
}
