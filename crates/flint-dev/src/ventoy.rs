//! Booting from an image file on a Ventoy stick. flint-boot leaves `/ventoy.map`, which says
//! where on which disk the pieces of the file are (see boot/src/ventoy.rs). The device mapper
//! joins them into one disk, and a loop device on top gives that disk partitions, so the rest
//! of Flint sees the same thing as when the image is written to a stick of its own.

use std::fs;
use std::io::Read;
use std::os::unix::io::AsRawFd;
use std::path::Path;
use std::time::Duration;

use crate::persist::wait_for;

const MAP: &str = "/ventoy.map";
/// The names of the loop device and of the disk with the image file: "loop0 sda".
const STATE: &str = "/run/flint/ventoy";

#[derive(Debug, PartialEq, Eq)]
struct Map {
    /// Ventoy's ID, at byte 0x180 of the disk
    id: [u8; 16],
    bytes: u64,
    /// (start in the image, length, start on the disk), in 512-byte sectors
    pieces: Vec<(u64, u64, u64)>,
}

fn parse(text: &str) -> Option<Map> {
    let mut lines = text.lines();
    let mut head = lines.next()?.strip_prefix("disk ")?.split(' ');
    let hex = head.next()?;
    let bytes: u64 = head.next()?.parse().ok()?;
    if hex.len() != 32 || !hex.is_ascii() {
        return None;
    }
    let mut id = [0u8; 16];
    for (i, b) in id.iter_mut().enumerate() {
        *b = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).ok()?;
    }
    let mut pieces = Vec::new();
    let mut at = 0;
    for l in lines {
        let n: Vec<u64> = l.split(' ').map(|w| w.parse().ok()).collect::<Option<_>>()?;
        let [start, len, disk] = n[..] else { return None };
        // No holes, no overlaps, nothing beyond the end of the disk.
        if start != at || len == 0 || disk.checked_add(len)? > bytes / 512 {
            return None;
        }
        at += len;
        pieces.push((start, len, disk));
    }
    (!pieces.is_empty()).then_some(Map { id, bytes, pieces })
}

/// The disk the image file is on.
fn find_disk(map: &Map) -> Option<String> {
    for e in fs::read_dir("/sys/block").ok()?.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if ["loop", "dm-", "ram", "zram"].iter().any(|p| name.starts_with(p)) {
            continue;
        }
        let size: u64 = fs::read_to_string(e.path().join("size")).ok().and_then(|s| s.trim().parse().ok()).unwrap_or(0);
        let mut mbr = [0u8; 512];
        let ok = size * 512 == map.bytes && fs::File::open(format!("/dev/{name}")).and_then(|mut f| f.read_exact(&mut mbr)).is_ok();
        if ok && mbr[0x180..0x190] == map.id {
            return Some(name);
        }
    }
    None
}

const DM_DEV_CREATE: u8 = 3;
const DM_DEV_SUSPEND: u8 = 6; // without the suspend flag: resume
const DM_TABLE_LOAD: u8 = 9;
const DM_HEADER: usize = 312;
const DM_READONLY: u32 = 1;

fn put(b: &mut [u8], at: usize, v: &[u8]) {
    b[at..at + v.len()].copy_from_slice(v);
}

/// One device mapper request: `struct dm_ioctl`, then the table.
fn dm_request(name: &str, flags: u32, targets: &[(u64, u64, String)]) -> Vec<u8> {
    let mut b = vec![0u8; DM_HEADER];
    for (start, len, params) in targets {
        let room = (40 + params.len() + 1).div_ceil(8) * 8;
        let mut t = vec![0u8; room];
        put(&mut t, 0, &start.to_ne_bytes());
        put(&mut t, 8, &len.to_ne_bytes());
        put(&mut t, 20, &(room as u32).to_ne_bytes());
        put(&mut t, 24, b"linear");
        put(&mut t, 40, params.as_bytes());
        b.extend(t);
    }
    let size = b.len() as u32;
    for (at, v) in [(0, 4), (12, size), (16, DM_HEADER as u32), (20, targets.len() as u32), (28, flags)] {
        put(&mut b, at, &u32::to_ne_bytes(v));
    }
    put(&mut b, 48, name.as_bytes());
    b
}

fn ioctl(f: &fs::File, request: u32, arg: *mut libc::c_void) -> Result<i32, String> {
    // SAFETY: the callers pass a buffer laid out for the request, alive across the call.
    let rc = unsafe { libc::ioctl(f.as_raw_fd(), request as _, arg) };
    if rc < 0 {
        Err(std::io::Error::last_os_error().to_string())
    } else {
        Ok(rc)
    }
}

fn open_rw(path: &str) -> Result<fs::File, String> {
    fs::OpenOptions::new().read(true).write(true).open(path).map_err(|e| format!("{path}: {e}"))
}

/// Join the pieces into one block device; returns its path.
fn join(map: &Map, disk: &str, read_only: bool) -> Result<String, String> {
    let ctl = open_rw("/dev/mapper/control")?;
    let flags = if read_only { DM_READONLY } else { 0 };
    let table: Vec<_> = map.pieces.iter().map(|&(start, len, at)| (start, len, format!("/dev/{disk} {at}"))).collect();
    let run = |nr: u8, mut b: Vec<u8>| -> Result<Vec<u8>, String> {
        let request = 3 << 30 | (DM_HEADER as u32) << 16 | 0xFD << 8 | u32::from(nr);
        ioctl(&ctl, request, b.as_mut_ptr().cast()).map_err(|e| format!("device mapper: {e}"))?;
        Ok(b)
    };
    let made = run(DM_DEV_CREATE, dm_request("ventoy", 0, &[]))?;
    run(DM_TABLE_LOAD, dm_request("ventoy", flags, &table))?;
    run(DM_DEV_SUSPEND, dm_request("ventoy", 0, &[]))?;
    let dev = u64::from_ne_bytes(made[40..48].try_into().expect("8 bytes"));
    let path = format!("/dev/dm-{}", (dev & 0xFF) | (dev >> 12 & 0xF_FF00));
    if wait_for(&path, Duration::from_secs(3)) {
        Ok(path)
    } else {
        Err(format!("{path} did not appear"))
    }
}

const LOOP_CTL_GET_FREE: u32 = 0x4C82;
const LOOP_CONFIGURE: u32 = 0x4C0A;
const LO_READ_ONLY: u32 = 1;
const LO_PARTSCAN: u32 = 8;

/// A loop device with partitions on top of `dev`; returns its name.
fn with_partitions(dev: &str, read_only: bool) -> Result<String, String> {
    let n = ioctl(&open_rw("/dev/loop-control")?, LOOP_CTL_GET_FREE, std::ptr::null_mut()).map_err(|e| format!("loop device: {e}"))?;
    let name = format!("loop{n}");
    let path = format!("/dev/{name}");
    if !wait_for(&path, Duration::from_secs(3)) {
        return Err(format!("{path} did not appear"));
    }
    let backing = fs::OpenOptions::new().read(true).write(!read_only).open(dev).map_err(|e| format!("{dev}: {e}"))?;
    // struct loop_config: fd, block size, struct loop_info64 (its flags at 52), reserved
    let mut b = vec![0u8; 304];
    put(&mut b, 0, &(backing.as_raw_fd() as u32).to_ne_bytes());
    put(&mut b, 4, &512u32.to_ne_bytes());
    put(&mut b, 8 + 52, &(LO_PARTSCAN | if read_only { LO_READ_ONLY } else { 0 }).to_ne_bytes());
    put(&mut b, 8 + 56, b"ventoy");
    ioctl(&open_rw(&path)?, LOOP_CONFIGURE, b.as_mut_ptr().cast()).map_err(|e| format!("{path}: {e}"))?;
    Ok(name)
}

fn state() -> Option<(String, String)> {
    let s = fs::read_to_string(STATE).ok()?;
    s.trim().split_once(' ').map(|(a, b)| (a.to_string(), b.to_string()))
}

/// Is `disk` the image Flint was started from by Ventoy?
pub fn is_image(disk: &str) -> bool {
    state().is_some_and(|(l, _)| l == disk)
}

/// The Ventoy stick Flint is running from, e.g. "sda". Nothing else may mount or erase it.
pub fn stick() -> Option<String> {
    state().map(|(_, d)| d)
}

/// Was Flint started from an image file on a Ventoy stick?
pub fn started_from() -> bool {
    Path::new(MAP).exists()
}

/// Make the image available as a disk; returns its name. An error may mean that the stick
/// has not shown up yet.
pub fn attach() -> Result<String, String> {
    if let Some((l, _)) = state() {
        return Ok(l);
    }
    let text = fs::read_to_string(MAP).map_err(|e| format!("{MAP}: {e}"))?;
    let map = parse(&text).ok_or("Ventoy's description of the image makes no sense")?;
    let disk = find_disk(&map).ok_or("the Ventoy stick did not show up")?;
    let read_only = flint_core::live::is_live();
    let name = with_partitions(&join(&map, &disk, read_only)?, read_only)?;
    fs::create_dir_all("/run/flint").and_then(|()| fs::write(STATE, format!("{name} {disk}\n"))).map_err(|e| format!("{STATE}: {e}"))?;
    Ok(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEAD: &str = "disk 00112233445566778899aabbccddeeff 1048576\n";

    #[test]
    fn maps() {
        let m = parse(&format!("{HEAD}0 400 1000\n400 28 100\n")).unwrap();
        assert_eq!((m.id[1], m.id[15], m.bytes), (0x11, 0xFF, 1_048_576));
        assert_eq!(m.pieces, [(0, 400, 1000), (400, 28, 100)]);
        for bad in ["", "0 400 1000\n401 28 100\n", "0 400 2000\n", "0 0 5\n", "0 4\n", "0 x 5\n"] {
            assert_eq!(parse(&format!("{HEAD}{bad}")), None, "{bad:?}");
        }
        assert_eq!(parse("disk 0011 1048576\n0 1 1\n"), None);
    }

    #[test]
    fn device_mapper_request() {
        let b = dm_request("ventoy", DM_READONLY, &[(0, 400, "/dev/sda 1000".into()), (400, 28, "/dev/sda 100".into())]);
        let u = |at: usize| u32::from_ne_bytes(b[at..at + 4].try_into().unwrap());
        assert_eq!((u(0), u(12) as usize, u(16), u(20), u(28)), (4, b.len(), 312, 2, 1));
        assert_eq!(&b[48..55], b"ventoy\0");
        let second = 312 + u(312 + 20) as usize;
        assert_eq!(second % 8, 0);
        assert_eq!(u64::from_ne_bytes(b[second..second + 8].try_into().unwrap()), 400);
        assert_eq!(&b[second + 40..second + 53], b"/dev/sda 100\0");
    }
}
