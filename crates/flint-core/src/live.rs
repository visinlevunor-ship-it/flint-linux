//! Live sessions: booted with `flint.live=1` (or the older `flint.persist=0`).
//!
//! A live session keeps nothing. No data partition is looked for, created or used, the boot
//! partition is mounted read-only, and everything written lives in RAM until the next
//! reboot. Every program that could write to the stick asks [`is_live`] first.

/// Does this kernel command line ask for a live session?
pub fn is_live_cmdline(cmdline: &str) -> bool {
    cmdline.split_whitespace().any(|w| matches!(w, "flint.live=1" | "flint.live" | "flint.persist=0"))
}

/// Is the running system a live session?
#[cfg(feature = "std")]
pub fn is_live() -> bool {
    std::fs::read_to_string("/proc/cmdline").is_ok_and(|c| is_live_cmdline(&c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_flags() {
        assert!(is_live_cmdline("quiet flint.live=1 loglevel=3"));
        assert!(is_live_cmdline("flint.live"));
        assert!(is_live_cmdline("quiet flint.persist=0"));
        assert!(!is_live_cmdline("quiet loglevel=3 flint.esp=abc"));
        assert!(!is_live_cmdline("flint.live=0 flint.persist=1"));
        assert!(!is_live_cmdline("noflint.live=1"));
    }
}
