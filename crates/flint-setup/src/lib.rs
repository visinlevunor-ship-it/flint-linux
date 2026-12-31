//! `flint-install` (put Flint on a disk), `flint-update` (bring an installed Flint up to
//! date) and `flint-setup` (first-boot setup: user, passwords, host name, time zone, Wi-Fi).

mod copy;
mod desktop;
pub mod efi;
pub mod firstboot;
mod install;
mod update;

pub use firstboot::main as setup;
pub use install::main as install;
pub use update::main as update;
