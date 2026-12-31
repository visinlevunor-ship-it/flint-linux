//! Colours for what Flint's programs say. Only on a terminal that knows them: files, pipes, `TERM=dumb`
//! and `NO_COLOR` get the plain text.

extern crate std;
use std::io::IsTerminal;
use std::{env, format, string::String, string::ToString};

pub const RED: &str = "1;31";
pub const GREEN: &str = "1;32";
/// The spark in the logo
pub const YELLOW: &str = "1;33";
pub const BLUE: &str = "1;34";
pub const CYAN: &str = "1;36";
pub const BOLD: &str = "1";

fn wanted(terminal: bool, term: Option<&str>, no_color: Option<&str>) -> bool {
    terminal && term != Some("dumb") && no_color.unwrap_or("").is_empty()
}

fn on(terminal: bool) -> bool {
    wanted(terminal, env::var("TERM").ok().as_deref(), env::var("NO_COLOR").ok().as_deref())
}

/// May stdout have colours?
pub fn stdout() -> bool {
    on(std::io::stdout().is_terminal())
}

/// May stderr have colours?
pub fn stderr() -> bool {
    on(std::io::stderr().is_terminal())
}

/// `text` in `color`, or as it is when colours are off.
pub fn paint(on: bool, color: &str, text: &str) -> String {
    if on && !text.is_empty() { format!("\x1b[{color}m{text}\x1b[0m") } else { text.to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_where_wanted() {
        assert!(wanted(true, Some("linux"), None));
        assert!(wanted(true, None, Some("")));
        assert!(!wanted(false, Some("linux"), None));
        assert!(!wanted(true, Some("dumb"), None));
        assert!(!wanted(true, Some("linux"), Some("1")));
        assert_eq!(paint(true, GREEN, "ok"), "\x1b[1;32mok\x1b[0m");
        assert_eq!(paint(false, GREEN, "ok"), "ok");
    }
}
