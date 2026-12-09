//! `loginctl`: the few systemd-logind commands desktop programs use to sleep and shut down
//! (cry-power, for one), carried out by Flint's powerd. Members of the `power` group may use
//! them without being root.

use crate::powerd::{self, Request};
use flint_core::PowerAction;

const USAGE: &str = "usage: loginctl suspend|reboot|poweroff
Flint has no systemd-logind; these three go to powerd (root, or the 'power' group).";

/// The request for a loginctl command, or a message for the ones Flint does not have.
pub fn request_for(cmd: &str) -> Result<Request, String> {
    match cmd {
        "suspend" => Ok(Request::Suspend),
        "reboot" => Ok(Request::Init(PowerAction::Reboot)),
        "poweroff" => Ok(Request::Init(PowerAction::PowerOff)),
        "halt" => Ok(Request::Init(PowerAction::Halt)),
        "hibernate" | "hybrid-sleep" | "suspend-then-hibernate" => Err("Flint cannot hibernate; use suspend".into()),
        other => Err(format!("'{other}' is not supported on Flint\n{USAGE}")),
    }
}

pub fn main(args: Vec<String>) -> i32 {
    // Options such as -i (ignore inhibitors) do not matter here.
    let Some(cmd) = args.iter().skip(1).find(|a| !a.starts_with('-')) else {
        eprintln!("{USAGE}");
        return 2;
    };
    let req = match request_for(cmd) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("loginctl: {e}");
            return 1;
        }
    };
    // SAFETY: plain query.
    let root = unsafe { libc::geteuid() } == 0;
    let r = if root { powerd::perform(req).map_err(|e| e.to_string()) } else { powerd::ask(req) };
    match r {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("loginctl: {e}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands() {
        assert_eq!(request_for("suspend"), Ok(Request::Suspend));
        assert_eq!(request_for("poweroff"), Ok(Request::Init(PowerAction::PowerOff)));
        assert_eq!(request_for("reboot"), Ok(Request::Init(PowerAction::Reboot)));
        assert!(request_for("hibernate").is_err());
        assert!(request_for("lock-session").is_err());
    }
}
