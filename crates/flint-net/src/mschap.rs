//! MS-CHAPv2 (RFC 2759): proving a password, and checking that the other side knows it too. Its
//! ciphers (MD4, DES) are long broken, which is why it only ever runs inside TLS here.

use crate::crypto::sha1;

fn md4(message: &[u8]) -> [u8; 16] {
    let mut m = message.to_vec();
    m.push(0x80);
    while m.len() % 64 != 56 {
        m.push(0);
    }
    m.extend_from_slice(&(8 * message.len() as u64).to_le_bytes());
    let mut s = [0x6745_2301u32, 0xefcd_ab89, 0x98ba_dcfe, 0x1032_5476];
    for block in m.chunks(64) {
        let x: Vec<u32> = block.chunks(4).map(|c| u32::from_le_bytes(c.try_into().unwrap())).collect();
        let old = s;
        for i in 0..48 {
            let [a, b, c, d] = s;
            let (f, k, r) = match i / 16 {
                0 => (b & c | !b & d, i, [3, 7, 11, 19][i % 4]),
                1 => ((b & c | b & d | c & d).wrapping_add(0x5a82_7999), i % 4 * 4 + i % 16 / 4, [3, 5, 9, 13][i % 4]),
                _ => ((b ^ c ^ d).wrapping_add(0x6ed9_eba1), [0, 8, 4, 12, 2, 10, 6, 14, 1, 9, 5, 13, 3, 11, 7, 15][i % 16], [3, 9, 11, 15][i % 4]),
            };
            s = [d, a.wrapping_add(f).wrapping_add(x[k]).rotate_left(r), b, c];
        }
        for (v, o) in s.iter_mut().zip(old) {
            *v = v.wrapping_add(o);
        }
    }
    let mut out = [0; 16];
    for (o, v) in out.chunks_mut(4).zip(s) {
        o.copy_from_slice(&v.to_le_bytes());
    }
    out
}

/// Pick bits, numbered from 1 at the top of `width` bits.
fn permute(v: u64, width: u32, table: &[u8]) -> u64 {
    table.iter().fold(0, |o, t| o << 1 | v >> (width - u32::from(*t)) & 1)
}
/// DES of one block, with the 56-bit key as 7 bytes.
fn des(key7: &[u8], block: &[u8; 8]) -> [u8; 8] {
    const PC1: [u8; 56] = [57, 49, 41, 33, 25, 17, 9, 1, 58, 50, 42, 34, 26, 18, 10, 2, 59, 51, 43, 35, 27, 19, 11, 3, 60, 52, 44, 36, 63, 55, 47, 39, 31, 23, 15, 7, 62, 54, 46, 38, 30, 22, 14, 6, 61, 53, 45, 37, 29, 21, 13, 5, 28, 20, 12, 4];
    const PC2: [u8; 48] = [14, 17, 11, 24, 1, 5, 3, 28, 15, 6, 21, 10, 23, 19, 12, 4, 26, 8, 16, 7, 27, 20, 13, 2, 41, 52, 31, 37, 47, 55, 30, 40, 51, 45, 33, 48, 44, 49, 39, 56, 34, 53, 46, 42, 50, 36, 29, 32];
    const E: [u8; 48] = [32, 1, 2, 3, 4, 5, 4, 5, 6, 7, 8, 9, 8, 9, 10, 11, 12, 13, 12, 13, 14, 15, 16, 17, 16, 17, 18, 19, 20, 21, 20, 21, 22, 23, 24, 25, 24, 25, 26, 27, 28, 29, 28, 29, 30, 31, 32, 1];
    const P: [u8; 32] = [16, 7, 20, 21, 29, 12, 28, 17, 1, 15, 23, 26, 5, 18, 31, 10, 2, 8, 24, 14, 32, 27, 3, 9, 19, 13, 30, 6, 22, 11, 4, 25];
    const S: [&[u8; 64]; 8] = [
        &[14, 4, 13, 1, 2, 15, 11, 8, 3, 10, 6, 12, 5, 9, 0, 7, 0, 15, 7, 4, 14, 2, 13, 1, 10, 6, 12, 11, 9, 5, 3, 8, 4, 1, 14, 8, 13, 6, 2, 11, 15, 12, 9, 7, 3, 10, 5, 0, 15, 12, 8, 2, 4, 9, 1, 7, 5, 11, 3, 14, 10, 0, 6, 13],
        &[15, 1, 8, 14, 6, 11, 3, 4, 9, 7, 2, 13, 12, 0, 5, 10, 3, 13, 4, 7, 15, 2, 8, 14, 12, 0, 1, 10, 6, 9, 11, 5, 0, 14, 7, 11, 10, 4, 13, 1, 5, 8, 12, 6, 9, 3, 2, 15, 13, 8, 10, 1, 3, 15, 4, 2, 11, 6, 7, 12, 0, 5, 14, 9],
        &[10, 0, 9, 14, 6, 3, 15, 5, 1, 13, 12, 7, 11, 4, 2, 8, 13, 7, 0, 9, 3, 4, 6, 10, 2, 8, 5, 14, 12, 11, 15, 1, 13, 6, 4, 9, 8, 15, 3, 0, 11, 1, 2, 12, 5, 10, 14, 7, 1, 10, 13, 0, 6, 9, 8, 7, 4, 15, 14, 3, 11, 5, 2, 12],
        &[7, 13, 14, 3, 0, 6, 9, 10, 1, 2, 8, 5, 11, 12, 4, 15, 13, 8, 11, 5, 6, 15, 0, 3, 4, 7, 2, 12, 1, 10, 14, 9, 10, 6, 9, 0, 12, 11, 7, 13, 15, 1, 3, 14, 5, 2, 8, 4, 3, 15, 0, 6, 10, 1, 13, 8, 9, 4, 5, 11, 12, 7, 2, 14],
        &[2, 12, 4, 1, 7, 10, 11, 6, 8, 5, 3, 15, 13, 0, 14, 9, 14, 11, 2, 12, 4, 7, 13, 1, 5, 0, 15, 10, 3, 9, 8, 6, 4, 2, 1, 11, 10, 13, 7, 8, 15, 9, 12, 5, 6, 3, 0, 14, 11, 8, 12, 7, 1, 14, 2, 13, 6, 15, 0, 9, 10, 4, 5, 3],
        &[12, 1, 10, 15, 9, 2, 6, 8, 0, 13, 3, 4, 14, 7, 5, 11, 10, 15, 4, 2, 7, 12, 9, 5, 6, 1, 13, 14, 0, 11, 3, 8, 9, 14, 15, 5, 2, 8, 12, 3, 7, 0, 4, 10, 1, 13, 11, 6, 4, 3, 2, 12, 9, 5, 15, 10, 11, 14, 1, 7, 6, 0, 8, 13],
        &[4, 11, 2, 14, 15, 0, 8, 13, 3, 12, 9, 7, 5, 10, 6, 1, 13, 0, 11, 7, 4, 9, 1, 10, 14, 3, 5, 12, 2, 15, 8, 6, 1, 4, 11, 13, 12, 3, 7, 14, 10, 15, 6, 8, 0, 5, 9, 2, 6, 11, 13, 8, 1, 4, 10, 7, 9, 5, 0, 15, 14, 2, 3, 12],
        &[13, 2, 8, 4, 6, 15, 11, 1, 10, 9, 3, 14, 5, 0, 12, 7, 1, 15, 13, 8, 10, 3, 7, 4, 12, 5, 6, 11, 0, 14, 9, 2, 7, 11, 4, 1, 9, 12, 14, 2, 0, 6, 10, 13, 15, 3, 5, 8, 2, 1, 14, 7, 4, 10, 8, 13, 15, 12, 9, 0, 3, 5, 6, 11],
    ];
    // The initial and final permutations, by rule: odd columns after even ones, from the bottom.
    let ip: Vec<u8> = [58, 60, 62, 64, 57, 59, 61, 63].iter().flat_map(|s| (0..8).map(move |i| s - 8 * i)).collect();
    // Spread 7 bytes over 8, leaving the parity bits empty.
    let k = key7.iter().fold(0u64, |v, b| v << 8 | u64::from(*b));
    let key = (0..8).fold(0u64, |v, i| v << 8 | (k >> (49 - 7 * i) & 0x7f) << 1);
    let cd = permute(key, 64, &PC1);
    let (mut c, mut d) = (cd >> 28, cd & 0x0fff_ffff);
    let v = permute(u64::from_be_bytes(*block), 64, &ip);
    let (mut l, mut r) = (v >> 32, v & 0xffff_ffff);
    for round in 0..16 {
        for _ in 0..if matches!(round, 0 | 1 | 8 | 15) { 1 } else { 2 } {
            c = (c << 1 | c >> 27) & 0x0fff_ffff;
            d = (d << 1 | d >> 27) & 0x0fff_ffff;
        }
        let x = permute(r, 32, &E) ^ permute(c << 28 | d, 56, &PC2);
        let s = (0..8).fold(0u64, |o, i| {
            let b = (x >> (42 - 6 * i) & 63) as usize;
            // The outer bits choose the row.
            o << 4 | u64::from(S[i][(b & 32) + (b & 1) * 16 + (b >> 1 & 15)])
        });
        (l, r) = (r, l ^ permute(s, 32, &P));
    }
    let out = r << 32 | l;
    // The final permutation undoes the initial one.
    let mut v = 0u64;
    for (i, t) in ip.iter().enumerate() {
        v |= (out >> (63 - i) & 1) << (64 - u32::from(*t));
    }
    v.to_be_bytes()
}

fn nt_hash(password: &str) -> [u8; 16] {
    md4(&password.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<u8>>())
}
fn challenge_hash(peer: &[u8; 16], server: &[u8; 16], user: &[u8]) -> [u8; 8] {
    // Without a "DOMAIN\" in front.
    let user = user.rsplit(|c| *c == b'\\').next().unwrap_or(user);
    sha1(&[&peer[..], server, user].concat())[..8].try_into().unwrap()
}
/// The answer to the server's challenge.
pub fn response(password: &str, user: &[u8], server: &[u8; 16], peer: &[u8; 16]) -> [u8; 24] {
    let c = challenge_hash(peer, server, user);
    let mut key = nt_hash(password).to_vec();
    key.resize(21, 0);
    let mut out = [0; 24];
    for (o, k) in out.chunks_mut(8).zip(key.chunks(7)) {
        o.copy_from_slice(&des(k, &c));
    }
    out
}
/// What the server answers to that if it knows the password as well: "S=" and 40 digits.
pub fn authenticator(password: &str, user: &[u8], server: &[u8; 16], peer: &[u8; 16], response: &[u8; 24]) -> String {
    let twice = md4(&nt_hash(password));
    let d = sha1(&[&twice[..], response, b"Magic server to client signing constant"].concat());
    let c = challenge_hash(peer, server, user);
    let d = sha1(&[&d[..], &c, b"Pad to make it do more than one iteration"].concat());
    format!("S={}", d.iter().map(|b| format!("{b:02X}")).collect::<String>())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::{hex, unhex};

    /// RFC 1320 and RFC 2759, section 9.2
    #[test]
    fn standard_vectors() {
        assert_eq!(hex(&md4(b"")), "31d6cfe0d16ae931b73c59d7e0c089c0");
        assert_eq!(hex(&md4(b"message digest")), "d9130a8164549fe818874806e1c7014b");
        assert_eq!(hex(&md4(b"12345678901234567890123456789012345678901234567890123456789012345678901234567890")), "e33b4ddc9c38f2199c3e7b164fcc0536");
        let server: [u8; 16] = unhex("5B5D7C7D7B3F2F3E3C2C602132262628").unwrap().try_into().unwrap();
        let peer: [u8; 16] = unhex("21402324255E262A28295F2B3A337C7E").unwrap().try_into().unwrap();
        assert_eq!(hex(&challenge_hash(&peer, &server, b"User")), "d02e4386bce91226");
        assert_eq!(hex(&nt_hash("clientPass")), "44ebba8d5312b8d611474411f56989ae");
        let r = response("clientPass", b"User", &server, &peer);
        assert_eq!(hex(&r), "82309ecd8d708b5ea08faa3981cd83544233114a3d85d6df");
        assert_eq!(response("clientPass", b"DOMAIN\\User", &server, &peer), r);
        assert_eq!(authenticator("clientPass", b"User", &server, &peer, &r), "S=407A5589115FD0D6209F510FE9C04566932CDA56");
    }
}
