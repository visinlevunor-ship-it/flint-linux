//! The desktop flint-install puts on a new system: which window manager, how it looks, which theme.

use std::fs;
use std::path::Path;

use flint_pkg::settings;

/// Window managers: name, what it is like, and its looks (name, what it is like, the packages). The first
/// is what Enter picks. A look with `true` can have a theme.
type Look = (&'static str, &'static str, &'static [&'static str], bool);
const DESKTOPS: &[(&str, &str, &[Look])] = &[(
    "dwm",
    "light and fast: windows side by side, made for the keyboard",
    &[
        ("flint", "gaps, a status bar, colors and wallpaper you can change", &["dwm-1", "st-1"], true),
        ("plain", "exactly as its makers ship it", &["dwm", "st"], false),
    ],
)];

#[derive(Debug, Clone, PartialEq)]
pub struct Choice {
    pub name: &'static str,
    packages: &'static [&'static str],
    theme: Option<String>,
}

/// What was said on the command line
#[derive(Debug, Default)]
pub struct Wish {
    pub desktop: Option<String>,
    pub look: Option<String>,
    pub theme: Option<String>,
}

fn names<'a>(all: impl Iterator<Item = &'a str>) -> String {
    all.collect::<Vec<_>>().join(", ")
}

/// Ask for a number from a list; Enter takes the first.
fn pick(title: &str, all: &[(&str, &str)], ask: &mut dyn FnMut(&str) -> Result<String, String>) -> Result<usize, String> {
    let mut text = format!("\n{title}:\n");
    for (i, (n, about)) in all.iter().enumerate() {
        text += &format!("  {}) {n:<8} {about}{}\n", i + 1, if i == 0 { " (default)" } else { "" });
    }
    loop {
        let a = ask(&format!("{text}{title} (number, Enter for {}): ", all[0].0))?;
        if a.is_empty() {
            return Ok(0);
        }
        let by_name = all.iter().position(|(n, _)| n.eq_ignore_ascii_case(&a));
        match by_name.or_else(|| a.parse::<usize>().ok().filter(|n| (1..=all.len()).contains(n)).map(|n| n - 1)) {
            Some(i) => return Ok(i),
            None => text = format!("'{a}' is not in the list.\n"),
        }
    }
}

/// Settle on a desktop: from the wish where it says something, else by asking; without anybody to ask
/// (`quiet`) it is the first of each.
pub fn choose(wish: &Wish, quiet: bool, ask: &mut dyn FnMut(&str) -> Result<String, String>) -> Result<Option<Choice>, String> {
    let desktop = match wish.desktop.as_deref() {
        Some("none") => return Ok(None),
        Some(n) => DESKTOPS.iter().find(|d| d.0 == n).ok_or_else(|| format!("--desktop {n}: there are {}, none", names(DESKTOPS.iter().map(|d| d.0))))?,
        None if quiet => &DESKTOPS[0],
        None => {
            let mut all: Vec<(&str, &str)> = DESKTOPS.iter().map(|d| (d.0, d.1)).collect();
            all.push(("none", "just the terminal"));
            match pick("Desktop", &all, ask)? {
                i if i == DESKTOPS.len() => return Ok(None),
                i => &DESKTOPS[i],
            }
        }
    };
    let looks = desktop.2;
    let look = match wish.look.as_deref() {
        Some(n) => looks.iter().find(|l| l.0 == n).ok_or_else(|| format!("--look {n}: {} has {}", desktop.0, names(looks.iter().map(|l| l.0))))?,
        None if quiet => &looks[0],
        None => &looks[pick("Look", &looks.iter().map(|l| (l.0, l.1)).collect::<Vec<_>>(), ask)?],
    };
    let themes = settings::theme_names();
    let theme = match wish.theme.as_deref() {
        Some(_) if !look.3 => return Err(format!("the {} look has no themes", look.0)),
        Some(n) => Some(themes.iter().find(|t| t.0 == n).ok_or_else(|| format!("--theme {n}: there are {}", names(themes.iter().map(|t| t.0))))?.0),
        None if !look.3 => None,
        None if quiet => Some(themes[0].0),
        None => Some(themes[pick("Theme", &themes, ask)?].0),
    };
    Ok(Some(Choice { name: desktop.0, packages: look.2, theme: theme.map(String::from) }))
}

/// A file, or a directory with files
fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
    if !from.is_dir() {
        return fs::copy(from, to).map(|_| ());
    }
    fs::create_dir_all(to)?;
    for f in fs::read_dir(from)?.flatten().filter(|f| f.path().is_file()) {
        fs::copy(f.path(), to.join(f.file_name()))?;
    }
    Ok(())
}

/// The desktop's packages on the image (image/fetch-packages.sh)
const ON_IMAGE: &str = "/boot/FLINT/PACKAGES";

/// Put the desktop on the new system, whose changed files are at `upper`. The packages come from the
/// image and the repositories this system knows, whichever has the newer one. An error leaves an installation without a desktop, which works.
pub fn install(c: &Choice, upper: &Path) -> Result<(), String> {
    // pkg reads the repositories and the keys it trusts from the system it installs on. There they are
    // in the base system, below `upper`: lend it copies, and take them away again, so that they never
    // hide the ones of a later base system.
    let e = |e: std::io::Error| e.to_string();
    let flint = upper.join("etc/flint");
    fs::create_dir_all(&flint).map_err(e)?;
    let mut lent = Vec::new();
    for what in ["pkg.conf", "keys"] {
        let to = flint.join(what);
        if !to.exists() {
            lent.push(to.clone());
            copy(&Path::new("/etc/flint").join(what), &to).map_err(e)?;
        }
    }
    let root = upper.display().to_string();
    let mut argv = vec!["pkg", "--root", &root];
    if Path::new(ON_IMAGE).join("INDEX").is_file() {
        argv.extend(["--repo", ON_IMAGE]);
    }
    argv.push("install");
    let argv: Vec<String> = argv.iter().chain(c.packages).map(|s| s.to_string()).collect();
    let status = flint_pkg::main(argv);
    for l in lent {
        let _ = if l.is_dir() { fs::remove_dir_all(&l) } else { fs::remove_file(&l) };
    }
    if status != 0 {
        return Err("its packages could not be installed".into());
    }
    if let Some(t) = &c.theme {
        settings::system_theme(upper, t)?;
    }
    // /etc/profile starts it on the first screen
    fs::write(flint.join("desktop"), format!("{}\n", c.name)).map_err(e)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answers(list: &[&str]) -> impl FnMut(&str) -> Result<String, String> {
        let mut left: Vec<String> = list.iter().rev().map(|s| s.to_string()).collect();
        move |_| left.pop().ok_or_else(|| "asked too often".into())
    }

    #[test]
    fn asking() {
        let c = |a: &[&str]| choose(&Wish::default(), false, &mut answers(a));
        let theme = |c: Result<Option<Choice>, String>| c.unwrap().unwrap().theme;
        assert_eq!(theme(c(&["", "", ""])).as_deref(), Some("flint"));
        assert_eq!(theme(c(&["1", "1", "ocean"])).as_deref(), Some("ocean"));
        assert_eq!(theme(c(&["dwm", "9", "x", "flint", "2"])).as_deref(), Some("light"), "asks again");
        assert_eq!(c(&["2"]), Ok(None));
        let plain = c(&["", "2"]).unwrap().unwrap();
        assert_eq!((plain.packages, plain.theme), (&["dwm", "st"][..], None));
    }

    #[test]
    fn options_need_no_questions() {
        let w = |d: Option<&str>, l: Option<&str>, t: Option<&str>| Wish { desktop: d.map(String::from), look: l.map(String::from), theme: t.map(String::from) };
        let mut never = |_: &str| -> Result<String, String> { panic!("asked") };
        assert_eq!(choose(&w(Some("none"), None, None), false, &mut never), Ok(None));
        assert_eq!(choose(&w(None, None, None), true, &mut never).unwrap().unwrap().packages, ["dwm-1", "st-1"]);
        assert_eq!(choose(&w(Some("dwm"), Some("flint"), Some("forest")), false, &mut never).unwrap().unwrap().theme.as_deref(), Some("forest"));
        assert!(choose(&w(Some("kde"), None, None), false, &mut never).is_err());
        assert!(choose(&w(None, Some("plain"), Some("ocean")), true, &mut never).is_err());
    }
}
