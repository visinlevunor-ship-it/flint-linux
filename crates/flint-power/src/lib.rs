//! `poweroff`, `reboot`, `halt` and `suspend`, and `powerd`.
//!
//! Invoked as `power <poweroff|reboot|halt|suspend>` or through symlinks with those
//! names. Normally it asks init (PID 1) to shut the system down cleanly; with `-f` it syncs
//! and calls reboot(2) directly. Users who are not root are served by `powerd` when they
//! are in the `power` group (see [`powerd`]).

pub mod loginctl;
pub mod powerd;

use std::path::Path;

use flint_core::sys;

const USAGE: &str = r"usage: poweroff|reboot|halt|suspend [-f]   (or: power [-f] <poweroff|reboot|halt|suspend>)
  (or run through a symlink named poweroff, reboot, halt or suspend)
  -f, --force   sync and tell the kernel directly, without involving init (root only)
Users in the 'power' group can run these without being root.
";

use powerd::Request as Action;

#[derive(Debug, PartialEq, Eq)]
struct Request {
    action: Action,
    force: bool,
}

#[derive(Debug, PartialEq, Eq)]
enum Parsed {
    Run(Request),
    Help,
}

fn parse(args: &[String]) -> Result<Parsed, String> {
    let prog = args
        .first()
        .and_then(|a| Path::new(a).file_name())
        .and_then(|n| n.to_str())
        .unwrap_or("power");
    let mut action = Action::parse(prog);
    let mut force = false;

    for arg in args.iter().skip(1) {
        match arg.as_str() {
            "-h" | "--help" => return Ok(Parsed::Help),
            "-f" | "--force" => force = true,
            s if s.starts_with('-') => return Err(format!("unknown option '{s}'")),
            s => match Action::parse(s) {
                // An explicit subcommand only makes sense when argv[0] didn't already pick one.
                Some(a) if action.is_none() => action = Some(a),
                Some(_) => return Err(format!("unexpected argument '{s}'")),
                None => return Err(format!("unknown action '{s}'")),
            },
        }
    }

    match action {
        Some(action) => Ok(Parsed::Run(Request { action, force })),
        None => Err("no action given".to_string()),
    }
}

fn prog_name(args: &[String]) -> String {
    args.first().and_then(|a| Path::new(a).file_name()).and_then(|n| n.to_str()).unwrap_or("power").to_string()
}

fn run(req: Request) -> Result<(), String> {
    // SAFETY: plain query.
    let root = unsafe { libc::geteuid() } == 0;
    if !root {
        if req.force {
            return Err("-f needs root".into());
        }
        return powerd::ask(req.action);
    }
    match req.action {
        Action::Init(a) if req.force => {
            sys::sync();
            let err = a.execute();
            Err(format!("{} failed: {err}", a.name()))
        }
        Action::Init(a) => powerd::perform(Action::Init(a)).map_err(|e| format!("cannot signal init: {e}")),
        Action::Suspend => powerd::suspend_now().map_err(|e| format!("suspend failed: {e}")),
    }
}

/// Entry point; `args[0]` (poweroff, reboot or halt) picks the action.
pub fn main(args: Vec<String>) -> i32 {
    match parse(&args) {
        Ok(Parsed::Help) => {
            print!("{USAGE}");
            0
        }
        Ok(Parsed::Run(req)) => match run(req) {
            Ok(()) => 0,
            Err(e) => {
                eprintln!("{}: {e}", prog_name(&args));
                1
            }
        },
        Err(e) => {
            eprintln!("{}: {e}\n{USAGE}", prog_name(&args));
            2
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flint_core::PowerAction;

    fn v(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    fn run_of(action: PowerAction, force: bool) -> Result<Parsed, String> {
        Ok(Parsed::Run(Request { action: Action::Init(action), force }))
    }

    #[test]
    fn suspend() {
        assert_eq!(parse(&v(&["/sbin/suspend"])), Ok(Parsed::Run(Request { action: Action::Suspend, force: false })));
        assert_eq!(parse(&v(&["power", "suspend"])), Ok(Parsed::Run(Request { action: Action::Suspend, force: false })));
    }

    #[test]
    fn subcommand() {
        assert_eq!(parse(&v(&["power", "poweroff"])), run_of(PowerAction::PowerOff, false));
        assert_eq!(parse(&v(&["power", "reboot"])), run_of(PowerAction::Reboot, false));
        assert_eq!(parse(&v(&["power", "halt"])), run_of(PowerAction::Halt, false));
    }

    #[test]
    fn symlink_name() {
        assert_eq!(parse(&v(&["poweroff"])), run_of(PowerAction::PowerOff, false));
        assert_eq!(parse(&v(&["/sbin/reboot", "-f"])), run_of(PowerAction::Reboot, true));
        assert_eq!(parse(&v(&["/sbin/halt", "--force"])), run_of(PowerAction::Halt, true));
    }

    #[test]
    fn force_before_or_after() {
        assert_eq!(parse(&v(&["power", "-f", "reboot"])), run_of(PowerAction::Reboot, true));
        assert_eq!(parse(&v(&["power", "reboot", "-f"])), run_of(PowerAction::Reboot, true));
    }

    #[test]
    fn errors() {
        assert!(parse(&v(&["power"])).is_err());
        assert!(parse(&v(&["power", "bogus"])).is_err());
        assert!(parse(&v(&["power", "--nope", "reboot"])).is_err());
        // argv[0] already chose an action; a second one is ambiguous
        assert!(parse(&v(&["reboot", "halt"])).is_err());
    }

    #[test]
    fn help() {
        assert_eq!(parse(&v(&["power", "-h"])), Ok(Parsed::Help));
    }
}
