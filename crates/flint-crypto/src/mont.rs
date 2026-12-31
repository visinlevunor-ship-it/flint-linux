//! Big numbers modulo an odd number, for checking signatures. Nothing here handles secrets, so
//! nothing here takes care to run in constant time.

/// Little-endian 64-bit limbs.
pub fn limbs(b: &[u8]) -> Vec<u64> {
    b.rchunks(8).map(|c| c.iter().fold(0, |v, x| v << 8 | u64::from(*x))).collect()
}
pub fn at_least(a: &[u64], b: &[u64]) -> bool {
    a.iter().rev().cmp(b.iter().rev()).is_ge()
}
pub fn subtract(a: &mut [u64], b: &[u64]) {
    let mut borrow = false;
    for (x, y) in a.iter_mut().zip(b) {
        let (v, b1) = x.overflowing_sub(*y);
        let (v, b2) = v.overflowing_sub(u64::from(borrow));
        *x = v;
        borrow = b1 || b2;
    }
}
/// a × b / 2^(64 × len) mod n (Montgomery)
pub fn multiply(a: &[u64], b: &[u64], n: &[u64], inv: u64) -> Vec<u64> {
    let len = n.len();
    let mut t = vec![0u64; len + 2];
    for x in a {
        let mut c = 0u128;
        for j in 0..len {
            c += u128::from(t[j]) + u128::from(*x) * u128::from(b[j]);
            t[j] = c as u64;
            c >>= 64;
        }
        c += u128::from(t[len]);
        t[len] = c as u64;
        t[len + 1] = (c >> 64) as u64;
        let m = t[0].wrapping_mul(inv);
        let mut c = (u128::from(t[0]) + u128::from(m) * u128::from(n[0])) >> 64;
        for j in 1..len {
            c += u128::from(t[j]) + u128::from(m) * u128::from(n[j]);
            t[j - 1] = c as u64;
            c >>= 64;
        }
        c += u128::from(t[len]);
        t[len - 1] = c as u64;
        t[len] = t[len + 1] + (c >> 64) as u64;
    }
    if t[len] != 0 || at_least(&t[..len], n) {
        subtract(&mut t[..len], n);
    }
    t.truncate(len);
    t
}

/// A number to count modulo.
pub struct Modulus {
    pub n: Vec<u64>,
    inv: u64,
    r2: Vec<u64>,
}
impl Modulus {
    /// None if it is even.
    pub fn new(n: Vec<u64>) -> Option<Modulus> {
        if n.first()? & 1 == 0 {
            return None;
        }
        let mut inv = 1u64;
        for _ in 0..6 {
            inv = inv.wrapping_mul(2u64.wrapping_sub(n[0].wrapping_mul(inv)));
        }
        let mut m = Modulus { r2: vec![0; n.len()], n, inv: inv.wrapping_neg() };
        // R² by doubling 1
        let mut r = vec![0u64; m.n.len()];
        r[0] = 1;
        for _ in 0..128 * m.n.len() {
            r = m.add(&r, &r);
        }
        m.r2 = r;
        Some(m)
    }
    pub fn add(&self, a: &[u64], b: &[u64]) -> Vec<u64> {
        let mut carry = 0u128;
        let mut r: Vec<u64> = a
            .iter()
            .zip(b)
            .map(|(x, y)| {
                carry += u128::from(*x) + u128::from(*y);
                let v = carry as u64;
                carry >>= 64;
                v
            })
            .collect();
        if carry != 0 || at_least(&r, &self.n) {
            subtract(&mut r, &self.n);
        }
        r
    }
    pub fn sub(&self, a: &[u64], b: &[u64]) -> Vec<u64> {
        let mut minus = self.n.clone();
        subtract(&mut minus, b);
        // n - 0 is n, which add() brings back down.
        self.add(a, &minus)
    }
    pub fn mul(&self, a: &[u64], b: &[u64]) -> Vec<u64> {
        multiply(a, b, &self.n, self.inv)
    }
    /// To and from the form that mul() works on.
    pub fn enter(&self, a: &[u64]) -> Vec<u64> {
        self.mul(a, &self.r2)
    }
    pub fn leave(&self, a: &[u64]) -> Vec<u64> {
        let mut one = vec![0; self.n.len()];
        one[0] = 1;
        self.mul(a, &one)
    }
    /// a^e, with a and the result entered
    pub fn pow(&self, a: &[u64], e: &[u64]) -> Vec<u64> {
        let mut one = vec![0; self.n.len()];
        one[0] = 1;
        let mut y = self.enter(&one);
        for i in (0..64 * e.len()).rev() {
            y = self.mul(&y, &y);
            if e[i / 64] >> (i % 64) & 1 == 1 {
                y = self.mul(&y, a);
            }
        }
        y
    }
    /// 1/a for a prime modulus, entered
    pub fn invert(&self, a: &[u64]) -> Vec<u64> {
        let mut e = self.n.clone();
        let mut two = vec![0; e.len()];
        two[0] = 2;
        subtract(&mut e, &two);
        self.pow(a, &e)
    }
}
