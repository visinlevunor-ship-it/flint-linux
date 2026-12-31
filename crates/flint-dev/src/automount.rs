//! Automounting USB sticks and SD cards (run by `devd`).
//!
//! When a partition (or a whole disk without partitions) of a removable disk appears and
//! holds a file system Flint knows (FAT, exFAT, ext2/3/4, NTFS), it is mounted at
//! `/media/LABEL`, owned by the first user (uid 1000), with `nosuid,nodev,noexec`. When the
//! device goes away it is unmounted (lazily: a program may still be inside) and the
//! directory removed. Run `umount /media/LABEL` before pulling a stick out, so what was
//! written reaches it.
//!
//! Never touched: the disk Flint booted from (its boot and data partitions), disks that are
//! not removable, and devices that are already mounted. Labels come from the device, so
//! they are reduced to a safe file name before use.

use std::fs;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;
use std::time::Duration;

use flint_core::sys;

use crate::persist;

pub const MEDIA: &str = "/media";
const OWNER: u32 = 1000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fs {
    Vfat,
    Exfat,
    Ext4,
    Ntfs,
}

impl Fs {
    fn kernel_name(self) -> &'static str {
        match self {
            Fs::Vfat => "vfat",
            Fs::Exfat => "exfat",
            Fs::Ext4 => "ext4",
            Fs::Ntfs => "ntfs3",
        }
    }

    fn options(self) -> String {
        match self {
            Fs::Vfat => format!("uid={OWNER},gid={OWNER},umask=0022,shortname=mixed,flush"),
            Fs::Exfat | Fs::Ntfs => format!("uid={OWNER},gid={OWNER},umask=0022"),
            Fs::Ext4 => String::new(),
        }
    }
}

/// The file system and label in the first 4 KiB of a device.
pub fn probe(head: &[u8]) -> Option<(Fs, String)> {
    let text = |b: &[u8]| String::from_utf8_lossy(b).trim_end_matches(['\0', ' ']).to_string();
    if head.len() >= 512 && head[510] == 0x55 && head[511] == 0xAA {
        if &head[3..11] == b"EXFAT   " {
            return Some((Fs::Exfat, String::new()));
        }
        if &head[3..11] == b"NTFS    " {
            return Some((Fs::Ntfs, String::new()));
        }
        if &head[82..87] == b"FAT32" {
            return Some((Fs::Vfat, text(&head[71..82])));
        }
        if &head[54..59] == b"FAT16" || &head[54..59] == b"FAT12" {
            return Some((Fs::Vfat, text(&head[43..54])));
        }
    }
    if head.len() >= 1024 + 136 && head[1024 + 56..1024 + 58] == [0x53, 0xEF] {
        return Some((Fs::Ext4, text(&head[1024 + 120..1024 + 136])));
    }
    None
}

/// A label from an untrusted device, as one safe directory name (never empty, `.` or `..`,
/// no `/`). FAT's "NO NAME" counts as no label.
pub fn safe_name(label: &str, dev: &str) -> String {
    let mut s: String = label
        .trim()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') { c } else { '_' })
        .take(32)
        .collect();
    s = s.trim_start_matches('.').to_string();
    if s.is_empty() || s == "NO_NAME" || s.chars().all(|c| c == '_') {
        s = dev.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    }
    if s.is_empty() {
        s = "disk".into();
    }
    s
}

fn read_head(dev: &str) -> io::Result<Vec<u8>> {
    let mut f = fs::File::open(format!("/dev/{dev}"))?;
    let mut b = vec![0u8; 4096];
    f.seek(SeekFrom::Start(0))?;
    let n = f.read(&mut b)?;
    b.truncate(n);
    Ok(b)
}

fn boot_disk() -> Option<String> {
    let mounts = sys::read_mounts().ok()?;
    let boot = mounts.iter().find(|m| m.target == "/boot")?;
    persist::disk_of(boot.device.strip_prefix("/dev/")?)
}

fn has_partitions(disk: &str) -> bool {
    fs::read_dir(format!("/sys/class/block/{disk}")).is_ok_and(|rd| rd.flatten().any(|e| e.path().join("partition").exists()))
}

fn load_module(name: &str) {
    if let Ok(idx) = crate::index::Index::running() {
        let _ = crate::loader::Loader::new(&idx).load(name, "");
    }
}

/// Mount `dev` (sdb1, mmcblk0p1, sdc) if it should be. Ok(Some(path)) when it was.
pub fn mount(dev: &str) -> Result<Option<String>, String> {
    let disk = persist::disk_of(dev).ok_or_else(|| format!("{dev}: no such block device"))?;
    if dev == disk && has_partitions(&disk) {
        return Ok(None); // the partitions get their own events
    }
    let ours = |d: Option<String>| d.as_deref() == Some(disk.as_str());
    if !persist::removable(&disk) || ours(boot_disk()) || ours(crate::ventoy::stick()) {
        return Ok(None);
    }
    let node = format!("/dev/{dev}");
    if !persist::wait_for(&node, Duration::from_secs(2)) {
        return Err(format!("{node} did not appear"));
    }
    let mounts = sys::read_mounts().map_err(|e| e.to_string())?;
    if mounts.iter().any(|m| m.device == node) {
        return Ok(None);
    }
    let Some((fs_kind, label)) = read_head(dev).ok().and_then(|h| probe(&h)) else { return Ok(None) };
    let base = safe_name(&label, dev);
    let taken = |p: &str| mounts.iter().any(|m| m.target == p) || Path::new(p).exists() && fs::read_dir(p).is_ok_and(|mut d| d.next().is_some());
    let mut target = format!("{MEDIA}/{base}");
    if taken(&target) {
        target = format!("{MEDIA}/{base}-{dev}");
        if taken(&target) {
            return Err(format!("{target} is in use"));
        }
    }
    load_module(fs_kind.kernel_name());
    load_module("nls_iso8859_1");
    load_module("nls_utf8");
    fs::create_dir_all(&target).map_err(|e| format!("{target}: {e}"))?;
    let flags = libc::MS_NOSUID | libc::MS_NODEV | libc::MS_NOEXEC | libc::MS_NOATIME;
    let opts = fs_kind.options();
    let data = (!opts.is_empty()).then_some(opts.as_str());
    if let Err(e) = sys::mount(&node, &target, fs_kind.kernel_name(), flags, data) {
        let _ = fs::remove_dir(&target);
        return Err(format!("cannot mount {node} ({}) on {target}: {e}", fs_kind.kernel_name()));
    }
    Ok(Some(target))
}

/// Unmount whatever `dev` had mounted under /media (it is gone).
pub fn unmount(dev: &str) -> Vec<String> {
    let node = format!("/dev/{dev}");
    let mut done = Vec::new();
    for m in sys::read_mounts().unwrap_or_default() {
        if m.device != node || !m.target.starts_with(&format!("{MEDIA}/")) {
            continue;
        }
        let Ok(c) = std::ffi::CString::new(m.target.clone()) else { continue };
        // SAFETY: umount2 with a valid path; MNT_DETACH because the device is already gone.
        if unsafe { libc::umount2(c.as_ptr(), libc::MNT_DETACH) } == 0 {
            let _ = fs::remove_dir(&m.target);
            done.push(m.target);
        }
    }
    done
}

/// Mount the removable devices that were already there when devd started.
pub fn mount_present() {
    let Ok(rd) = fs::read_dir("/sys/class/block") else { return };
    let mut names: Vec<String> = rd.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    for n in names {
        report(&n, mount(&n));
    }
}

pub fn report(dev: &str, r: Result<Option<String>, String>) {
    match r {
        Ok(Some(t)) => eprintln!("devd: /dev/{dev} mounted on {t}"),
        Ok(None) => {}
        Err(e) => eprintln!("devd: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_safe() {
        assert_eq!(safe_name("MY STICK", "sdb1"), "MY_STICK");
        assert_eq!(safe_name("../etc", "sdb1"), "_etc");
        assert_eq!(safe_name("..", "sdb1"), "sdb1");
        assert_eq!(safe_name("/", "sdb1"), "sdb1");
        assert_eq!(safe_name("", "mmcblk0p1"), "mmcblk0p1");
        assert_eq!(safe_name("NO NAME", "sdc1"), "sdc1");
        assert_eq!(safe_name(".hidden", "sdb1"), "hidden");
        assert_eq!(safe_name("Fotos-2026", "sdb1"), "Fotos-2026");
        assert_eq!(safe_name(&"x".repeat(100), "sdb1").len(), 32);
        for evil in ["a/b", "a\0b", "a\nb", "é"] {
            let s = safe_name(evil, "sdb1");
            assert!(!s.contains('/') && !s.contains('\0') && s != "." && s != "..", "{evil:?} -> {s:?}");
        }
    }

    #[test]
    fn probes() {
        let mut fat = vec![0u8; 4096];
        fat[510] = 0x55;
        fat[511] = 0xAA;
        fat[82..87].copy_from_slice(b"FAT32");
        fat[71..82].copy_from_slice(b"PHOTOS     ");
        assert_eq!(probe(&fat), Some((Fs::Vfat, "PHOTOS".into())));

        let mut ex = vec![0u8; 4096];
        ex[510] = 0x55;
        ex[511] = 0xAA;
        ex[3..11].copy_from_slice(b"EXFAT   ");
        assert_eq!(probe(&ex), Some((Fs::Exfat, String::new())));

        let mut e4 = vec![0u8; 4096];
        e4[1024 + 56] = 0x53;
        e4[1024 + 57] = 0xEF;
        e4[1024 + 120..1024 + 125].copy_from_slice(b"stuff");
        assert_eq!(probe(&e4), Some((Fs::Ext4, "stuff".into())));

        assert_eq!(probe(&vec![0u8; 4096]), None);
        assert_eq!(probe(&[]), None);
    }
}
