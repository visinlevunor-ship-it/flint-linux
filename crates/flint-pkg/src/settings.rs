//! `pkg config PROGRAM set|install theme|reset`: colors, gradients, wallpaper and the like.
//!
//! What can be set is up to each program's package, in `/usr/share/flint/settings/PROGRAM`:
//!
//! ```text
//! set color gradient #ffc94a What is in focus
//! set gaps number:0:200 10 Space between windows
//! file .config/hypr/flint.conf          (optional: for programs with a configuration format of their own)
//! | general { gaps_in = {gaps} }        (what goes in it)
//! ```
//!
//! What somebody chose is in their `~/.config/flint/PROGRAM`, as `KEY VALUE` lines. A program that
//! reads that file itself (Flint's dwm and st) notices a change through SIGURG, which any other program ignores.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use flint_core::color;

use crate::suggest;

#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    Color,
    /// A color, or several with an angle
    Gradient,
    /// A picture's path, or what `Gradient` takes
    Picture,
    Number(i64, i64),
    Choice(Vec<String>),
    Text,
}

#[derive(Debug, Clone)]
pub struct Setting {
    pub key: String,
    pub kind: Kind,
    pub default: String,
    pub about: String,
}

#[derive(Debug, Default)]
pub struct Program {
    pub name: String,
    pub settings: Vec<Setting>,
    /// Files written for the program: path below the home directory, lines with {KEY} in them
    pub files: Vec<(String, Vec<String>)>,
}

/// Themes that are always there. Others are files with the same lines, in /usr/share/flint/themes
/// or ~/.config/flint/themes.
const THEMES: &[(&str, &str, &str)] = &[
    ("flint", "gold on black, the default", "color #ffc94a\nbackground #0b0b0c\ntext #c3ccd8\nborder #3a3d44\nwallpaper #0b0b0c"),
    ("light", "dark on light gray", "color #b07a00\nbackground #eef1f5\ntext #1b1c1f\nborder #c3ccd8\nwallpaper #f6f8fa #c3ccd8 90"),
    ("mono", "black and white", "color #ffffff\nbackground #000000\ntext #cccccc\nborder #333333\nwallpaper #000000"),
    ("ocean", "blue gradients", "color #4cc9f0 #4361ee 45\nbackground #0b132b\ntext #d7e3fc\nborder #1c2541\nwallpaper #0b132b #1b4965 #5fa8d3 60"),
    ("forest", "green gradients", "color #a7c957 #386641 45\nbackground #101a12\ntext #e6efe0\nborder #2b3a2d\nwallpaper #0f1f14 #2d6a4f #95d5b2 60"),
    ("sunset", "orange to purple", "color #ff9e00 #ff006e 45\nbackground #1a0b1e\ntext #ffe8dc\nborder #3c1a3d\nwallpaper #240046 #9d4edd #ff6d00 75"),
];

const NAMES: &[(&str, &str)] = &[
    ("black", "000000"), ("white", "ffffff"), ("gray", "808080"), ("grey", "808080"), ("red", "e5484d"), ("orange", "ff8b3e"), ("yellow", "ffd60a"),
    ("gold", "ffc94a"), ("green", "46a758"), ("teal", "12a594"), ("cyan", "4cc9f0"), ("blue", "3e63dd"), ("purple", "8e4ec6"), ("pink", "ff5fa2"), ("brown", "a18072"),
];

fn color_of(word: &str) -> Option<String> {
    let w = word.to_lowercase();
    if let Some((_, hex)) = NAMES.iter().find(|(n, _)| *n == w) {
        return Some(format!("#{hex}"));
    }
    let h = w.strip_prefix('#').or_else(|| w.strip_prefix("0x")).unwrap_or(&w);
    if !h.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    match h.len() {
        3 => Some(format!("#{}", h.chars().flat_map(|c| [c, c]).collect::<String>())),
        6 => Some(format!("#{h}")),
        _ => None,
    }
}

/// `#1a1a2e -> #e94560 45`, `1a1a2e e94560`, `red to blue 90deg`: the colors, and the angle.
pub fn gradient(text: &str) -> Option<(Vec<String>, Option<u32>)> {
    let text = text.replace("->", " ").replace(['→', ',', ';'], " ");
    let words: Vec<&str> = text.split_whitespace().filter(|w| !matches!(*w, "to" | "at")).collect();
    let (mut colors, mut angle) = (Vec::new(), None);
    for (i, w) in words.iter().enumerate() {
        let number = w.trim_end_matches("deg").trim_end_matches('°');
        // Three digits at the end can be an angle; as a color they would need a #.
        if i > 0 && i + 1 == words.len() && number.len() <= 3 {
            if let Ok(a) = number.parse::<u32>() {
                if a > 360 {
                    return None;
                }
                angle = Some(a % 360);
                continue;
            }
        }
        colors.push(color_of(w)?);
    }
    (!colors.is_empty() && colors.len() <= 8).then_some((colors, angle))
}

/// Check what somebody typed, and bring it into the form programs read.
fn check(s: &Setting, value: &str, home: &Path) -> Result<String, String> {
    let value = value.trim();
    let blend = |what: &str| -> Result<String, String> {
        match gradient(value) {
            Some((c, None)) if c.len() == 1 => Ok(c[0].clone()),
            Some((c, a)) if c.len() > 1 => Ok(format!("{} {}", c.join(" "), a.unwrap_or(45))),
            _ => Err(format!("{}: '{value}' is not {what}. A color is six digits like ff5577, or a name like gold; two or more make a gradient, with an angle if you like: 1a1a2e e94560 45", s.key)),
        }
    };
    match &s.kind {
        Kind::Color => match gradient(value) {
            Some((c, None)) if c.len() == 1 => Ok(c[0].clone()),
            Some(_) => Err(format!("{} takes one color, not a gradient", s.key)),
            None => Err(format!("{}: '{value}' is not a color. Use six digits like ff5577, or a name like gold", s.key)),
        },
        Kind::Gradient => blend("a color or a gradient"),
        Kind::Picture => {
            let path = match value.strip_prefix("~/") {
                Some(rest) => home.join(rest),
                None => PathBuf::from(value),
            };
            match fs::canonicalize(&path) {
                Ok(p) if p.is_file() => Ok(p.display().to_string()),
                _ if value.contains('/') || value.contains('.') => Err(format!("{}: there is no picture {}", s.key, path.display())),
                _ => blend("a picture, a color or a gradient"),
            }
        }
        Kind::Number(least, most) => match value.parse::<i64>() {
            Ok(n) if (*least..=*most).contains(&n) => Ok(n.to_string()),
            _ => Err(format!("{} takes a number from {least} to {most}, not '{value}'", s.key)),
        },
        Kind::Choice(c) => match c.iter().find(|c| c.eq_ignore_ascii_case(value)) {
            Some(c) => Ok(c.clone()),
            None => Err(format!("{} is one of: {}", s.key, c.join(", "))),
        },
        Kind::Text => {
            if value.is_empty() || value.contains('\n') { Err(format!("{} needs a value", s.key)) } else { Ok(value.to_string()) }
        }
    }
}

pub fn parse(name: &str, text: &str) -> Result<Program, String> {
    let mut p = Program { name: name.to_string(), ..Program::default() };
    for (n, line) in text.lines().enumerate() {
        let bad = |m: &str| format!("settings of {name}, line {}: {m}", n + 1);
        if let Some(l) = line.strip_prefix('|') {
            let f = p.files.last_mut().ok_or_else(|| bad("a file line without a file"))?;
            f.1.push(l.strip_prefix(' ').unwrap_or(l).to_string());
            continue;
        }
        if line.trim().is_empty() || line.starts_with("# ") || line == "#" {
            continue;
        }
        let (word, rest) = line.split_once(' ').ok_or_else(|| bad("too short"))?;
        match word {
            "set" => {
                let mut w = rest.splitn(3, ' ');
                let (Some(key), Some(kind), Some(more)) = (w.next(), w.next(), w.next()) else { return Err(bad("expected: set KEY KIND DEFAULT ABOUT")) };
                // A default with spaces (a gradient) is in quotes.
                let (default, about) = match more.strip_prefix('"').and_then(|m| m.split_once('"')) {
                    Some((d, a)) => (d, a.trim()),
                    None => more.split_once(' ').unwrap_or((more, "")),
                };
                let kind = match kind.split(':').collect::<Vec<_>>()[..] {
                    ["color"] => Kind::Color,
                    ["gradient"] => Kind::Gradient,
                    ["picture"] => Kind::Picture,
                    ["text"] => Kind::Text,
                    ["number", a, b] => Kind::Number(a.parse().map_err(|_| bad("bad number"))?, b.parse().map_err(|_| bad("bad number"))?),
                    ["choice", c] => Kind::Choice(c.split(',').map(String::from).collect()),
                    _ => return Err(bad("unknown kind")),
                };
                p.settings.push(Setting { key: key.into(), kind, default: default.into(), about: about.into() });
            }
            "file" => {
                let path = rest.trim();
                if path.starts_with('/') || path.split('/').any(|c| c == "..") {
                    return Err(bad("a file has to be below the home directory"));
                }
                p.files.push((path.to_string(), Vec::new()));
            }
            _ => return Err(bad("expected set, file or |")),
        }
    }
    Ok(p)
}

pub fn load(root: &Path, name: &str) -> Result<Option<Program>, String> {
    if name.contains('/') || name.starts_with('.') {
        return Ok(None);
    }
    match fs::read_to_string(root.join("usr/share/flint/settings").join(name)) {
        Ok(t) => parse(name, &t).map(Some),
        Err(_) => Ok(None),
    }
}

/// Where the choices for everybody are, who has made none
const SYSTEM: &str = "etc/flint/settings";

/// A theme for everybody on the system at `root`. Returns the programs it changes.
pub fn system_theme(root: &Path, name: &str) -> Result<Vec<String>, String> {
    let home = Home(root.join("root"), root.to_path_buf());
    let theme = home.theme(root, name).ok_or_else(|| format!("there is no theme '{name}'"))?;
    let mut changed = Vec::new();
    for n in programs(root) {
        let Some(p) = load(root, &n)? else { continue };
        let text: String = themed(&p, &theme, &home.0)?.iter().map(|(k, v)| format!("{k} {v}\n")).collect();
        if !text.is_empty() {
            replace(&root.join(SYSTEM).join(&n), &text)?;
            changed.push(n);
        }
    }
    Ok(changed)
}

/// The built-in themes: name and description
pub fn theme_names() -> Vec<(&'static str, &'static str)> {
    THEMES.iter().map(|(n, a, _)| (*n, *a)).collect()
}

/// What a theme sets in one program
fn themed(p: &Program, theme: &BTreeMap<String, String>, home: &Path) -> Result<BTreeMap<String, String>, String> {
    let mut out = BTreeMap::new();
    for s in &p.settings {
        let Some(v) = theme.get(&s.key) else { continue };
        // Where only one color fits, a gradient gives its first.
        let v = match (&s.kind, gradient(v)) {
            (Kind::Color, Some((c, _))) => c[0].clone(),
            _ => v.clone(),
        };
        out.insert(s.key.clone(), check(s, &v, home)?);
    }
    Ok(out)
}

/// Every program with settings
pub fn programs(root: &Path) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(root.join("usr/share/flint/settings")).map(|d| d.flatten().filter_map(|e| e.file_name().into_string().ok()).filter(|n| !n.starts_with('.')).collect()).unwrap_or_default();
    v.sort();
    v
}

/// Whoever runs pkg: their home directory, and the system it is on.
pub struct Home(pub PathBuf, pub PathBuf);

impl Home {
    pub fn find(root: &Path) -> Result<Home, String> {
        std::env::var_os("HOME").filter(|h| !h.is_empty()).map(|h| Home(PathBuf::from(h), root.to_path_buf())).ok_or_else(|| "HOME is not set, so there is no place for your settings".into())
    }
    fn file(&self, program: &str) -> PathBuf {
        self.0.join(".config/flint").join(program)
    }
    /// What was chosen for a program (without the defaults): by this person, else for the whole
    /// system, which flint-install does.
    pub fn chosen(&self, program: &str) -> BTreeMap<String, String> {
        lines(&fs::read_to_string(self.file(program)).or_else(|_| fs::read_to_string(self.1.join(SYSTEM).join(program))).unwrap_or_default())
    }
    pub fn themes(&self, root: &Path) -> Vec<(String, String)> {
        let mut v: Vec<(String, String)> = THEMES.iter().map(|(n, a, _)| (n.to_string(), a.to_string())).collect();
        for d in [root.join("usr/share/flint/themes"), self.0.join(".config/flint/themes")] {
            for e in fs::read_dir(d).into_iter().flatten().flatten() {
                if let Ok(n) = e.file_name().into_string() {
                    if !n.starts_with('.') && !v.iter().any(|(m, _)| *m == n) {
                        v.push((n, e.path().display().to_string()));
                    }
                }
            }
        }
        v
    }
    /// A theme's lines. Somebody's own theme wins over one that came with Flint.
    fn theme(&self, root: &Path, name: &str) -> Option<BTreeMap<String, String>> {
        if name.contains('/') || name.starts_with('.') {
            return None;
        }
        [self.0.join(".config/flint/themes"), root.join("usr/share/flint/themes")]
            .iter()
            .find_map(|d| fs::read_to_string(d.join(name)).ok())
            .or_else(|| THEMES.iter().find(|(n, _, _)| *n == name).map(|(_, _, t)| t.to_string()))
            .map(|t| lines(&t))
    }

    /// "FLINTPIC", width and height (low byte first), then the pixels' red, green and blue
    fn unpack(&self, picture: &str) -> Result<(), String> {
        let pic = crate::picture::read(&fs::read(picture).map_err(|e| e.to_string())?)?;
        let mut out = b"FLINTPIC".to_vec();
        out.extend((pic.width as u32).to_le_bytes());
        out.extend((pic.height as u32).to_le_bytes());
        out.extend(pic.rgb);
        let dir = self.0.join(".cache/flint");
        let e = |e: std::io::Error| e.to_string();
        fs::create_dir_all(&dir).map_err(e)?;
        fs::write(dir.join("wallpaper.new"), out).map_err(e)?;
        fs::rename(dir.join("wallpaper.new"), dir.join("wallpaper")).map_err(e)
    }

    fn write(&self, p: &Program, chosen: &BTreeMap<String, String>) -> Result<(), String> {
        let text: String = chosen.iter().map(|(k, v)| format!("{k} {v}\n")).collect();
        let text = if text.is_empty() { text } else { format!("# Made by: pkg config {} (you can change it by hand, too)\n{text}", p.name) };
        // The picture, unpacked for programs without picture code of their own
        for s in p.settings.iter().filter(|s| s.kind == Kind::Picture) {
            if let Some(v) = chosen.get(&s.key).filter(|v| gradient(v).is_none()) {
                self.unpack(v).map_err(|e| format!("{v}: {e}"))?;
            }
        }
        replace(&self.file(&p.name), &text)?;
        for (path, body) in &p.files {
            let mut out = String::new();
            for l in body {
                out.push_str(&fill(l, p, chosen));
                out.push('\n');
            }
            replace(&self.0.join(path), &out)?;
        }
        notify(&p.name);
        Ok(())
    }
}

fn lines(text: &str) -> BTreeMap<String, String> {
    text.lines().filter(|l| !l.trim_start().starts_with("# ")).filter_map(|l| l.trim().split_once(' ')).map(|(k, v)| (k.to_string(), v.trim().to_string())).collect()
}

/// Write a file in one step. What was there before stays next to it, as FILE.old.
fn replace(path: &Path, text: &str) -> Result<(), String> {
    let e = |e: std::io::Error| format!("{}: {e}", path.display());
    if fs::read_to_string(path).is_ok_and(|t| t == text) {
        return Ok(());
    }
    let dir = path.parent().ok_or("bad path")?;
    fs::create_dir_all(dir).map_err(e)?;
    // Through a link, as people who keep their dotfiles in git have them
    let real = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let with = |ext: &str| real.with_file_name(format!("{}{ext}", real.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned())));
    if real.exists() {
        fs::copy(&real, with(".old")).map_err(e)?;
    }
    fs::write(with(".new"), text).map_err(e)?;
    fs::rename(with(".new"), &real).map_err(e)
}

/// `{gaps}`, and for colors `{color:first}` (a gradient's first), `{color:hex}` (without #) and
/// `{color:hypr}` (as Hyprland writes them).
fn fill(line: &str, p: &Program, chosen: &BTreeMap<String, String>) -> String {
    let mut out = String::new();
    let mut rest = line;
    while let Some(i) = rest.find('{') {
        out.push_str(&rest[..i]);
        let name = rest[i + 1..].split('}').next().unwrap_or("");
        let (key, form) = name.split_once(':').unwrap_or((name, ""));
        let Some(s) = p.settings.iter().find(|s| s.key == key) else {
            out.push('{');
            rest = &rest[i + 1..];
            continue;
        };
        let v = chosen.get(key).unwrap_or(&s.default);
        let colors = || gradient(v).unwrap_or_default();
        out.push_str(&match form {
            "first" => colors().0.first().cloned().unwrap_or_else(|| v.clone()),
            "hex" => colors().0.first().map_or_else(|| v.clone(), |c| c[1..].to_string()),
            "hypr" => {
                let (c, a) = colors();
                let list = c.iter().map(|c| format!("rgba({}ff)", &c[1..])).collect::<Vec<_>>().join(" ");
                if c.len() > 1 { format!("{list} {}deg", a.unwrap_or(45)) } else { list }
            }
            _ => v.clone(),
        });
        rest = &rest[i + 1 + name.len()..];
        rest = rest.strip_prefix('}').unwrap_or(rest);
    }
    out + rest
}

/// Tell the program, where it runs, to read its settings again. SIGURG does nothing to programs that don't expect it.
fn notify(program: &str) {
    for e in fs::read_dir("/proc").into_iter().flatten().flatten() {
        let Some(pid) = e.file_name().to_str().and_then(|n| n.parse::<i32>().ok()) else { continue };
        if fs::read_to_string(e.path().join("comm")).is_ok_and(|c| c.trim_end() == program) {
            // SAFETY: a signal to a process; one that belongs to somebody else is refused.
            unsafe { libc::kill(pid, libc::SIGURG) };
        }
    }
}

fn swatch(value: &str) -> String {
    let Some((colors, _)) = gradient(value).filter(|_| color::stdout()) else { return String::new() };
    let rgb: Vec<[f32; 3]> = colors.iter().map(|c| [1, 3, 5].map(|i| f32::from(u8::from_str_radix(&c[i..i + 2], 16).unwrap_or(0)))).collect();
    let cells = if rgb.len() > 1 { 12 } else { 4 };
    let mut s = String::from("  ");
    for i in 0..cells {
        let at = i as f32 / (cells - 1) as f32 * (rgb.len() - 1) as f32;
        let (a, b) = (rgb[at as usize], rgb[(at as usize + 1).min(rgb.len() - 1)]);
        let c = [0, 1, 2].map(|k| (a[k] + (b[k] - a[k]) * at.fract()) as u8);
        s += &format!("\x1b[48;2;{};{};{}m ", c[0], c[1], c[2]);
    }
    s + "\x1b[0m"
}

fn kind_name(k: &Kind) -> String {
    match k {
        Kind::Color => "color".into(),
        Kind::Gradient => "color or gradient".into(),
        Kind::Picture => "picture, color or gradient".into(),
        Kind::Number(a, b) => format!("{a} to {b}"),
        Kind::Choice(c) => c.join(", "),
        Kind::Text => "text".into(),
    }
}

/// `pkg config PROGRAM`: what can be set, and how it is now.
pub fn show(root: &Path, p: &Program, home: &Home) {
    let chosen = home.chosen(&p.name);
    println!("{} settings (* changed by you):", p.name);
    for s in &p.settings {
        let v = chosen.get(&s.key).unwrap_or(&s.default);
        println!(" {} {:<12} {v}{}", if chosen.contains_key(&s.key) { "*" } else { " " }, s.key, swatch(v));
        println!("   {:<12} {} ({})", "", s.about, kind_name(&s.kind));
    }
    println!("themes: {}", home.themes(root).iter().map(|t| t.0.as_str()).collect::<Vec<_>>().join(", "));
    println!("\n  pkg config {0} install theme ocean\n  pkg config {0} set {1}\n  pkg config {0} reset", p.name, example(p));
}

fn example(p: &Program) -> String {
    let s = p.settings.first();
    match s.map(|s| (&s.key, &s.kind)) {
        Some((k, Kind::Color)) => format!("{k} ff5577"),
        Some((k, Kind::Gradient | Kind::Picture)) => format!("{k} 1a1a2e e94560 45"),
        Some((k, _)) => format!("{k} {}", s.map_or("", |s| &s.default)),
        None => "KEY VALUE".into(),
    }
}

/// What to do instead, when a word was wrong
pub enum Trouble {
    Meant(Vec<String>),
    Error(String),
}

fn wrong(p: &Program, before: &[&str], word: &str, after: &[String], known: &[&str], error: String) -> Trouble {
    match suggest::closest(word, known.iter().copied()) {
        Some(k) => {
            let mut v: Vec<String> = ["config", &p.name].iter().chain(before).map(|s| s.to_string()).collect();
            v.push(k.to_string());
            v.extend_from_slice(after);
            Trouble::Meant(v)
        }
        None => Trouble::Error(error),
    }
}

/// `set KEY VALUE...`, for one program
pub fn set(p: &Program, home: &Home, words: &[String]) -> Result<(), Trouble> {
    let keys: Vec<&str> = p.settings.iter().map(|s| s.key.as_str()).collect();
    let all = || format!("{} has these settings: {}", p.name, keys.join(", "));
    let Some(key) = words.first() else { return Err(Trouble::Error(format!("what should be set? {}", all()))) };
    let Some(s) = p.settings.iter().find(|s| s.key == *key) else {
        // "set 10 gaps"
        if let Some(i) = words.iter().position(|w| keys.contains(&w.as_str())) {
            let mut v = words.to_vec();
            let k = v.remove(i);
            return Err(Trouble::Meant([&["config".into(), p.name.clone(), "set".into(), k][..], &v[..]].concat()));
        }
        return Err(wrong(p, &["set"], key, &words[1..], &keys, format!("{} has no setting '{key}'. {}", p.name, all())));
    };
    let value = words[1..].iter().filter(|w| *w != "=").cloned().collect::<Vec<_>>().join(" ");
    if value.is_empty() {
        let hash = if matches!(s.kind, Kind::Color | Kind::Gradient | Kind::Picture) { ". (A color that starts with # needs quotes, or leave the # out: ff5577)" } else { "" };
        return Err(Trouble::Error(format!("{key} needs a value: {}{hash}", kind_name(&s.kind))));
    }
    let v = check(s, &value, &home.0).map_err(Trouble::Error)?;
    let mut chosen = home.chosen(&p.name);
    chosen.insert(key.clone(), v.clone());
    home.write(p, &chosen).map_err(Trouble::Error)?;
    println!("{} {key}: {v}{}", p.name, swatch(&v));
    Ok(())
}

pub fn install_theme(root: &Path, p: &Program, home: &Home, name: &str) -> Result<(), Trouble> {
    let Some(theme) = home.theme(root, name) else {
        let themes = home.themes(root);
        let names: Vec<&str> = themes.iter().map(|t| t.0.as_str()).collect();
        return Err(wrong(p, &["install", "theme"], name, &[], &names, format!("there is no theme '{name}'. There are: {}", names.join(", "))));
    };
    let mut chosen = home.chosen(&p.name);
    let new = themed(p, &theme, &home.0).map_err(|e| Trouble::Error(format!("theme {name}: {e}")))?;
    let used = new.len();
    chosen.extend(new);
    if used == 0 {
        return Err(Trouble::Error(format!("{} has nothing a theme could change", p.name)));
    }
    home.write(p, &chosen).map_err(Trouble::Error)?;
    println!("{} uses the theme {name} now{}", p.name, theme.get("color").map(|c| swatch(c)).unwrap_or_default());
    Ok(())
}

pub fn reset(p: &Program, home: &Home, key: Option<&String>) -> Result<(), Trouble> {
    let mut chosen = home.chosen(&p.name);
    match key {
        None => chosen.clear(),
        Some(k) if p.settings.iter().any(|s| s.key == *k) => {
            chosen.remove(k);
        }
        Some(k) => {
            let keys: Vec<&str> = p.settings.iter().map(|s| s.key.as_str()).collect();
            return Err(wrong(p, &["reset"], k, &[], &keys, format!("{} has no setting '{k}': {}", p.name, keys.join(", "))));
        }
    }
    home.write(p, &chosen).map_err(Trouble::Error)?;
    println!("{}{} is back to the default (what was there before is in {}.old)", p.name, key.map(|k| format!(" {k}")).unwrap_or_default(), home.file(&p.name).display());
    Ok(())
}

/// One of the two questions `delete` asks. Only a typed Y is a yes.
fn sure(question: &str) -> bool {
    use std::io::{BufRead, Write};
    print!("{question} Type Y to go on: ");
    let _ = std::io::stdout().flush();
    let mut answer = String::new();
    std::io::stdin().lock().read_line(&mut answer).is_ok() && matches!(answer.trim(), "Y" | "y" | "yes" | "Yes" | "YES")
}

/// `pkg config PROGRAM delete`: what somebody chose goes, with the copies `reset` would have kept.
/// The program itself stays.
pub fn delete(p: &Program, home: &Home) -> Result<(), Trouble> {
    let mut files = vec![home.file(&p.name)];
    files.extend(p.files.iter().map(|(f, _)| home.0.join(f)));
    let old = |f: &PathBuf| f.with_file_name(format!("{}.old", f.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned())));
    files = files.iter().flat_map(|f| [f.clone(), old(f)]).filter(|f| f.exists()).collect();
    if files.is_empty() {
        println!("{} has no settings of yours: nothing to delete", p.name);
        return Ok(());
    }
    println!("This deletes your settings for {}:", p.name);
    for f in &files {
        println!("  {}", f.display());
    }
    println!("{} itself stays installed, with its default look.", p.name);
    if !sure("Delete them?") || !sure("Really? They cannot be brought back.") {
        println!("nothing was deleted");
        return Ok(());
    }
    for f in &files {
        fs::remove_file(f).map_err(|e| Trouble::Error(format!("{}: {e}", f.display())))?;
    }
    notify(&p.name);
    println!("your settings for {} are deleted", p.name);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const DWM: &str = "# what dwm knows\nset color gradient #ffc94a What is in focus\nset background color #0b0b0c Behind everything\nset wallpaper picture \"#0b0b0c #3a3d44 90\" The background\nset gaps number:0:200 10 Space between windows\nset bar choice:top,bottom,off top Where the bar is\nfile .config/x/y.conf\n| border = {color:hypr}, {gaps} {nothing}\n| bg {background:hex} {color:first}\n";

    fn home(name: &str) -> Home {
        let d = std::env::temp_dir().join(format!("flint-settings-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        Home(d.clone(), d)
    }
    fn w(s: &str) -> Vec<String> {
        s.split(' ').map(String::from).collect()
    }

    #[test]
    fn colors_and_gradients() {
        let g = |s: &str| gradient(s).map(|(c, a)| (c.join(" "), a));
        assert_eq!(g("#1a1a2e -> #e94560 45"), Some(("#1a1a2e #e94560".into(), Some(45))));
        assert_eq!(g("1a1a2e e94560"), Some(("#1a1a2e #e94560".into(), None)));
        assert_eq!(g("gold to blue 90deg"), Some(("#ffc94a #3e63dd".into(), Some(90))));
        assert_eq!(g("#f57"), Some(("#ff5577".into(), None)));
        assert_eq!(g("123"), Some(("#112233".into(), None)));
        assert_eq!(g("red blue 400"), None);
        assert_eq!(g("nocolor"), None);
        assert_eq!(g(""), None);
        for (_, _, t) in THEMES {
            assert_eq!(lines(t).len(), 5);
            assert!(lines(t).values().all(|v| gradient(v).is_some()));
        }
    }

    #[test]
    fn set_theme_and_reset() {
        let (p, h) = (parse("dwm", DWM).unwrap(), home("set"));
        assert!(set(&p, &h, &w("gaps 14")).is_ok());
        assert!(set(&p, &h, &w("color 1a1a2e e94560")).is_ok());
        assert_eq!(h.chosen("dwm")["color"], "#1a1a2e #e94560 45");
        let y = fs::read_to_string(h.0.join(".config/x/y.conf")).unwrap();
        assert_eq!(y, "border = rgba(1a1a2eff) rgba(e94560ff) 45deg, 14 {nothing}\nbg 0b0b0c #1a1a2e\n");
        assert!(install_theme(Path::new("/nowhere"), &p, &h, "ocean").is_ok());
        assert_eq!(h.chosen("dwm")["background"], "#0b132b");
        assert_eq!(h.chosen("dwm")["gaps"], "14", "a theme leaves the rest alone");
        assert!(reset(&p, &h, Some(&"gaps".into())).is_ok());
        assert!(!h.chosen("dwm").contains_key("gaps"));
        assert!(reset(&p, &h, None).is_ok());
        assert!(h.chosen("dwm").is_empty());
        assert!(fs::read_to_string(h.0.join(".config/flint/dwm.old")).unwrap().contains("ocean") || h.0.join(".config/flint/dwm.old").exists());
        fs::remove_dir_all(&h.0).unwrap();
    }

    #[test]
    fn mistakes() {
        let (p, h) = (parse("dwm", DWM).unwrap(), home("bad"));
        let meant = |r: Result<(), Trouble>| match r {
            Err(Trouble::Meant(v)) => v.join(" "),
            Err(Trouble::Error(e)) => format!("error: {e}"),
            Ok(()) => "ok".into(),
        };
        assert_eq!(meant(set(&p, &h, &w("gasp 10"))), "config dwm set gaps 10");
        assert_eq!(meant(set(&p, &h, &w("colour ff5577"))), "config dwm set color ff5577");
        assert_eq!(meant(set(&p, &h, &w("10 gaps"))), "config dwm set gaps 10");
        assert_eq!(meant(install_theme(Path::new("/nowhere"), &p, &h, "ocaen")), "config dwm install theme ocean");
        assert!(meant(set(&p, &h, &w("color"))).contains("needs quotes"));
        assert!(meant(set(&p, &h, &w("gaps 900"))).contains("0 to 200"));
        assert!(meant(set(&p, &h, &w("background red blue"))).contains("not a gradient"));
        assert!(meant(set(&p, &h, &w("wallpaper ~/none.png"))).contains("no picture"));
        assert!(meant(set(&p, &h, &w("bar middle"))).contains("top, bottom, off"));
        assert!(h.chosen("dwm").is_empty(), "nothing wrong is saved");
        assert!(parse("x", "file /etc/passwd").is_err());
        assert!(parse("x", "file ../x").is_err());
        fs::remove_dir_all(&h.0).unwrap();
    }
}
