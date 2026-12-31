//! Started from Ventoy (a USB stick that boots .iso and .img files), Flint's image is a disk
//! only the firmware can see: Linux finds just Ventoy's own partitions. Ventoy leaves a UEFI
//! variable that says which disk the image file is on and which sectors it occupies. This
//! turns that into a small text file, `/ventoy.map` in the initramfs, from which Flint puts
//! the image together again (crates/flint-dev/src/ventoy.rs):
//!
//! ```text
//! disk 00112233445566778899aabbccddeeff 31457280000
//! 0 557056 1050624
//! ```
//!
//! The first line is the disk's Ventoy ID and its size in bytes; then one line for each piece
//! of the file: where it goes in the image, its length, where it is on the disk (all in
//! sectors of 512 bytes).

use core::fmt::{self, Write};

/// Size of Ventoy's `ventoy_os_param`.
pub const PARAM_SIZE: usize = 512;
/// 77772020-2e77-6576-6e74-6f792e6e6574, in on-disk byte order.
const GUID: [u8; 16] = [0x20, 0x20, 0x77, 0x77, 0x77, 0x2e, 0x76, 0x65, 0x6e, 0x74, 0x6f, 0x79, 0x2e, 0x6e, 0x65, 0x74];
/// Room one piece takes in the text, at most.
const LINE: usize = 64;

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

fn u64_at(b: &[u8], at: usize) -> u64 {
    u64::from(u32_at(b, at)) | u64::from(u32_at(b, at + 4)) << 32
}

/// Address and length of the list of pieces, from a valid parameter block.
pub fn location(param: &[u8; PARAM_SIZE]) -> Option<(u64, usize)> {
    let sum = param.iter().fold(0u8, |a, b| a.wrapping_add(*b));
    let (addr, len) = (u64_at(param, 437), u32_at(param, 445) as usize);
    (param[..16] == GUID && sum == 0 && addr != 0 && (28 + 16..=1 << 20).contains(&len)).then_some((addr, len))
}

/// Bytes [`archive`] may need for a list of `len` bytes.
pub fn archive_size(len: usize) -> usize {
    1024 + len / 16 * LINE
}

struct Text<'a> {
    out: &'a mut [u8],
    n: usize,
}

impl Write for Text<'_> {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        let end = self.n + s.len();
        self.out.get_mut(self.n..end).ok_or(fmt::Error)?.copy_from_slice(s.as_bytes());
        self.n = end;
        Ok(())
    }
}

impl Text<'_> {
    /// One cpio (newc) entry's header and name; the data follows.
    fn header(&mut self, name: &str, mode: u32, size: usize) -> fmt::Result {
        write!(self, "070701{:08x}{mode:08x}{:08x}{:08x}{:08x}{:08x}{size:08x}", 0, 0, 0, 1, 0)?;
        write!(self, "{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{name}\0", 0, 0, 0, 0, name.len() + 1, 0)?;
        self.pad()
    }

    fn pad(&mut self) -> fmt::Result {
        while self.n % 4 != 0 {
            self.write_str("\0")?;
        }
        Ok(())
    }
}

/// Write the cpio archive with `/ventoy.map` to `out`. Returns its length (a multiple of 4),
/// or None if the data makes no sense.
pub fn archive(param: &[u8; PARAM_SIZE], list: &[u8], out: &mut [u8]) -> Option<usize> {
    if list.len() < 28 || list[..16] != GUID {
        return None;
    }
    let unit = u64::from(u32_at(list, 16)) / 512;
    let count = u32_at(list, 24) as usize;
    let pieces = list.get(28..28 + count.checked_mul(16)?)?;
    if !matches!(unit, 1 | 4) || count == 0 {
        return None;
    }
    let mut t = Text { out, n: 0 };
    t.header("ventoy.map", 0o100_600, 0).ok()?;
    let start = t.n;
    t.write_str("disk ").ok()?;
    for b in &param[17..33] {
        write!(t, "{b:02x}").ok()?;
    }
    writeln!(t, " {}", u64_at(param, 33)).ok()?;
    for p in pieces.chunks_exact(16) {
        writeln!(t, "{} {} {}", u64::from(u32_at(p, 4)) * unit, u64::from(u32_at(p, 0)) * unit, u64_at(p, 8)).ok()?;
    }
    let size = t.n - start;
    t.pad().ok()?;
    let end = t.n;
    // The size is known only now: write the header again.
    t.n = 0;
    t.header("ventoy.map", 0o100_600, size).ok()?;
    t.n = end;
    t.header("TRAILER!!!", 0, 0).ok()?;
    Some(t.n)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn param() -> [u8; PARAM_SIZE] {
        let mut p = [0u8; PARAM_SIZE];
        p[..16].copy_from_slice(&GUID);
        for (i, b) in p[17..33].iter_mut().enumerate() {
            *b = i as u8 * 0x11;
        }
        p[33..41].copy_from_slice(&31_457_280_000u64.to_le_bytes());
        p[437..445].copy_from_slice(&0x7000_1000u64.to_le_bytes());
        p[445..449].copy_from_slice(&60u32.to_le_bytes());
        p[16] = 0u8.wrapping_sub(p.iter().fold(0u8, |a, b| a.wrapping_add(*b)));
        p
    }

    fn list(unit: u32) -> Vec<u8> {
        let mut l = GUID.to_vec();
        for v in [unit, 512, 2, 100, 0, 5000, 0, 7, 100, 9000, 1] {
            l.extend(u32::to_le_bytes(v));
        }
        l
    }

    #[test]
    fn parameter_block() {
        let mut p = param();
        assert_eq!(location(&p), Some((0x7000_1000, 60)));
        p[40] ^= 1;
        assert_eq!(location(&p), None, "checksum");
        assert_eq!(location(&[0; PARAM_SIZE]), None);
    }

    #[test]
    fn map_in_a_cpio_archive() {
        let mut out = vec![0xAAu8; archive_size(60)];
        let n = archive(&param(), &list(2048), &mut out).unwrap();
        assert_eq!(n % 4, 0);
        let s = String::from_utf8(out[..n].to_vec()).unwrap();
        let want = "disk 00112233445566778899aabbccddeeff 31457280000\n0 400 5000\n400 28 4294976296\n";
        assert!(s.contains(want), "{s:?}");
        assert!(s.starts_with("070701") && s.contains("ventoy.map\0") && s.contains("TRAILER!!!\0"));
        assert_eq!(usize::from_str_radix(&s[54..62], 16).unwrap(), want.len(), "file size field");
        assert_eq!(usize::from_str_radix(&s[94..102], 16).unwrap(), "ventoy.map\0".len());
        assert_eq!(s.find(want).unwrap() % 4, 0);

        let n = archive(&param(), &list(512), &mut out).unwrap();
        assert!(String::from_utf8_lossy(&out[..n]).contains("\n0 100 5000\n100 7 4294976296\n"));
        assert_eq!(archive(&param(), &list(4096), &mut out), None);
        assert_eq!(archive(&param(), &list(512)[..50], &mut out), None, "cut short");
        assert_eq!(archive(&param(), &list(512), &mut [0; 200]), None, "no room");
    }
}
