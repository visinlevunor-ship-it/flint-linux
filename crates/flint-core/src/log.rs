//! Minimal logging to stderr (the console, for PID 1).

use std::fmt;
use std::io::Write;
use std::sync::OnceLock;

use crate::color::{self, paint};

static TAG: OnceLock<&'static str> = OnceLock::new();

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Info,
    /// Something worth being glad about
    Good,
    Warn,
    Error,
}

/// Set the program tag shown in front of every line. First call wins.
pub fn init(tag: &'static str) {
    let _ = TAG.set(tag);
}

pub fn emit(level: Level, args: fmt::Arguments<'_>) {
    let tag = TAG.get().copied().unwrap_or("flint");
    let on = color::stderr();
    let line = match level {
        Level::Info => format!("{tag}: {args}"),
        Level::Good => paint(on, color::GREEN, &format!("{tag}: {args}")),
        Level::Warn => paint(on, color::YELLOW, &format!("{tag}: warning: {args}")),
        Level::Error => paint(on, color::RED, &format!("{tag}: error: {args}")),
    };
    // Logging must never fail the caller (stderr may be closed very early in boot).
    let _ = std::io::stderr().write_all((line + "\n").as_bytes());
}

#[macro_export]
macro_rules! flint_info {
    ($($t:tt)*) => { $crate::log::emit($crate::log::Level::Info, format_args!($($t)*)) };
}
#[macro_export]
macro_rules! flint_good {
    ($($t:tt)*) => { $crate::log::emit($crate::log::Level::Good, format_args!($($t)*)) };
}
#[macro_export]
macro_rules! flint_warn {
    ($($t:tt)*) => { $crate::log::emit($crate::log::Level::Warn, format_args!($($t)*)) };
}
#[macro_export]
macro_rules! flint_err {
    ($($t:tt)*) => { $crate::log::emit($crate::log::Level::Error, format_args!($($t)*)) };
}
