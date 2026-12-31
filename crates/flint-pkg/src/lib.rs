//! pkg: Flint's package manager.

mod control;
mod db;
mod kernels;
mod ops;
mod pack;
mod paths;
pub mod picture;
mod remote;
mod resolve;
pub mod settings;
mod suggest;
mod tar;
mod version;

/// Make one directory tree an exact copy of another (used for the boot partition).
pub use kernels::sync_tree;
/// Bring the boot partition in line with the installed kernel packages.
pub use kernels::sync as sync_kernels;

use std::fs;
use std::path::{Path, PathBuf};

use flint_core::color::{self, paint};

use control::{IndexEntry, THIS_ARCH};
use db::{Db, Installed};
use ops::{install_step, remove_pkg, verify, Ctx, Lock};
use remote::RepoSpec;
use resolve::{autoremovable, load_repos, plan_install, plan_remove, plan_upgrade, Repo, Request, Source};
use version::{compare, Constraint};

const USAGE: &str = "usage: pkg [--root DIR] [--repo DIR-OR-URL]... [-n|--dry-run] [-f|--force] COMMAND [ARGS]

  update              download and verify the package lists of remote repositories
  install PKG...      install packages (names, name>=1.0, or .fpk files) with their dependencies
  remove PKG...       remove packages (refuses if others need them, unless --force)
  upgrade [PKG...]    upgrade to the newest repository versions
  autoremove          remove dependencies nothing needs any more
  list                installed packages
  info PKG            details of an installed or available package
  files PKG           files of an installed package
  owns PATH           which package owns a file
  search TERM         search names and descriptions
  verify [PKG...]     compare installed files with their recorded checksums
  repos               show the configured repositories
  build SRC [OUT]     build NAME-VERSION.fpk from SRC/control and SRC/files
  index DIR           write DIR/INDEX for the packages in DIR
  kernels             list kernels; kernels install|remove|default FLAVOR (zen, lts, ...)
  config [PROGRAM]    list configurations and settings (try: pkg config dwm)
    config install NAME                   use another configuration of a program
    config PROGRAM install theme NAME     change its colors and wallpaper together
    config PROGRAM set KEY VALUE          one setting: gaps 10, color ff5577, or two
                                          colors for a gradient: color 1a1a2e e94560 45
    config PROGRAM reset [KEY]            back to the default
    config PROGRAM delete                 delete your settings (asks twice)
                                          (PROGRAM can be: all)
  key new NAME [DIR]  make a signing key pair: DIR/NAME.key (secret) and DIR/NAME.pub
  sign DIR KEYFILE    sign DIR/INDEX, writing DIR/INDEX.sig

--root installs into another directory tree. Repositories come from --repo and from
ROOT/etc/flint/pkg.conf (lines: repo /path/to/dir, or repo https://host/path).
A remote repository's INDEX must be signed by a key in ROOT/etc/flint/keys/*.pub;
packages are checked against the SHA-256 in that signed INDEX.";

#[derive(Clone)]
struct Opts {
    root: PathBuf,
    repos: Vec<RepoSpec>,
    force: bool,
    dry_run: bool,
}

/// Entry point; `args[0]` is the name the program was started as.
pub fn main(args: Vec<String>) -> i32 {
    match run(args) {
        Ok(code) => code,
        Err(msg) => {
            eprintln!("{}", paint(color::stderr(), color::RED, &format!("pkg: {msg}")));
            1
        }
    }
}

fn warn(msg: &str) {
    eprintln!("{}", paint(color::stderr(), color::YELLOW, &format!("pkg: warning: {msg}")));
}

fn repo_specs(o: &Opts) -> Result<Vec<RepoSpec>, String> {
    let mut specs = o.repos.clone();
    let conf = o.root.join("etc/flint/pkg.conf");
    match fs::read_to_string(&conf) {
        Ok(t) => specs.extend(remote::parse_conf(&t)?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("{}: {e}", conf.display())),
    }
    Ok(specs)
}

fn remotes(o: &Opts) -> Result<Vec<String>, String> {
    Ok(repo_specs(o)?.into_iter().filter_map(|s| if let RepoSpec::Remote(u) = s { Some(u) } else { None }).collect())
}

fn update_one(o: &Opts, url: &str) -> Result<(), String> {
    let u = remote::update(&o.root, url)?;
    println!("{url}: {} package(s), signed by {}{}", u.packages, u.key, if u.changed { "" } else { " (unchanged)" });
    Ok(())
}

/// Refresh remote package lists: all of them when `all` (before installing or upgrading,
/// so the newest versions are seen), otherwise only the ones never fetched. A refresh that
/// fails is a warning: the last verified list is used, or the repository is skipped.
fn refresh(o: &Opts, all: bool) -> Result<(), String> {
    for url in remotes(o)? {
        let have = remote::cache_dir(&o.root, &url).join("INDEX").is_file();
        if have && !all {
            continue;
        }
        if let Err(e) = update_one(o, &url) {
            if have {
                warn(&format!("{e}; using the package list from the last update"));
            } else {
                warn(&format!("{e}; skipping this repository"));
            }
        }
    }
    Ok(())
}

fn repos(o: &Opts) -> Result<Vec<Repo>, String> {
    load_repos(&o.root, &repo_specs(o)?)
}

fn sync() {
    // SAFETY: sync(2) has no preconditions.
    unsafe { libc::sync() };
}

fn describe_step(s: &resolve::Step) -> String {
    match &s.from {
        Some(f) => format!("{} {} (upgrade from {f})", s.control.name, s.control.version),
        None => format!("{} {}", s.control.name, s.control.version),
    }
}

fn run_steps(o: &Opts, plan: resolve::Plan) -> Result<(), String> {
    for n in &plan.notes {
        println!("{n}");
    }
    if plan.steps.is_empty() {
        println!("nothing to do");
        return Ok(());
    }
    println!("will install: {}", plan.steps.iter().map(describe_step).collect::<Vec<_>>().join(", "));
    if o.dry_run {
        println!("dry run: nothing was changed");
        return Ok(());
    }
    // Download everything first, so a broken connection never leaves a half-done upgrade.
    for step in &plan.steps {
        if let Source::Repo { path, url: Some(url), size, sha256 } = &step.source {
            remote::fetch_package(url, path, *size, sha256)?;
        }
    }
    let mut ctx = Ctx { root: o.root.clone(), force: o.force, db: Db::open(&o.root), later: Default::default() };
    let mut notes = Vec::new();
    for (n, step) in plan.steps.iter().enumerate() {
        ctx.later = plan.steps[n + 1..].iter().filter(|s| s.from.is_some()).map(|s| s.control.name.clone()).collect();
        let old = ctx.db.load(&step.control.name)?;
        println!("{} {} {}", if old.is_some() { "upgrading" } else { "installing" }, paint(color::stdout(), color::BOLD, &step.control.name), step.control.version);
        install_step(&ctx, step, old.as_ref(), &mut notes).map_err(|e| format!("while installing {}: {e}", step.control.name))?;
    }
    sync();
    for n in notes {
        println!("note: {n}");
    }
    println!("{}", paint(color::stdout(), color::GREEN, &format!("{} package(s) installed", plan.steps.len())));
    Ok(())
}

fn do_remove(o: &Opts, names: &[String], installed: &[Installed]) -> Result<(), String> {
    let order = plan_remove(names, installed, o.force)?;
    if o.dry_run {
        println!("will remove: {}", order.join(", "));
        println!("dry run: nothing was changed");
        return Ok(());
    }
    let ctx = Ctx { root: o.root.clone(), force: o.force, db: Db::open(&o.root), later: Default::default() };
    let mut notes = Vec::new();
    for n in &order {
        println!("removing {n}");
        remove_pkg(&ctx, n, &mut notes)?;
    }
    sync();
    for n in notes {
        println!("note: {n}");
    }
    Ok(())
}

fn newest_available(o: &Opts, name: &str) -> Option<IndexEntry> {
    let _ = refresh(o, false);
    let mut best: Option<IndexEntry> = None;
    for r in repos(o).ok()? {
        for e in r.entries {
            if e.control.name == name && best.as_ref().map_or(true, |b| compare(&e.control.version, &b.control.version).is_gt()) {
                best = Some(e);
            }
        }
    }
    best
}

fn run(argv: Vec<String>) -> Result<i32, String> {
    let args: Vec<String> = argv.into_iter().skip(1).collect();
    let mut o = Opts { root: PathBuf::from("/"), repos: Vec::new(), force: false, dry_run: false };
    let mut i = 0;
    while i < args.len() && args[i].starts_with('-') {
        match args[i].as_str() {
            "--root" => {
                o.root = PathBuf::from(args.get(i + 1).ok_or("--root needs a directory")?);
                i += 1;
            }
            "--repo" => {
                o.repos.push(remote::spec(args.get(i + 1).ok_or("--repo needs a directory or URL")?)?);
                i += 1;
            }
            "-n" | "--dry-run" => o.dry_run = true,
            "-f" | "--force" => o.force = true,
            "-h" | "--help" => {
                println!("{USAGE}");
                return Ok(0);
            }
            "--version" => {
                println!("pkg ({})", flint_core::version::Long);
                return Ok(0);
            }
            other => return Err(format!("unknown option {other}\n{USAGE}")),
        }
        i += 1;
    }
    let Some(cmd) = args.get(i).map(String::as_str) else {
        eprintln!("{USAGE}");
        return Ok(2);
    };
    if !suggest::COMMANDS.contains(&cmd) && cmd != "del" {
        eprintln!("pkg: unknown command '{cmd}'");
        let Some(meant) = suggest::command(&args[i..]) else {
            eprintln!("See: pkg help");
            return Ok(2);
        };
        if !suggest::ask(&meant) {
            return Ok(2);
        }
        return run([&["pkg".to_string()][..], &args[..i], &meant[..]].concat());
    }
    let rest = &args[i + 1..];
    if let Some(bad) = rest.iter().find(|a| a.starts_with('-') && a.len() > 1 && *a != "->") {
        return Err(format!("options go before the command: '{bad}'"));
    }
    let db = Db::open(&o.root);
    // "kernels" only reads, or calls run() again for the change it makes.
    let changes = matches!(cmd, "install" | "upgrade" | "remove" | "del" | "autoremove" | "update");
    let touches_packages = matches!(cmd, "install" | "upgrade" | "remove" | "del" | "autoremove");
    if changes && !o.dry_run && !o.root.is_dir() {
        return Err(format!("install root {} is not a directory", o.root.display()));
    }
    let lock = if changes && !o.dry_run { Some(Lock::acquire(&o.root)?) } else { None };
    let status = command(&o, cmd, rest, &db)?;
    drop(lock);
    if touches_packages && !o.dry_run {
        // Kernel packages also live on the boot partition, with a boot menu entry each.
        kernels::sync(&o.root)?;
    }
    Ok(status)
}

fn kernels_cmd(o: &Opts, rest: &[String], db: &Db) -> Result<i32, String> {
    let again = |args: &[&str]| -> Result<i32, String> {
        let mut argv = vec!["pkg".to_string(), "--root".to_string(), o.root.display().to_string()];
        for r in &o.repos {
            argv.push("--repo".into());
            argv.push(r.to_string());
        }
        if o.dry_run {
            argv.push("-n".into());
        }
        argv.extend(args.iter().map(|s| s.to_string()));
        run(argv)
    };
    match (rest.first().map(String::as_str), rest.get(1)) {
        (None | Some("list"), None) => {
            let _ = refresh(o, false);
            let installed = kernels::installed(&o.root);
            let running = kernels::running_release();
            let mark = |f: &str| {
                let mut m = Vec::new();
                if kernels::chosen_default(&o.root) == f {
                    m.push("default");
                }
                let rel = if f == kernels::BUILTIN { None } else { kernels::release(&o.root, f) };
                if rel.as_deref() == Some(running.as_str()) || (f == kernels::BUILTIN && !installed.iter().any(|i| kernels::release(&o.root, i).as_deref() == Some(running.as_str()))) {
                    m.push("running");
                }
                if m.is_empty() { String::new() } else { format!(" ({})", m.join(", ")) }
            };
            println!("installed:");
            println!("  {:<10} the kernel Flint came with{}", kernels::BUILTIN, mark(kernels::BUILTIN));
            for f in &installed {
                println!("  {:<10} {}{}", f, kernels::release(&o.root, f).unwrap_or_default(), mark(f));
            }
            let mut available: Vec<(String, String, String)> = Vec::new();
            for r in repos(o).unwrap_or_default() {
                for e in r.entries {
                    if let Some(f) = kernels::flavor_of(&e.control.name) {
                        if !installed.iter().any(|i| i == f) && !available.iter().any(|(a, _, _)| a == f) {
                            available.push((f.to_string(), e.control.version.clone(), e.control.description.clone()));
                        }
                    }
                }
            }
            available.sort();
            if !available.is_empty() {
                println!("available (pkg kernels install NAME):");
                for (f, v, d) in available {
                    println!("  {f:<10} {v:<14} {d}");
                }
            }
            Ok(0)
        }
        (Some("install"), Some(f)) => {
            let status = again(&["install", &kernels::package_name(f)])?;
            if status == 0 && !o.dry_run {
                println!("The boot menu now has \"Flint Linux ({f} kernel)\". To start it by default: pkg kernels default {f}");
            }
            Ok(status)
        }
        (Some("remove"), Some(f)) => {
            if f == kernels::BUILTIN {
                return Err("the generic kernel came with Flint and stays".into());
            }
            if db.load(&kernels::package_name(f))?.is_none() {
                return Err(format!("the {f} kernel is not installed"));
            }
            again(&["remove", &kernels::package_name(f)])
        }
        (Some("default"), Some(f)) => {
            if f != kernels::BUILTIN && !kernels::installed(&o.root).contains(f) {
                return Err(format!("the {f} kernel is not installed (pkg kernels install {f})"));
            }
            kernels::set_default(&o.root, f).map_err(|e| e.to_string())?;
            kernels::sync(&o.root)?;
            println!("{f} starts by default from the next boot");
            Ok(0)
        }
        _ => Err("usage: pkg kernels [list]
       pkg kernels install|remove|default FLAVOR".into()),
    }
}

/// Configurations: packages with `config-of: PROGRAM`, of which one per program is installed.
fn config_cmd(o: &Opts, rest: &[String], db: &Db) -> Result<i32, String> {
    let again = |args: &[&str]| -> Result<i32, String> {
        let mut argv = vec!["pkg".to_string(), "--root".to_string(), o.root.display().to_string()];
        for r in &o.repos {
            argv.push("--repo".into());
            argv.push(r.to_string());
        }
        if o.dry_run {
            argv.push("-n".into());
        }
        argv.extend(args.iter().map(|s| s.to_string()));
        run(argv)
    };
    let installed: Vec<control::Control> = db.all()?.into_iter().map(|i| i.control).filter(|c| c.config_of.is_some()).collect();
    let available = |o: &Opts| -> Vec<control::Control> {
        let mut all: Vec<control::Control> =
            repos(o).unwrap_or_default().into_iter().flat_map(|r| r.entries.into_iter().map(|e| e.control)).filter(|c| c.config_of.is_some()).collect();
        // newest version of each
        all.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| compare(&b.version, &a.version)));
        all.dedup_by(|a, b| a.name == b.name);
        all
    };
    let usage = "usage: pkg config [PROGRAM]
       pkg config install NAME
       pkg config remove NAME
       pkg config PROGRAM install theme NAME
       pkg config PROGRAM set KEY VALUE
       pkg config PROGRAM reset [KEY]
       pkg config PROGRAM delete";
    if let Some(status) = settings_cmd(o, rest, &installed)? {
        return match status {
            Next::Done => Ok(0),
            Next::Declined => Ok(2),
            Next::Run(words) => again(&words.iter().map(String::as_str).collect::<Vec<_>>()),
        };
    }
    match (rest.first().map(String::as_str), rest.get(1).map(String::as_str), rest.len()) {
        (None, _, _) | (Some("list"), _, 1 | 2) => config_list(o, &installed, available(o), rest.get(1).map(String::as_str)),
        (Some("install"), Some(name), 2) => {
            let _ = refresh(o, false);
            let Some(new) = available(o).into_iter().find(|c| c.name == name) else {
                return Err(format!("no configuration named {name} (see: pkg config)"));
            };
            let prog = new.config_of.clone().unwrap_or_default();
            let old: Vec<&str> = installed
                .iter()
                .filter(|c| c.config_of.as_deref() == Some(prog.as_str()) && c.name != name)
                .map(|c| c.name.as_str())
                .collect();
            if old.is_empty() && installed.iter().any(|c| c.name == name) {
                println!("{prog} uses {name} already");
                return Ok(0);
            }
            // one configuration per program: the old one goes first (they share files)
            if !old.is_empty() {
                let status = again(&[&["remove"][..], &old[..]].concat())?;
                if status != 0 {
                    return Ok(status);
                }
            }
            let status = again(&["install", name])?;
            if status != 0 && !old.is_empty() && !o.dry_run {
                eprintln!("pkg: installing {name} failed; putting back {}", old.join(", "));
                again(&[&["install"][..], &old[..]].concat())?;
                return Ok(status);
            }
            if status == 0 && !o.dry_run {
                println!("{prog} now uses {name}");
            }
            Ok(status)
        }
        (Some("remove"), Some(name), 2) => {
            if !installed.iter().any(|c| c.name == name) {
                return Err(format!("{name} is not an installed configuration"));
            }
            again(&["remove", name])
        }
        (Some(prog), None, 1) if prog != "install" && prog != "remove" => {
            let found = settings::load(&o.root, prog)?;
            let all = available(o);
            // A program can have settings without having several configurations.
            let several = found.is_none() || all.iter().chain(&installed).any(|c| c.config_of.as_deref() == Some(prog));
            let status = if several { config_list(o, &installed, all, Some(prog))? } else { 0 };
            if let Some(p) = found {
                if several {
                    println!();
                }
                settings::show(&o.root, &p, &settings::Home::find(&o.root)?);
                return Ok(0);
            }
            Ok(status)
        }
        _ => Err(usage.into()),
    }
}

enum Next {
    Done,
    Declined,
    Run(Vec<String>),
}

/// The part of `pkg config` that changes settings: `PROGRAM set|install theme|reset|delete ...`. None if the
/// words are not about that.
fn settings_cmd(o: &Opts, words: &[String], installed: &[control::Control]) -> Result<Option<Next>, String> {
    use settings::Trouble;
    const VERBS: [&str; 4] = ["set", "install", "reset", "delete"];
    let programs = settings::programs(&o.root);
    let known = |w: &str| w == "all" || programs.iter().any(|p| p == w) || installed.iter().any(|c| c.config_of.as_deref() == Some(w));
    let meant = |v: Vec<String>| -> Result<Option<Next>, String> { Ok(Some(if suggest::ask(&v) { Next::Run(v) } else { Next::Declined })) };
    let line = |parts: &[&[String]]| [&["config".to_string()][..], &parts.concat()].concat();
    let (Some(first), more) = (words.first(), words.get(1..).unwrap_or(&[])) else { return Ok(None) };
    if matches!(first.as_str(), "list" | "install" | "remove") && more.len() <= 1 {
        return Ok(None); // configurations, below
    }
    if !known(first) {
        // "set dwm gaps 10"
        if let Some(i) = more.iter().take(3).position(|w| known(w)) {
            let mut v = words.to_vec();
            let p = v.remove(i + 1);
            return meant(line(&[&[p], &v]));
        }
        let names: Vec<&str> = programs.iter().map(String::as_str).chain(["all"]).collect();
        if let Some(p) = suggest::closest(first, names.iter().copied()) {
            return meant(line(&[&[p.to_string()], more]));
        }
        if more.is_empty() {
            return Ok(None);
        }
        return Err(if programs.is_empty() {
            "no installed program has settings yet. See what there is: pkg config".into()
        } else {
            format!("{first} has no settings. These programs do: {}", programs.join(", "))
        });
    }
    let Some(verb) = more.first().map(String::as_str) else {
        if first == "all" {
            return Err("pkg config all goes with: install theme NAME, set KEY VALUE, reset, delete".into());
        }
        return Ok(None); // the overview
    };
    let args = &more[1..];
    let loaded: Vec<settings::Program> = if first == "all" {
        programs.iter().filter_map(|p| settings::load(&o.root, p).transpose()).collect::<Result<_, _>>()?
    } else {
        settings::load(&o.root, first)?.into_iter().collect()
    };
    // `dwm install dwm-1`: a configuration, not a theme
    if verb == "install" && args.first().is_some_and(|a| a != "theme") && args.len() == 1 {
        let home = settings::Home::find(&o.root)?;
        if home.themes(&o.root).iter().any(|t| t.0 == args[0]) {
            return meant(line(&[&[first.clone(), "install".into(), "theme".into()], args]));
        }
        return Ok(Some(Next::Run(line(&[&["install".to_string()], args]))));
    }
    if loaded.is_empty() {
        return Err(format!("this configuration of {first} has no settings. One that does: pkg config {first}"));
    }
    if !VERBS.contains(&verb) && verb != "theme" {
        if let Some(i) = args.iter().take(3).position(|w| VERBS.contains(&w.as_str())) {
            let mut v = more.to_vec();
            let w = v.remove(i + 1);
            return meant(line(&[&[first.clone(), w], &v])); // "dwm gaps set 10"
        }
        if loaded.iter().any(|p| p.settings.iter().any(|s| s.key == verb)) {
            return meant(line(&[&[first.clone(), "set".into()], more])); // "dwm gaps 10"
        }
        if let Some(v) = suggest::closest(verb, VERBS) {
            return meant(line(&[&[first.clone(), v.to_string()], args]));
        }
        return Err(format!("pkg config {first} goes with: install theme NAME, set KEY VALUE, reset, delete"));
    }
    if o.dry_run {
        println!("dry run: nothing was changed");
        return Ok(Some(Next::Done));
    }
    let home = settings::Home::find(&o.root)?;
    let mut changed = 0;
    for p in &loaded {
        let result = match verb {
            "set" => {
                // "all": those that don't have the setting are left alone.
                if first == "all" && args.first().is_some_and(|k| loaded.iter().any(|p| p.settings.iter().any(|s| s.key == *k)) && !p.settings.iter().any(|s| s.key == *k)) {
                    continue;
                }
                settings::set(p, &home, args)
            }
            "reset" => settings::reset(p, &home, args.first()),
            "delete" => settings::delete(p, &home),
            _ => {
                let name = if verb == "theme" { args.first() } else { args.get(1) };
                match name {
                    Some(n) => settings::install_theme(&o.root, p, &home, n),
                    None => Err(Trouble::Error(format!("which theme? There are: {}", home.themes(&o.root).iter().map(|t| t.0.as_str()).collect::<Vec<_>>().join(", ")))),
                }
            }
        };
        match result {
            Ok(()) => changed += 1,
            Err(Trouble::Meant(mut v)) => {
                if first == "all" {
                    v[1] = "all".into();
                }
                return meant(v);
            }
            Err(Trouble::Error(e)) => return Err(e),
        }
    }
    if changed == 0 {
        return Err("nothing to change".into());
    }
    Ok(Some(Next::Done))
}

/// Package names with typos: ask, and go on with the right ones. None: that was not it.
fn corrected(cmd: &str, names: &[String], known: &[String]) -> Option<Vec<String>> {
    let fixed: Vec<String> = names
        .iter()
        .map(|n| {
            let plain = !n.contains(['<', '>', '=', '/']) && !n.ends_with(".fpk");
            if !plain || known.contains(n) { n.clone() } else { suggest::closest(n, known.iter().map(String::as_str)).map_or_else(|| n.clone(), String::from) }
        })
        .collect();
    if fixed == names {
        return Some(fixed);
    }
    for (n, _) in names.iter().zip(&fixed).filter(|(a, b)| a != b) {
        eprintln!("pkg: there is no package '{n}'");
    }
    suggest::ask(&[&[cmd.to_string()][..], &fixed[..]].concat()).then_some(fixed)
}

fn config_list(o: &Opts, installed: &[control::Control], available: Vec<control::Control>, only: Option<&str>) -> Result<i32, String> {
    let _ = refresh(o, false);
    let mut all = available;
    for c in installed {
        if !all.iter().any(|a| a.name == c.name) {
            all.push(c.clone());
        }
    }
    let mut programs: Vec<String> = all.iter().filter_map(|c| c.config_of.clone()).collect();
    programs.sort();
    programs.dedup();
    if let Some(p) = only {
        programs.retain(|x| x == p);
        if programs.is_empty() {
            println!("no configurations for {p}");
            return Ok(1);
        }
    }
    if programs.is_empty() {
        println!("no configurations in the repositories");
        return Ok(0);
    }
    for p in programs {
        println!("{p}:");
        for c in all.iter().filter(|c| c.config_of.as_deref() == Some(p.as_str())) {
            let mark = if installed.iter().any(|i| i.name == c.name) { "*" } else { " " };
            println!(" {mark} {:<16} {}", c.name, c.description);
        }
    }
    println!("(* installed; switch with: pkg config install NAME)");
    Ok(0)
}

fn command(o: &Opts, cmd: &str, rest: &[String], db: &Db) -> Result<i32, String> {
    let o = o.clone();

    match cmd {
        "build" => {
            let src = rest.first().ok_or("usage: pkg build SRC [OUT]")?;
            let out = rest.get(1).map_or(Path::new("."), |s| Path::new(s.as_str()));
            let (path, sha, size) = pack::build(Path::new(src), out)?;
            println!("built {} ({size} bytes, sha256 {sha})", path.display());
        }
        "index" => {
            let dir = rest.first().ok_or("usage: pkg index DIR")?;
            let n = pack::write_index(Path::new(dir))?;
            println!("wrote {}/INDEX with {n} package(s)", dir.trim_end_matches('/'));
        }
        "install" => {
            if rest.is_empty() {
                return Err("usage: pkg install PKG...".into());
            }
            // Typos can only be told from the package lists; those are fetched here only if none is there yet.
            let _ = if rest.iter().any(|a| !a.ends_with(".fpk")) { refresh(&o, false) } else { Ok(()) };
            let mut known: Vec<String> = repos(&o).unwrap_or_default().iter().flat_map(|r| r.entries.iter().map(|e| e.control.name.clone())).collect();
            known.extend(db.all()?.into_iter().map(|i| i.control.name));
            let Some(rest) = corrected("install", rest, &known) else { return Ok(2) };
            let mut reqs = Vec::new();
            for a in &rest {
                if a.ends_with(".fpk") || (a.contains('/') && Path::new(a).is_file()) {
                    reqs.push(Request::File(PathBuf::from(a), pack::read_control(Path::new(a))?));
                } else {
                    reqs.push(Request::Name(Constraint::parse(a)?));
                }
            }
            let installed = db.all()?;
            let need_repos = reqs.iter().any(|r| matches!(r, Request::Name(_))) || reqs.iter().any(|r| matches!(r, Request::File(_, c) if !c.depends.is_empty()));
            let rs = if need_repos {
                refresh(&o, true)?;
                repos(&o)?
            } else {
                Vec::new()
            };
            let plan = plan_install(&reqs, &installed, &rs)?;
            run_steps(&o, plan)?;
        }
        "update" => {
            let urls = remotes(&o)?;
            if urls.is_empty() {
                println!("no remote repositories configured (add 'repo https://...' to {}/etc/flint/pkg.conf)", o.root.display().to_string().trim_end_matches('/'));
            }
            let mut failed = 0;
            for url in urls {
                if let Err(e) = update_one(&o, &url) {
                    eprintln!("pkg: {e}");
                    failed += 1;
                }
            }
            if failed > 0 {
                return Ok(1);
            }
        }
        "key" => match rest.first().map(String::as_str) {
            Some("new") => {
                let name = rest.get(1).ok_or("usage: pkg key new NAME [DIR]")?;
                let dir = rest.get(2).map_or(Path::new("."), |s| Path::new(s.as_str()));
                let (sk, pk) = remote::new_key(dir, name)?;
                println!("secret key: {} (keep it private, never put it in a repository)", sk.display());
                println!("public key: {} (copy it to /etc/flint/keys/ on systems that trust this repository)", pk.display());
            }
            _ => return Err("usage: pkg key new NAME [DIR]".into()),
        },
        "sign" => {
            let (Some(dir), Some(keyfile)) = (rest.first(), rest.get(1)) else {
                return Err("usage: pkg sign DIR KEYFILE".into());
            };
            let dir = Path::new(dir);
            let index = fs::read(dir.join("INDEX")).map_err(|e| format!("{}/INDEX: {e} (make it with: pkg index {})", dir.display(), dir.display()))?;
            let n = control::parse_index(std::str::from_utf8(&index).map_err(|_| "INDEX is not text")?)?.len();
            let seed = remote::parse_secret(&fs::read_to_string(keyfile).map_err(|e| format!("{keyfile}: {e}"))?)?;
            let sig = remote::sign(&index, &seed);
            fs::write(dir.join("INDEX.sig"), &sig).map_err(|e| format!("{}/INDEX.sig: {e}", dir.display()))?;
            println!("signed {}/INDEX ({n} package(s)) with key {}", dir.display(), &sig.split_whitespace().nth(2).unwrap_or("")[..16]);
        }
        "upgrade" => {
            refresh(&o, true)?;
            let installed = db.all()?;
            let plan = plan_upgrade(rest, &installed, &repos(&o)?)?;
            if plan.steps.is_empty() {
                println!("everything is up to date");
            } else {
                run_steps(&o, plan)?;
            }
        }
        "remove" | "del" => {
            if rest.is_empty() {
                return Err("usage: pkg remove PKG...".into());
            }
            let known: Vec<String> = db.all()?.into_iter().map(|i| i.control.name).collect();
            let Some(rest) = corrected("remove", rest, &known) else { return Ok(2) };
            let rest = &rest[..];
            do_remove(&o, rest, &db.all()?)?;
        }
        "autoremove" => {
            let installed = db.all()?;
            let orphans = autoremovable(&installed);
            if orphans.is_empty() {
                println!("nothing to remove");
            } else {
                do_remove(&o, &orphans, &installed)?;
            }
        }
        "list" => {
            for p in db.all()? {
                println!("{} {}{}", p.control.name, p.control.version, if p.explicit { "" } else { " (dependency)" });
            }
        }
        "files" => {
            let name = rest.first().ok_or("usage: pkg files PKG")?;
            let p = db.load(name)?.ok_or_else(|| format!("{name} is not installed"))?;
            for f in &p.files {
                println!("/{}", f.path);
            }
        }
        "owns" => {
            let path = rest.first().ok_or("usage: pkg owns PATH")?;
            let rel = paths::normalize_rel(path.trim_start_matches('/'))?;
            for p in db.all()? {
                if p.files.iter().any(|f| f.path == rel && f.kind != 'd') {
                    println!("/{rel} is owned by {} {}", p.control.name, p.control.version);
                    return Ok(0);
                }
            }
            println!("/{rel} is not owned by any package");
            return Ok(1);
        }
        "info" => {
            let name = rest.first().ok_or("usage: pkg info PKG")?;
            let installed = db.load(name)?;
            let available = newest_available(&o, name);
            let Some(c) = installed.as_ref().map(|i| &i.control).or(available.as_ref().map(|a| &a.control)) else {
                return Err(format!("package '{name}' not found"));
            };
            println!("name: {}\nversion: {}\ndescription: {}\narch: {}", c.name, c.version, c.description, c.arch);
            if !c.depends.is_empty() {
                println!("depends: {}", c.depends.iter().map(ToString::to_string).collect::<Vec<_>>().join(", "));
            }
            if !c.conflicts.is_empty() {
                println!("conflicts: {}", c.conflicts.join(", "));
            }
            match &installed {
                Some(i) => println!("status: installed ({}, {} files)", if i.explicit { "explicit" } else { "dependency" }, i.files.iter().filter(|f| f.kind != 'd').count()),
                None => println!("status: not installed"),
            }
            if let (Some(i), Some(a)) = (&installed, &available) {
                if compare(&a.control.version, &i.control.version).is_gt() {
                    println!("available: {}", a.control.version);
                }
            }
        }
        "search" => {
            let term = rest.first().ok_or("usage: pkg search TERM")?.to_lowercase();
            let installed = db.all()?;
            refresh(&o, false)?;
            let mut all: Vec<control::Control> = repos(&o).map(|rs| rs.into_iter().flat_map(|r| r.entries.into_iter().map(|e| e.control)).collect()).unwrap_or_default();
            all.extend(installed.iter().map(|i| i.control.clone()));
            all.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| compare(&a.version, &b.version)));
            all.dedup_by(|a, b| a.name == b.name && a.version == b.version);
            let mut found = false;
            for c in all {
                if c.name.contains(&term) || c.description.to_lowercase().contains(&term) {
                    let mark = if installed.iter().any(|i| i.control.name == c.name && i.control.version == c.version) { " [installed]" } else { "" };
                    println!("{} {} - {}{mark}", c.name, c.version, c.description);
                    found = true;
                }
            }
            if !found {
                return Ok(1);
            }
        }
        "verify" => {
            for n in rest {
                if db.load(n)?.is_none() {
                    return Err(format!("{n} is not installed"));
                }
            }
            let ctx = Ctx { root: o.root.clone(), force: false, db: Db::open(&o.root), later: Default::default() };
            let (mut bad, mut checked) = (0, 0);
            for p in db.all()? {
                if !rest.is_empty() && !rest.contains(&p.control.name) {
                    continue;
                }
                checked += 1;
                for problem in verify(&ctx, &p) {
                    println!("{}: {problem}", p.control.name);
                    bad += 1;
                }
            }
            if bad == 0 {
                println!("verified {checked} package(s): all files match");
            } else {
                println!("{bad} problem(s) found");
                return Ok(1);
            }
        }
        "kernels" | "kernel" => return kernels_cmd(&o, rest, db),
        "config" | "configs" => return config_cmd(&o, rest, db),
        "repos" => {
            for spec in repo_specs(&o)? {
                match &spec {
                    RepoSpec::Local(_) => println!("{spec}"),
                    RepoSpec::Remote(url) => match remote::cached_index(&o.root, url) {
                        Ok(Some(t)) => println!("{spec} ({} package(s) at the last update)", control::parse_index(&t).map_or(0, |e| e.len())),
                        Ok(None) => println!("{spec} (not fetched yet: pkg update)"),
                        Err(e) => println!("{spec} ({e})"),
                    },
                }
            }
            let keys = remote::trusted_keys(&o.root);
            if keys.is_empty() && !remotes(&o)?.is_empty() {
                println!("trusted keys: none");
            }
            for k in keys {
                println!("trusted key: {} {}", k.name, flint_crypto::hex(&k.public));
            }
        }
        "help" => println!("{USAGE}\n\nthis system: {THIS_ARCH}"),
        other => return Err(format!("unknown command '{other}'\n{USAGE}")),
    }
    Ok(0)
}
