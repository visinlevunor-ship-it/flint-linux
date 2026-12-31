//! `flint-setup`: first-boot setup, run as root. Asks for:
//!
//! - your user name (the image's user is `flint`; it is renamed, home directory included),
//! - your password and root's (the image ships both as `flint`),
//! - the computer's name,
//! - the time zone (when the system has zone data in /usr/share/zoneinfo; UTC otherwise),
//! - a Wi-Fi network (through `net wifi connect`).
//!
//! Every question can be skipped with Enter, which keeps what is there. It can be run again
//! at any time. When it finishes it leaves `/var/lib/flint/setup-done`, and the login
//! screen stops suggesting it.

use std::fs;
use std::io::{self, BufRead, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;
use std::process::Command;

use flint_auth::files::set_shadow_hash;
use flint_auth::hash::hash_new;
use flint_core::tty::read_secret;

pub const DONE: &str = "/var/lib/flint/setup-done";
const DEFAULT_USER: &str = "flint";
const ZONEINFO: &str = "/usr/share/zoneinfo";

/// Has first-boot setup been done on this system?
pub fn done() -> bool {
    Path::new(DONE).exists()
}

/// A valid new user name: starts with a lowercase letter or _, then lowercase letters,
/// digits, _ or -, at most 32 characters.
pub fn valid_user_name(n: &str) -> bool {
    let mut c = n.chars();
    matches!(c.next(), Some('a'..='z' | '_')) && n.len() <= 32 && c.all(|c| matches!(c, 'a'..='z' | '0'..='9' | '_' | '-'))
}

/// A valid host name: letters, digits and -, not starting or ending with -, 1 to 63 long.
pub fn valid_host_name(n: &str) -> bool {
    (1..=63).contains(&n.len()) && !n.starts_with('-') && !n.ends_with('-') && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// A zone name such as Europe/Berlin: path components of letters, digits, _, -, +, never
/// `.` or `..`, so it cannot leave the zoneinfo directory.
pub fn valid_zone(z: &str) -> bool {
    !z.is_empty()
        && z.split('/').all(|p| !p.is_empty() && p != "." && p != ".." && p.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '+')))
}

/// Rename user `old` to `new` in /etc/passwd text: the name, and a home of /home/OLD.
pub fn rename_in_passwd(text: &str, old: &str, new: &str) -> String {
    map_lines(text, |f| {
        if f.len() >= 7 && f[0] == old {
            f[0] = new.to_string();
            if f[5] == format!("/home/{old}") {
                f[5] = format!("/home/{new}");
            }
        }
    })
}

/// Rename user `old` to `new` in /etc/group text: the user's own group, and every member
/// list.
pub fn rename_in_group(text: &str, old: &str, new: &str) -> String {
    map_lines(text, |f| {
        if f.len() >= 4 {
            if f[0] == old {
                f[0] = new.to_string();
            }
            let members: Vec<String> = f[3].split(',').map(|m| if m == old { new.to_string() } else { m.to_string() }).collect();
            f[3] = members.join(",");
        }
    })
}

/// Rename user `old` to `new` in /etc/shadow text.
pub fn rename_in_shadow(text: &str, old: &str, new: &str) -> String {
    map_lines(text, |f| {
        if f.len() >= 2 && f[0] == old {
            f[0] = new.to_string();
        }
    })
}

fn map_lines(text: &str, edit: impl Fn(&mut Vec<String>)) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.lines() {
        if line.starts_with('#') || line.trim().is_empty() {
            out.push_str(line);
        } else {
            let mut f: Vec<String> = line.split(':').map(String::from).collect();
            edit(&mut f);
            out.push_str(&f.join(":"));
        }
        out.push('\n');
    }
    out
}

/// Replace a file atomically, with `mode`.
fn write_atomic(path: &str, text: &str, mode: u32) -> io::Result<()> {
    let tmp = format!("{path}.new");
    let _ = fs::remove_file(&tmp);
    let mut f = fs::OpenOptions::new().write(true).create_new(true).mode(mode).open(&tmp)?;
    f.write_all(text.as_bytes())?;
    f.sync_all()?;
    fs::set_permissions(&tmp, fs::Permissions::from_mode(mode))?;
    fs::rename(&tmp, path)
}

fn ask(prompt: &str) -> Option<String> {
    print!("{prompt}");
    let _ = io::stdout().flush();
    let mut line = String::new();
    match io::stdin().lock().read_line(&mut line) {
        Ok(0) | Err(_) => None,
        Ok(_) => Some(line.trim().to_string()),
    }
}

fn yes(prompt: &str) -> bool {
    ask(prompt).is_some_and(|a| matches!(a.to_ascii_lowercase().as_str(), "y" | "yes"))
}

/// Ask for a new password twice. None: skipped (Enter) or input ended.
fn new_password(whose: &str) -> Option<String> {
    loop {
        let p = read_secret(&format!("New password for {whose} (Enter to keep the current one): "))?;
        if p.is_empty() {
            return None;
        }
        if p.chars().count() < 4 {
            println!("Too short: use at least 4 characters.");
            continue;
        }
        let again = read_secret("Type it again: ")?;
        if again == p {
            return Some(p);
        }
        println!("They don't match; try again.");
    }
}

fn set_password(user: &str, password: &str) -> Result<(), String> {
    let hash = hash_new(password).map_err(|e| format!("cannot hash the password: {e}"))?;
    let shadow = fs::read_to_string("/etc/shadow").map_err(|e| format!("/etc/shadow: {e}"))?;
    write_atomic("/etc/shadow", &set_shadow_hash(&shadow, user, &hash), 0o600).map_err(|e| format!("/etc/shadow: {e}"))
}

fn user_exists(name: &str) -> bool {
    fs::read_to_string("/etc/passwd").is_ok_and(|t| t.lines().any(|l| l.split(':').next() == Some(name)))
}

fn rename_user(old: &str, new: &str) -> Result<(), String> {
    let rd = |p: &str| fs::read_to_string(p).map_err(|e| format!("{p}: {e}"));
    let (passwd, group, shadow) = (rd("/etc/passwd")?, rd("/etc/group")?, rd("/etc/shadow")?);
    let (old_home, new_home) = (format!("/home/{old}"), format!("/home/{new}"));
    if Path::new(&new_home).exists() {
        return Err(format!("{new_home} already exists"));
    }
    if Path::new(&old_home).is_dir() {
        fs::rename(&old_home, &new_home).map_err(|e| format!("cannot move {old_home} to {new_home}: {e}"))?;
    }
    write_atomic("/etc/shadow", &rename_in_shadow(&shadow, old, new), 0o600).map_err(|e| format!("/etc/shadow: {e}"))?;
    write_atomic("/etc/group", &rename_in_group(&group, old, new), 0o644).map_err(|e| format!("/etc/group: {e}"))?;
    write_atomic("/etc/passwd", &rename_in_passwd(&passwd, old, new), 0o644).map_err(|e| format!("/etc/passwd: {e}"))
}

fn step_user() -> Result<String, String> {
    if !user_exists(DEFAULT_USER) {
        // Already renamed by an earlier run: find the first ordinary user.
        let passwd = fs::read_to_string("/etc/passwd").unwrap_or_default();
        let name = passwd.lines().map(|l| l.split(':').collect::<Vec<_>>()).find(|f| f.len() >= 3 && f[2] == "1000").map(|f| f[0].to_string());
        return name.ok_or_else(|| "there is no user with uid 1000".to_string());
    }
    loop {
        let Some(name) = ask(&format!("Your user name [{DEFAULT_USER}]: ")) else { return Ok(DEFAULT_USER.into()) };
        if name.is_empty() || name == DEFAULT_USER {
            return Ok(DEFAULT_USER.into());
        }
        if !valid_user_name(&name) {
            println!("Use lowercase letters, digits, _ and -, starting with a letter (at most 32).");
            continue;
        }
        if user_exists(&name) {
            println!("'{name}' already exists.");
            continue;
        }
        rename_user(DEFAULT_USER, &name)?;
        println!("The user is now '{name}' (home: /home/{name}).");
        return Ok(name);
    }
}

fn step_hostname() -> Result<(), String> {
    let current = fs::read_to_string("/etc/hostname").map(|s| s.trim().to_string()).unwrap_or_else(|_| "flint".into());
    loop {
        let Some(name) = ask(&format!("Computer name [{current}]: ")) else { return Ok(()) };
        if name.is_empty() || name == current {
            return Ok(());
        }
        if !valid_host_name(&name) {
            println!("Use letters, digits and - (at most 63).");
            continue;
        }
        write_atomic("/etc/hostname", &format!("{name}\n"), 0o644).map_err(|e| format!("/etc/hostname: {e}"))?;
        write_atomic("/etc/hosts", &format!("127.0.0.1\tlocalhost {name}\n::1\tlocalhost\n"), 0o644).map_err(|e| format!("/etc/hosts: {e}"))?;
        flint_core::sys::set_hostname(&name).map_err(|e| format!("cannot set the host name: {e}"))?;
        return Ok(());
    }
}

/// The zone the user means: a full name, or just its last part ("warsaw", "new york"), in
/// any case. When several fit ("Louisville"), the first in alphabetical order.
pub fn find_zone(dir: &Path, wanted: &str) -> Option<String> {
    let wanted = wanted.trim().replace(' ', "_");
    if !valid_zone(&wanted) {
        return None;
    }
    let mut names = Vec::new();
    let mut todo = vec![String::new()];
    while let Some(sub) = todo.pop() {
        for e in fs::read_dir(dir.join(&sub)).ok()?.flatten() {
            let name = format!("{sub}{}", e.file_name().to_string_lossy());
            if e.path().is_dir() {
                todo.push(name + "/");
            } else {
                names.push(name);
            }
        }
    }
    names.sort();
    let city = |n: &&String| n.rsplit('/').next().is_some_and(|c| c.eq_ignore_ascii_case(&wanted));
    let found = names.iter().find(|n| n.eq_ignore_ascii_case(&wanted)).or_else(|| names.iter().find(city))?;
    fs::read(dir.join(found)).is_ok_and(|d| d.starts_with(b"TZif")).then(|| found.clone())
}

fn step_timezone() -> Result<(), String> {
    if !Path::new(ZONEINFO).is_dir() {
        println!("Time zone: this system has no time zone data ({ZONEINFO}), so the clock shows UTC.");
        return Ok(());
    }
    loop {
        let Some(answer) = ask("Time zone, e.g. Europe/Warsaw, or just a big city [keep]: ") else { return Ok(()) };
        if answer.is_empty() {
            return Ok(());
        }
        let Some(z) = find_zone(Path::new(ZONEINFO), &answer) else {
            println!("No time zone '{answer}'. Try the biggest city in your country or region.");
            continue;
        };
        let path = format!("{ZONEINFO}/{z}");
        let tmp = "/etc/localtime.new";
        let _ = fs::remove_file(tmp);
        std::os::unix::fs::symlink(&path, tmp).and_then(|_| fs::rename(tmp, "/etc/localtime")).map_err(|e| format!("/etc/localtime: {e}"))?;
        println!("Time zone set to {z}.");
        return Ok(());
    }
}

fn step_wifi() {
    if !yes("Set up Wi-Fi now? [y/N]: ") {
        return;
    }
    let _ = Command::new("/bin/net").args(["wifi", "scan"]).status();
    let Some(name) = ask("Network name (Enter to skip): ").filter(|n| !n.is_empty()) else { return };
    // net asks for the password itself, so it never shows up in a process list.
    match Command::new("/bin/net").args(["wifi", "connect", &name]).status() {
        Ok(s) if s.success() => {}
        _ => println!("Wi-Fi was not set up; later, run: net wifi connect \"{name}\""),
    }
}

pub fn main(_args: Vec<String>) -> i32 {
    // SAFETY: plain query.
    if unsafe { libc::geteuid() } != 0 {
        eprintln!("flint-setup: run it as root");
        return 1;
    }
    println!("Flint setup. Press Enter to skip a question and keep what is there.");
    if flint_core::live::is_live() {
        println!("Note: this is a live session, so none of this is kept after a reboot.");
    }
    println!();
    let r = (|| -> Result<(), String> {
        let user = step_user()?;
        if let Some(p) = new_password(&user) {
            set_password(&user, &p)?;
            println!("Password for {user} changed.");
        }
        if let Some(p) = new_password("root") {
            set_password("root", &p)?;
            println!("Password for root changed.");
        }
        step_hostname()?;
        step_timezone()?;
        step_wifi();
        Ok(())
    })();
    match r {
        Ok(()) => {
            let _ = fs::create_dir_all(Path::new(DONE).parent().unwrap_or(Path::new("/")));
            let _ = fs::write(DONE, "");
            println!("\nDone. Run flint-setup again whenever you like.");
            0
        }
        Err(e) => {
            eprintln!("flint-setup: {e}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert!(valid_user_name("anna"));
        assert!(valid_user_name("_svc-1"));
        assert!(!valid_user_name(""));
        assert!(!valid_user_name("Anna"));
        assert!(!valid_user_name("1abc"));
        assert!(!valid_user_name("a:b"));
        assert!(!valid_user_name("../x"));
        assert!(!valid_user_name(&"a".repeat(33)));
        assert!(valid_host_name("thinkbook"));
        assert!(!valid_host_name("-x"));
        assert!(!valid_host_name("a b"));
        assert!(valid_zone("Europe/Berlin"));
        assert!(valid_zone("Etc/GMT+2"));
        assert!(!valid_zone("../../etc/shadow"));
        assert!(!valid_zone("Europe/../x"));
        assert!(!valid_zone("/Europe"));
        assert!(!valid_zone(""));
    }

    #[test]
    fn zones_by_name_or_city() {
        let d = std::env::temp_dir().join(format!("flint-zones-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("Europe")).unwrap();
        fs::create_dir_all(d.join("America/Indiana")).unwrap();
        for z in ["UTC", "Europe/Warsaw", "America/New_York", "America/Indiana/Knox"] {
            fs::write(d.join(z), b"TZif2").unwrap();
        }
        fs::write(d.join("notes"), b"hello").unwrap();
        for (asked, want) in [("Europe/Warsaw", "Europe/Warsaw"), ("warsaw", "Europe/Warsaw"), ("new york", "America/New_York"), ("knox", "America/Indiana/Knox"), ("utc", "UTC")] {
            assert_eq!(find_zone(&d, asked).as_deref(), Some(want), "{asked}");
        }
        for bad in ["", "Europe", "notes", "../UTC", "Atlantis"] {
            assert_eq!(find_zone(&d, bad), None, "{bad:?}");
        }
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn renames() {
        let passwd = "root:x:0:0:root:/root:/bin/sh\nflint:x:1000:1000:Flint User:/home/flint:/bin/sh\nflintx:x:1001:1001::/home/flintx:/bin/sh\n";
        assert_eq!(
            rename_in_passwd(passwd, "flint", "anna"),
            "root:x:0:0:root:/root:/bin/sh\nanna:x:1000:1000:Flint User:/home/anna:/bin/sh\nflintx:x:1001:1001::/home/flintx:/bin/sh\n"
        );
        let group = "root:x:0:\ntty:x:5:flint\nflint:x:1000:\nvideo:x:44:flint,flintx\npower:x:106:flint\n";
        assert_eq!(rename_in_group(group, "flint", "anna"), "root:x:0:\ntty:x:5:anna\nanna:x:1000:\nvideo:x:44:anna,flintx\npower:x:106:anna\n");
        let shadow = "# comment\nroot:H1:::::::\nflint:H2:::::::\n";
        assert_eq!(rename_in_shadow(shadow, "flint", "anna"), "# comment\nroot:H1:::::::\nanna:H2:::::::\n");
    }
}
