//! `xdg-open FILE-OR-URL`: open something with the right program.
//!
//! What it is decides the kind: `url` (http, https), `dir`, `image`, `pdf`, `video`,
//! `audio`, `text`, or `other`. For each kind the first program that is installed wins,
//! from `~/.config/flint/open`, then `/etc/flint/open`, then the built-in list below. Those
//! files have one `KIND PROGRAM` line per choice, for example `image imv`.
//!
//! The program is started in its own session and xdg-open returns at once, as the real one
//! does.

use std::fs;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const DEFAULTS: &[(&str, &[&str])] = &[
    ("url", &["firefox", "weep"]),
    ("dir", &["puddle"]),
    ("image", &["bleary", "imv", "firefox"]),
    ("pdf", &["zathura", "firefox"]),
    ("video", &["mpv"]),
    ("audio", &["mpv"]),
    ("text", &["tearminal -e nvim", "st -e nvim", "tearminal -e nano"]),
    ("other", &["puddle"]),
];

/// The kind of `target`; `is_dir` says whether it names a directory.
pub fn kind_of(target: &str, is_dir: bool) -> &'static str {
    let lower = target.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return "url";
    }
    if is_dir {
        return "dir";
    }
    let ext = Path::new(&lower).extension().and_then(|e| e.to_str()).unwrap_or("");
    match ext {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "svg" | "ico" | "tif" | "tiff" => "image",
        "pdf" | "epub" | "djvu" => "pdf",
        "mp4" | "mkv" | "webm" | "mov" | "avi" | "m4v" => "video",
        "mp3" | "flac" | "ogg" | "opus" | "wav" | "m4a" => "audio",
        "txt" | "md" | "rs" | "c" | "h" | "py" | "sh" | "toml" | "json" | "conf" | "cfg" | "log" | "ini" | "yaml" | "yml" => "text",
        _ => "other",
    }
}

/// The choices for `kind` in a config text, in order.
pub fn choices(config: &str, kind: &str) -> Vec<String> {
    config
        .lines()
        .map(|l| l.split('#').next().unwrap_or("").trim())
        .filter_map(|l| l.split_once(char::is_whitespace))
        .filter(|(k, _)| *k == kind)
        .map(|(_, p)| p.trim().to_string())
        .filter(|p| !p.is_empty())
        .collect()
}

fn on_path(prog: &str) -> Option<PathBuf> {
    if prog.contains('/') {
        return Path::new(prog).is_file().then(|| PathBuf::from(prog));
    }
    let path = std::env::var("PATH").unwrap_or_else(|_| "/usr/local/bin:/usr/bin:/bin".into());
    path.split(':').map(|d| Path::new(d).join(prog)).find(|p| p.is_file())
}

pub fn main(args: Vec<String>) -> i32 {
    let [_, target] = args.as_slice() else {
        eprintln!("usage: xdg-open FILE-OR-URL");
        return 2;
    };
    // file:// URLs are paths
    let target = target.strip_prefix("file://").unwrap_or(target).to_string();
    let kind = kind_of(&target, Path::new(&target).is_dir());
    let home = std::env::var("HOME").unwrap_or_default();
    let mut list = choices(&fs::read_to_string(format!("{home}/.config/flint/open")).unwrap_or_default(), kind);
    list.extend(choices(&fs::read_to_string("/etc/flint/open").unwrap_or_default(), kind));
    list.extend(DEFAULTS.iter().filter(|(k, _)| *k == kind).flat_map(|(_, v)| v.iter().map(|s| s.to_string())));
    for choice in list {
        let words: Vec<&str> = choice.split_whitespace().collect();
        let Some(prog) = words.first().and_then(|p| on_path(p)) else { continue };
        let r = Command::new(prog)
            .args(&words[1..])
            .arg(&target)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn();
        match r {
            Ok(_) => return 0,
            Err(e) => eprintln!("xdg-open: {}: {e}", words[0]),
        }
    }
    eprintln!("xdg-open: nothing installed opens {kind} ({target}); set one in ~/.config/flint/open, e.g. '{kind} PROGRAM'");
    3
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds() {
        assert_eq!(kind_of("https://flint.dev", false), "url");
        assert_eq!(kind_of("HTTP://x", false), "url");
        assert_eq!(kind_of("/home/a", true), "dir");
        assert_eq!(kind_of("/x/Photo.JPG", false), "image");
        assert_eq!(kind_of("a.pdf", false), "pdf");
        assert_eq!(kind_of("a.mkv", false), "video");
        assert_eq!(kind_of("notes.md", false), "text");
        assert_eq!(kind_of("archive.zip", false), "other");
    }

    #[test]
    fn config_choices() {
        let c = "# mine\nimage imv\nurl  weep --private\nimage bleary # fallback\nbad\n";
        assert_eq!(choices(c, "image"), vec!["imv", "bleary"]);
        assert_eq!(choices(c, "url"), vec!["weep --private"]);
        assert!(choices(c, "pdf").is_empty());
    }
}
