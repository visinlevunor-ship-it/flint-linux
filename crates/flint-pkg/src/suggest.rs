//! "Did you mean ...?" for mistyped commands, and for words in the wrong order.

use std::io::{BufRead, IsTerminal, Write};

pub const COMMANDS: &[&str] = &[
    "install", "remove", "upgrade", "update", "autoremove", "list", "info", "files", "owns", "search", "verify", "repos", "build", "index", "kernels",
    "config", "key", "sign", "help",
];

/// What people type who know another package manager
const HABITS: &[(&str, &str)] = &[
    ("add", "install"), ("get", "install"), ("uninstall", "remove"), ("rm", "remove"), ("delete", "remove"), ("erase", "remove"), ("ls", "list"),
    ("find", "search"), ("show", "info"), ("which", "owns"), ("configure", "config"), ("settings", "config"), ("theme", "config"), ("kernel", "kernels"),
];

/// How many letters are wrong, missing, too many, or swapped with the next one.
pub fn distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.to_lowercase().chars().collect(), b.to_lowercase().chars().collect());
    let mut d = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for (i, row) in d.iter_mut().enumerate() {
        row[0] = i;
    }
    for j in 0..=b.len() {
        d[0][j] = j;
    }
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            let mut n = (d[i - 1][j] + 1).min(d[i][j - 1] + 1).min(d[i - 1][j - 1] + usize::from(a[i - 1] != b[j - 1]));
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                n = n.min(d[i - 2][j - 2] + 1);
            }
            d[i][j] = n;
        }
    }
    d[a.len()][b.len()]
}

/// The closest of `known`, if `word` is close to it at all.
pub fn closest<'a>(word: &str, known: impl IntoIterator<Item = &'a str>) -> Option<&'a str> {
    let most = match word.chars().count() {
        0..=2 => return None,
        3..=4 => 1,
        5..=8 => 2,
        _ => 3,
    };
    known.into_iter().map(|k| (distance(word, k), k)).filter(|(d, _)| *d <= most).min_by_key(|(d, _)| *d).map(|(_, k)| k)
}

fn as_command(word: &str) -> Option<&'static str> {
    COMMANDS.iter().find(|c| **c == word).copied().or_else(|| HABITS.iter().find(|(h, _)| *h == word).map(|(_, c)| *c))
}

/// The command line that was probably meant: `dwm config set gaps 10` for `config dwm set gaps 10`,
/// `ripgrep install`, `isntall ripgrep`, `add ripgrep`.
pub fn command(words: &[String]) -> Option<Vec<String>> {
    let first = words.first()?;
    if let Some(c) = as_command(first) {
        return Some([&[c.to_string()][..], &words[1..]].concat());
    }
    // A command later in the line belongs in front. (Only near the front: further on it is a value.)
    let near = &words[1..words.len().min(4)];
    let found = near.iter().position(|w| w == "config").or_else(|| near.iter().position(|w| COMMANDS.contains(&w.as_str())));
    if let Some(at) = found {
        let mut v = words.to_vec();
        let c = v.remove(at + 1);
        v.insert(0, c);
        return Some(v);
    }
    if let Some(c) = closest(first, COMMANDS.iter().copied()) {
        return Some([&[c.to_string()][..], &words[1..]].concat());
    }
    let at = near.iter().position(|w| closest(w, COMMANDS.iter().copied()).is_some())?;
    let mut v = words.to_vec();
    let c = closest(&v.remove(at + 1), COMMANDS.iter().copied())?.to_string();
    v.insert(0, c);
    Some(v)
}

/// A command line as one would type it, with quotes where the shell needs them.
pub fn shown(words: &[String]) -> String {
    let quote = |w: &String| {
        let plain = !w.is_empty() && w.chars().all(|c| c.is_alphanumeric() || "-_./:=+,@%~".contains(c));
        if plain { w.clone() } else { format!("\"{}\"", w.replace('\\', "\\\\").replace('"', "\\\"").replace('$', "\\$").replace('`', "\\`")) }
    };
    format!("pkg {}", words.iter().map(quote).collect::<Vec<_>>().join(" "))
}

/// Ask whether `words` was meant. Without somebody at the terminal the answer is no.
pub fn ask(words: &[String]) -> bool {
    let line = shown(words);
    if !std::io::stdin().is_terminal() || !std::io::stderr().is_terminal() {
        eprintln!("Did you mean: {line}");
        return false;
    }
    // Enter is a yes, except where something would go away.
    let careful = words.iter().any(|w| matches!(w.as_str(), "remove" | "autoremove" | "reset"));
    eprint!("Did you mean: {line}  [{}] ", if careful { "y/N" } else { "Y/n" });
    let _ = std::io::stderr().flush();
    let mut answer = String::new();
    if std::io::stdin().lock().read_line(&mut answer).unwrap_or(0) == 0 {
        eprintln!();
        return false;
    }
    match answer.trim().to_lowercase().as_str() {
        "" => !careful,
        a => a.starts_with('y'),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meant(line: &str) -> Option<String> {
        let w: Vec<String> = line.split(' ').map(String::from).collect();
        command(&w).map(|v| v.join(" "))
    }

    #[test]
    fn order_typos_and_habits() {
        assert_eq!(meant("dwm config set gaps 10").as_deref(), Some("config dwm set gaps 10"));
        assert_eq!(meant("dwm set config gaps 10").as_deref(), Some("config dwm set gaps 10"));
        assert_eq!(meant("ripgrep install").as_deref(), Some("install ripgrep"));
        assert_eq!(meant("isntall ripgrep").as_deref(), Some("install ripgrep"));
        assert_eq!(meant("instal ripgrep fd").as_deref(), Some("install ripgrep fd"));
        assert_eq!(meant("add ripgrep").as_deref(), Some("install ripgrep"));
        assert_eq!(meant("uninstall ripgrep").as_deref(), Some("remove ripgrep"));
        assert_eq!(meant("serach editor").as_deref(), Some("search editor"));
        assert_eq!(meant("dwm confg set gaps 10").as_deref(), Some("config dwm set gaps 10"));
        assert_eq!(meant("xyzzy"), None);
        assert_eq!(meant("ripgrep"), None);
    }

    #[test]
    fn near_words() {
        assert_eq!(distance("gasp", "gaps"), 1);
        assert_eq!(closest("colour", ["color", "gaps"]), Some("color"));
        assert_eq!(closest("ocaen", ["ocean", "forest"]), Some("ocean"));
        assert_eq!(closest("ab", ["abc"]), None);
        assert_eq!(closest("zebra", ["ocean", "forest"]), None);
    }

    #[test]
    fn can_be_typed_again() {
        let w = ["config", "dwm", "set", "color", "#ff5577"].map(String::from);
        assert_eq!(shown(&w), "pkg config dwm set color \"#ff5577\"");
    }
}
